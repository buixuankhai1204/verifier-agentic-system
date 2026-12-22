mod failure;
mod wire;

use std::time::Duration;

use async_trait::async_trait;
use reqwest::header::{AUTHORIZATION, HeaderValue};
use reqwest::{Client, Response, Url, redirect};
use secrecy::{ExposeSecret, SecretString};
use serde_json::Value;

use crate::domain::budget::Usage;
use crate::platform::port::ai_provider::{
    AiError, AiProvider, KeyCheck, Message, Prompt, Reply, ReplyFailure,
};

const BASE_URL: &str = "https://api.openai.com";
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const REQUEST_TIMEOUT: Duration = Duration::from_secs(600);
const ATTEMPTS: u32 = 3;
const BACKOFF: Duration = Duration::from_secs(1);
const MAX_RETRY_AFTER_BACKOFFS: u32 = 60;

pub struct OpenAiProvider {
    http: Client,
    base: Url,
    backoff: Duration,
}

impl OpenAiProvider {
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

    fn authorization(key: &SecretString) -> Result<HeaderValue, AiError> {
        let key = key.expose_secret().trim();
        if key.is_empty() {
            return Err(AiError::Rejected);
        }
        let mut value =
            HeaderValue::from_str(&format!("Bearer {key}")).map_err(|_| AiError::Rejected)?;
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
            .header(AUTHORIZATION, Self::authorization(key)?)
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

    async fn complete_once(&self, key: &SecretString, body: &Value) -> Result<Value, AiError> {
        let response = self
            .send(
                key,
                self.http.post(self.url("/v1/chat/completions")?).json(body),
            )
            .await?;
        let text = response
            .text()
            .await
            .map_err(|error| failure::of_transport(error, key))?;
        serde_json::from_str(&text).map_err(|_| failure::unreadable("the reply was not JSON", key))
    }
}

#[async_trait]
impl AiProvider for OpenAiProvider {
    async fn check_key(&self, key: &SecretString) -> Result<KeyCheck, AiError> {
        let listed = match self.url("/v1/models") {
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
        let body = wire::request(prompt, history)?;
        let mut attempt = 1;
        loop {
            let outcome = match self.complete_once(key, &body).await {
                Ok(response) => wire::reply(&response),
                Err(error) => Err(error),
            };
            match outcome {
                Ok(reply) => return Ok(reply),
                Err(error) => {
                    if !error.is_transient() || attempt == ATTEMPTS {
                        return Err(ReplyFailure {
                            error,
                            usage: Usage::default(),
                        });
                    }
                    tracing::warn!(attempt, %error, "the reply failed, sending again");
                    tokio::time::sleep(self.delay(&error, attempt)).await;
                    attempt += 1;
                }
            }
        }
    }
}
