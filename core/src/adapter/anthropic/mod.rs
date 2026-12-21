mod failure;
mod wire;

use std::time::Duration;

use anthropic::transport::{HttpClient, ReqwestClient, SharedHttpClient};
use anthropic::types::beta::messages::{BetaMessage, MessageCreateParams};
use anthropic::types::models::ModelListParams;
use anthropic::{Client, ConfigError};
use async_trait::async_trait;
use secrecy::{ExposeSecret, SecretString};

use crate::domain::budget::Usage;
use crate::platform::port::ai_provider::{
    AiError, AiProvider, KeyCheck, Message, Prompt, Reply, ReplyFailure,
};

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
    ) -> Result<Reply, ReplyFailure> {
        let client = self.client(key)?;
        let params = wire::params(prompt, history)?;
        let mut spent = Usage::default();
        let mut attempt = 1;
        loop {
            let (message, usage) =
                stream_once(&client, &params)
                    .await
                    .map_err(|error| ReplyFailure {
                        error,
                        usage: spent,
                    })?;
            match message.and_then(|message| wire::reply(&message)) {
                Ok(mut reply) => {
                    reply.usage += spent;
                    return Ok(reply);
                }
                Err(error) => {
                    spent += usage;
                    if !error.is_transient() || attempt == STREAM_ATTEMPTS {
                        return Err(ReplyFailure {
                            error,
                            usage: spent,
                        });
                    }
                    tracing::warn!(attempt, %error, "the reply failed, sending again");
                    tokio::time::sleep(STREAM_BACKOFF * attempt).await;
                    attempt += 1;
                }
            }
        }
    }
}

async fn stream_once(
    client: &Client,
    params: &MessageCreateParams,
) -> Result<(Result<BetaMessage, AiError>, Usage), AiError> {
    let call = client.beta().messages().create_stream(params).accumulate();
    let mut stream = call.await.map_err(failure::of_call)?;
    let broken = loop {
        match stream.try_next().await {
            Ok(Some(_)) => {}
            Ok(None) => break None,
            Err(error) => break Some(error),
        }
    };
    let usage = stream.message_so_far().map(wire::usage).unwrap_or_default();
    let message = match broken {
        Some(error) => Err(error),
        None => stream.final_message().await,
    };
    Ok((message.map_err(failure::of_stream), usage))
}
