mod failure;
mod wire;

use std::time::Duration;

use async_trait::async_trait;
use reqwest::header::{HeaderName, HeaderValue};
use reqwest::{Client, Response, Url, redirect};
use secrecy::{ExposeSecret, SecretString};
use serde_json::Value;

use crate::domain::budget::Usage;
use crate::platform::port::ai_provider::{
    AiError, AiProvider, KeyCheck, Message, Prompt, Reply, ReplyFailure, StopReason,
};

const BASE_URL: &str = "https://generativelanguage.googleapis.com";
const KEY_HEADER: HeaderName = HeaderName::from_static("x-goog-api-key");
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const REQUEST_TIMEOUT: Duration = Duration::from_secs(600);
const ATTEMPTS: u32 = 3;
const BACKOFF: Duration = Duration::from_secs(1);
const MAX_RETRY_AFTER_BACKOFFS: u32 = 60;

pub struct GeminiProvider {
    http: Client,
    base: Url,
    backoff: Duration,
}

impl GeminiProvider {
    pub fn new() -> Result<Self, AiError> {
        Self::build(BASE_URL)
    }

    #[cfg(feature = "test-util")]
    pub fn with_base_url(base: &str) -> Result<Self, AiError> {
        Self::build(base)
    }

    pub fn base_url(&self) -> &str {
        self.base.as_str()
    }

    fn build(base: &str) -> Result<Self, AiError> {
        let base = Url::parse(base).map_err(|error| AiError::InvalidRequest(error.to_string()))?;
        if base.cannot_be_a_base() {
            return Err(AiError::InvalidRequest("bad base URL".to_owned()));
        }
        let http = Client::builder()
            .user_agent("pr-reviewer")
            .connect_timeout(CONNECT_TIMEOUT)
            .timeout(REQUEST_TIMEOUT)
            .redirect(redirect::Policy::none())
            .build()
            .map_err(|error| AiError::Network(error.to_string()))?;
        Ok(Self {
            http,
            base,
            backoff: BACKOFF,
        })
    }

    pub fn with_backoff(mut self, backoff: Duration) -> Self {
        self.backoff = backoff;
        self
    }

    fn key_header(key: &SecretString) -> Result<HeaderValue, AiError> {
        let key = key.expose_secret().trim();
        if key.is_empty() {
            return Err(AiError::Rejected);
        }
        let mut value = HeaderValue::from_str(key).map_err(|_| AiError::Rejected)?;
        value.set_sensitive(true);
        Ok(value)
    }

    fn url(&self, path: &str) -> Result<Url, AiError> {
        let joined = format!("{}{path}", self.base.as_str().trim_end_matches('/'));
        Url::parse(&joined).map_err(|error| AiError::InvalidRequest(error.to_string()))
    }

    fn delay(&self, error: &AiError, attempt: u32) -> Duration {
        match error {
            AiError::RateLimited {
                retry_after: Some(wait),
            } => (*wait).min(self.backoff * MAX_RETRY_AFTER_BACKOFFS),
            _ => self.backoff * attempt,
        }
    }

    async fn send(
        &self,
        key: &SecretString,
        request: reqwest::RequestBuilder,
    ) -> Result<Response, AiError> {
        let response = request
            .header(KEY_HEADER, Self::key_header(key)?)
            .send()
            .await
            .map_err(|error| failure::of_transport(error, key))?;
        if response.status().is_success() {
            return Ok(response);
        }
        let status = response.status();
        let headers = response.headers().clone();
        let body = response.text().await.unwrap_or_default();
        Err(failure::of_status(status, &headers, &body, key))
    }

    async fn generate_once(
        &self,
        key: &SecretString,
        path: &str,
        body: &Value,
    ) -> Result<Value, AiError> {
        let response = self
            .send(key, self.http.post(self.url(path)?).json(body))
            .await?;
        let text = response
            .text()
            .await
            .map_err(|error| failure::of_transport(error, key))?;
        serde_json::from_str(&text).map_err(|_| failure::unreadable("the reply was not JSON", key))
    }

    async fn generate(
        &self,
        key: &SecretString,
        path: &str,
        body: &Value,
    ) -> Result<Reply, AiError> {
        let mut attempt = 1;
        loop {
            let outcome = match self.generate_once(key, path, body).await {
                Ok(response) => wire::reply(&response),
                Err(error) => Err(error),
            };
            match outcome {
                Ok(reply) => return Ok(reply),
                Err(error) => {
                    if !error.is_transient() || attempt == ATTEMPTS {
                        return Err(error);
                    }
                    tracing::warn!(attempt, %error, "the reply failed, sending again");
                    tokio::time::sleep(self.delay(&error, attempt)).await;
                    attempt += 1;
                }
            }
        }
    }
}

#[async_trait]
impl AiProvider for GeminiProvider {
    async fn check_key(&self, key: &SecretString) -> Result<KeyCheck, AiError> {
        let listed = match self.url("/v1beta/models") {
            Ok(url) => self.send(key, self.http.get(url)).await.map(drop),
            Err(error) => Err(error),
        };
        match listed {
            Ok(()) => Ok(KeyCheck::Accepted),
            Err(AiError::Rejected) => Ok(KeyCheck::Rejected(AiError::Rejected.to_string())),
            Err(error) => Err(error),
        }
    }

    async fn reply(
        &self,
        key: &SecretString,
        prompt: &Prompt,
        history: &[Message],
    ) -> Result<Reply, ReplyFailure> {
        let path = wire::model_path(&prompt.model)?;
        let first = self
            .generate(key, &path, &wire::request(prompt, history))
            .await?;
        if !wire::wants_final_call(prompt) || first.stop != StopReason::EndTurn {
            return Ok(first);
        }
        let body = wire::final_request(prompt, history, &first.turn);
        match self.generate(key, &path, &body).await {
            Ok(mut last) => {
                last.usage = add(first.usage, last.usage);
                Ok(last)
            }
            Err(error) => Err(ReplyFailure {
                error,
                usage: first.usage,
            }),
        }
    }
}

fn add(a: Usage, b: Usage) -> Usage {
    Usage {
        input_tokens: a.input_tokens + b.input_tokens,
        output_tokens: a.output_tokens + b.output_tokens,
        cache_write_tokens: a.cache_write_tokens + b.cache_write_tokens,
        cache_read_tokens: a.cache_read_tokens + b.cache_read_tokens,
    }
}
