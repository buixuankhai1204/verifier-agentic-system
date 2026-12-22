use std::time::Duration;

use reqwest::StatusCode;
use reqwest::header::{HeaderMap, RETRY_AFTER};
use secrecy::{ExposeSecret, SecretString};
use serde_json::Value;

use crate::platform::port::ai_provider::AiError;

const MESSAGE_LIMIT: usize = 300;

pub(super) fn of_status(
    status: StatusCode,
    headers: &HeaderMap,
    body: &str,
    key: &SecretString,
) -> AiError {
    let detail = || describe(status, body, key);
    match status {
        StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => AiError::Rejected,
        StatusCode::TOO_MANY_REQUESTS => AiError::RateLimited {
            retry_after: retry_after(headers),
        },
        StatusCode::REQUEST_TIMEOUT | StatusCode::CONFLICT => AiError::Unavailable(detail()),
        status if status.is_server_error() => AiError::Unavailable(detail()),
        status if status.is_redirection() => AiError::UnexpectedResponse(detail()),
        _ => AiError::InvalidRequest(detail()),
    }
}

pub(super) fn of_transport(error: reqwest::Error, key: &SecretString) -> AiError {
    AiError::Network(redact(&error.without_url().to_string(), key))
}

pub(super) fn unreadable(message: &str, key: &SecretString) -> AiError {
    AiError::UnexpectedResponse(redact(message, key))
}

fn retry_after(headers: &HeaderMap) -> Option<Duration> {
    headers
        .get(RETRY_AFTER)?
        .to_str()
        .ok()?
        .trim()
        .parse::<u64>()
        .ok()
        .map(Duration::from_secs)
}

fn describe(status: StatusCode, body: &str, key: &SecretString) -> String {
    let message = serde_json::from_str::<Value>(body)
        .ok()
        .and_then(|value| value["error"]["message"].as_str().map(str::to_owned))
        .unwrap_or_default();
    let message = redact(&message, key);
    let message: String = message.chars().take(MESSAGE_LIMIT).collect();
    if message.is_empty() {
        format!("status {}", status.as_u16())
    } else {
        format!("status {}: {message}", status.as_u16())
    }
}

fn redact(text: &str, key: &SecretString) -> String {
    let secret = key.expose_secret().trim();
    if secret.is_empty() {
        text.to_owned()
    } else {
        text.replace(secret, "[redacted]")
    }
}
