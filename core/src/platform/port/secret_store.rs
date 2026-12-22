use async_trait::async_trait;
use secrecy::SecretString;

use crate::domain::provider::ProviderKind;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SecretKind {
    AiKey(ProviderKind),
    GithubToken,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SecretError {
    #[error("the OS keychain failed: {0}")]
    Failed(String),
}

#[cfg_attr(test, mockall::automock)]
#[async_trait]
pub trait SecretStore: Send + Sync {
    async fn read(&self, kind: SecretKind) -> Result<Option<SecretString>, SecretError>;

    async fn save(&self, kind: SecretKind, secret: &SecretString) -> Result<(), SecretError>;

    async fn delete(&self, kind: SecretKind) -> Result<(), SecretError>;
}
