use anthropic::error::{CallError, StreamError};
use anthropic::{ErrorType, StatusCode};

use crate::platform::port::ai_provider::AiError;

pub(super) fn of_call(error: CallError) -> AiError {
    match &error {
        CallError::Api(api) => match api.status() {
            StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => AiError::Rejected,
            StatusCode::TOO_MANY_REQUESTS => AiError::RateLimited {
                retry_after: api.retry_after(),
            },
            StatusCode::REQUEST_TIMEOUT | StatusCode::CONFLICT => {
                AiError::Unavailable(error.to_string())
            }
            status if status.is_server_error() => AiError::Unavailable(error.to_string()),
            _ => AiError::InvalidRequest(error.to_string()),
        },
        CallError::Timeout(_) | CallError::Connection(_) => AiError::Network(error.to_string()),
        CallError::Request(_) => AiError::InvalidRequest(error.to_string()),
        _ => AiError::UnexpectedResponse(error.to_string()),
    }
}

pub(super) fn of_stream(error: StreamError) -> AiError {
    match &error {
        StreamError::Event(event) => match event.error_type() {
            Some(ErrorType::RateLimit) => AiError::RateLimited {
                retry_after: event.retry_after(),
            },
            Some(ErrorType::Authentication | ErrorType::Permission) => AiError::Rejected,
            Some(ErrorType::InvalidRequest | ErrorType::Billing) => {
                AiError::InvalidRequest(error.to_string())
            }
            _ => AiError::Unavailable(error.to_string()),
        },
        StreamError::Timeout(_) | StreamError::Connection(_) => AiError::Network(error.to_string()),
        _ => AiError::UnexpectedResponse(error.to_string()),
    }
}
