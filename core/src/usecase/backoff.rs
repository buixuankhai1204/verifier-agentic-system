use std::time::Duration;

use crate::platform::port::code_host::CodeHostError;
use crate::platform::port::code_reader::CodeReaderError;

pub(crate) const CALL_TRIES: u32 = 4;
pub(crate) const FIRST_BACKOFF: Duration = Duration::from_secs(1);
pub(crate) const LONGEST_BACKOFF: Duration = Duration::from_secs(30);

pub(crate) trait Retryable: std::fmt::Display {
    fn is_transient(&self) -> bool;

    fn retry_after(&self) -> Option<Duration> {
        None
    }
}

impl Retryable for CodeHostError {
    fn is_transient(&self) -> bool {
        matches!(
            self,
            Self::RateLimited { .. } | Self::Unavailable(_) | Self::Network(_)
        )
    }

    fn retry_after(&self) -> Option<Duration> {
        match self {
            Self::RateLimited { retry_after, .. } => *retry_after,
            _ => None,
        }
    }
}

impl Retryable for CodeReaderError {
    fn is_transient(&self) -> bool {
        matches!(self, Self::Unreachable(_))
    }
}

pub(crate) async fn with_backoff<T, E: Retryable, F: Future<Output = Result<T, E>>>(
    call: impl Fn() -> F,
) -> Result<T, E> {
    let mut backoff = FIRST_BACKOFF;
    for _ in 1..CALL_TRIES {
        match call().await {
            Err(error) if error.is_transient() => {
                let wait = error.retry_after().unwrap_or_default().max(backoff);
                tracing::warn!(%error, "the call failed, trying again");
                tokio::time::sleep(wait.min(LONGEST_BACKOFF)).await;
                backoff *= 2;
            }
            done => return done,
        }
    }
    call().await
}
