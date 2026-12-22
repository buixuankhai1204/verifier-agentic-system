use std::sync::Arc;

use async_trait::async_trait;
use keyring_core::{CredentialStore, Entry, Error};
use secrecy::{ExposeSecret, SecretString};

use crate::platform::port::secret_store::{SecretError, SecretKind, SecretStore};

const SERVICE: &str = "dev.jarvis.pr-reviewer";

pub struct Keychain {
    store: Arc<CredentialStore>,
}

impl Keychain {
    pub fn platform() -> Result<Self, SecretError> {
        if let Err(error) = keyring::v1::Entry::store_status() {
            return Err(failed(error));
        }
        keyring_core::get_default_store()
            .map(Self::with_store)
            .ok_or_else(|| failed(&Error::NoDefaultStore))
    }

    pub fn with_store(store: Arc<CredentialStore>) -> Self {
        Self { store }
    }

    async fn entry<T: Send + 'static>(
        &self,
        kind: SecretKind,
        work: impl FnOnce(Entry) -> Result<T, Error> + Send + 'static,
    ) -> Result<Result<T, Error>, SecretError> {
        let store = Arc::clone(&self.store);
        tokio::task::spawn_blocking(move || {
            Entry::new_in_store(&store, SERVICE, account(kind)).and_then(work)
        })
        .await
        .map_err(|error| SecretError::Failed(error.to_string()))
    }
}

#[async_trait]
impl SecretStore for Keychain {
    async fn read(&self, kind: SecretKind) -> Result<Option<SecretString>, SecretError> {
        match self.entry(kind, |entry| entry.get_password()).await? {
            Ok(secret) => Ok(Some(SecretString::from(secret))),
            Err(Error::NoEntry) => Ok(None),
            Err(error) => Err(failed(&error)),
        }
    }

    async fn save(&self, kind: SecretKind, secret: &SecretString) -> Result<(), SecretError> {
        let secret = secret.clone();
        self.entry(kind, move |entry| {
            entry.set_password(secret.expose_secret())
        })
        .await?
        .map_err(|error| failed(&error))
    }

    async fn delete(&self, kind: SecretKind) -> Result<(), SecretError> {
        match self.entry(kind, |entry| entry.delete_credential()).await? {
            Ok(()) | Err(Error::NoEntry) => Ok(()),
            Err(error) => Err(failed(&error)),
        }
    }
}

fn account(kind: SecretKind) -> &'static str {
    match kind {
        SecretKind::AiKey(provider) => provider.keychain_entry(),
        SecretKind::GithubToken => "github-token",
    }
}

fn failed(error: &Error) -> SecretError {
    SecretError::Failed(error.to_string())
}
