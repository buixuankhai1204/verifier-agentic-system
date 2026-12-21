mod failure;
mod wire;

use std::time::Duration;

use anthropic::transport::{HttpClient, ReqwestClient, SharedHttpClient};
use anthropic::types::beta::messages::BetaMessage;
use anthropic::types::models::ModelListParams;
use anthropic::{Client, ConfigError};
use async_trait::async_trait;
use secrecy::{ExposeSecret, SecretString};

use crate::platform::port::ai_provider::{AiError, AiProvider, KeyCheck, Message, Prompt, Reply};

const BASE_URL: &str = "https://api.anthropic.com";
const REQUEST_RETRIES: u32 = 2;
const STREAM_ATTEMPTS: u32 = 3;
const STREAM_BACKOFF: Duration = Duration::from_secs(1);

pub struct AnthropicProvider {
    http: SharedHttpClient,
}

impl AnthropicProvider {
    pub fn new() -> Result<Self, ConfigError> {
        Ok(Self::with_http_client(ReqwestClient::try_new()?))
    }

    pub fn with_http_client(http: impl HttpClient) -> Self {
        Self {
            http: SharedHttpClient::new(http),
        }
    }

    fn client(&self, key: &SecretString) -> Result<Client, AiError> {
        let key = key.expose_secret();
        if key.trim().is_empty() {
            return Err(AiError::Rejected);
        }
        Client::builder()
            .api_key(key)
            .base_url(BASE_URL)
            .http_client(self.http.clone())
            .max_retries(REQUEST_RETRIES)
            .max_redirects(0)
            .build()
            .map_err(|error| AiError::InvalidRequest(error.to_string()))
    }
}

#[async_trait]
impl AiProvider for AnthropicProvider {
    async fn check_key(&self, key: &SecretString) -> Result<KeyCheck, AiError> {
        let listed = match self.client(key) {
            Ok(client) => client
                .models()
                .list(ModelListParams::new())
                .await
                .map(drop)
                .map_err(failure::of_call),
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
    ) -> Result<Reply, AiError> {
        let client = self.client(key)?;
        let params = wire::params(prompt, history)?;
        let mut attempt = 1;
        loop {
            let stream = client
                .beta()
                .messages()
                .create_stream(&params)
                .accumulate()
                .await
                .map_err(failure::of_call)?;
            let message: Result<BetaMessage, _> = stream.final_message().await;
            match message.map_err(failure::of_stream) {
                Ok(message) => return wire::reply(&message),
                Err(error) if error.is_transient() && attempt < STREAM_ATTEMPTS => {
                    tracing::warn!(attempt, %error, "the reply stream dropped, sending again");
                    tokio::time::sleep(STREAM_BACKOFF * attempt).await;
                    attempt += 1;
                }
                Err(error) => return Err(error),
            }
        }
    }
}
