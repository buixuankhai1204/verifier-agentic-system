use std::time::Duration;

use async_trait::async_trait;
use secrecy::SecretString;
use serde_json::Value;

use crate::domain::budget::Usage;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KeyCheck {
    Accepted,
    Rejected(String),
}

#[derive(Debug, Clone, PartialEq)]
pub struct ToolSpec {
    pub name: String,
    pub description: String,
    pub input_schema: Value,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ToolCall {
    pub id: String,
    pub name: String,
    pub input: Value,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolResult {
    pub call_id: String,
    pub content: String,
    pub is_error: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Prompt {
    pub model: String,
    pub system: String,
    pub tools: Vec<ToolSpec>,
    pub output_schema: Option<Value>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct AssistantTurn(pub Value);

#[derive(Debug, Clone, PartialEq)]
pub enum Message {
    User(String),
    Assistant(AssistantTurn),
    ToolResults(Vec<ToolResult>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StopReason {
    EndTurn,
    ToolUse,
    CutOff,
    Refusal(Option<String>),
    Other(String),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Reply {
    pub turn: AssistantTurn,
    pub text: String,
    pub tool_calls: Vec<ToolCall>,
    pub stop: StopReason,
    pub usage: Usage,
    pub model: String,
    pub fell_back: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum AiError {
    #[error("the AI provider rejected the key")]
    Rejected,
    #[error("the AI provider refused the request: {0}")]
    InvalidRequest(String),
    #[error("the AI provider rate limit was reached")]
    RateLimited { retry_after: Option<Duration> },
    #[error("the AI provider is unavailable: {0}")]
    Unavailable(String),
    #[error("the AI provider could not be reached: {0}")]
    Network(String),
    #[error("the AI provider sent an unexpected response: {0}")]
    UnexpectedResponse(String),
}

impl AiError {
    pub fn is_transient(&self) -> bool {
        matches!(
            self,
            Self::RateLimited { .. } | Self::Unavailable(_) | Self::Network(_)
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{error}")]
pub struct ReplyFailure {
    pub error: AiError,
    pub usage: Usage,
}

impl From<AiError> for ReplyFailure {
    fn from(error: AiError) -> Self {
        Self {
            error,
            usage: Usage::default(),
        }
    }
}

#[cfg_attr(test, mockall::automock)]
#[async_trait]
pub trait AiProvider: Send + Sync {
    async fn check_key(&self, key: &SecretString) -> Result<KeyCheck, AiError>;

    async fn reply(
        &self,
        key: &SecretString,
        prompt: &Prompt,
        history: &[Message],
    ) -> Result<Reply, ReplyFailure>;
}
