use std::sync::Arc;

use secrecy::{ExposeSecret, SecretString};
use uuid::Uuid;

use crate::domain::pagination::{Page, PageRequest};
use crate::domain::provider::ProviderKind;
use crate::domain::repository::{InvalidInput, Repository, ScanPreferences, Settings};
use crate::platform::port::ai_provider::KeyCheck;
use crate::platform::port::ai_providers::AiProviders;
use crate::platform::port::code_host::{CodeHost, TokenCheck};
use crate::platform::port::secret_store::{SecretError, SecretKind, SecretStore};
use crate::platform::port::store::{Store, StoreError, Transactor};

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum TokenError {
    #[error("enter a token first")]
    Empty,
    #[error("{0}")]
    Rejected(String),
    #[error("the token could not be checked: {0}")]
    Unchecked(String),
    #[error(transparent)]
    Keychain(#[from] SecretError),
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SettingsError {
    #[error(transparent)]
    Invalid(#[from] InvalidInput),
    #[error("this repository is already watched")]
    AlreadyWatched,
    #[error("this repository is no longer watched")]
    UnknownRepository,
    #[error(transparent)]
    Store(#[from] StoreError),
}

pub struct SaveToken {
    pub ai: Arc<dyn AiProviders>,
    pub host: Arc<dyn CodeHost>,
    pub secrets: Arc<dyn SecretStore>,
}

impl SaveToken {
    pub async fn run(&self, kind: SecretKind, token: SecretString) -> Result<(), TokenError> {
        let token = SecretString::from(token.expose_secret().trim());
        if token.expose_secret().is_empty() {
            return Err(TokenError::Empty);
        }
        self.check(kind, &token).await.map_err(|error| {
            let hide = |reason: String| reason.replace(token.expose_secret(), "[token]");
            match error {
                TokenError::Rejected(reason) => TokenError::Rejected(hide(reason)),
                TokenError::Unchecked(reason) => TokenError::Unchecked(hide(reason)),
                other => other,
            }
        })?;
        self.secrets.save(kind, &token).await?;
        Ok(())
    }

    async fn check(&self, kind: SecretKind, token: &SecretString) -> Result<(), TokenError> {
        match kind {
            SecretKind::AiKey(provider) => {
                match self.ai.for_kind(provider).check_key(token).await {
                    Ok(KeyCheck::Accepted) => Ok(()),
                    Ok(KeyCheck::Rejected(reason)) => Err(TokenError::Rejected(reason)),
                    Err(error) => Err(TokenError::Unchecked(error.to_string())),
                }
            }
            SecretKind::GithubToken => match self.host.check_token(token).await {
                Ok(TokenCheck::Accepted(_)) => Ok(()),
                Ok(TokenCheck::Rejected(reason)) => Err(TokenError::Rejected(reason)),
                Err(error) => Err(TokenError::Unchecked(error.to_string())),
            },
        }
    }
}

pub struct DeleteToken {
    pub secrets: Arc<dyn SecretStore>,
}

impl DeleteToken {
    pub async fn run(&self, kind: SecretKind) -> Result<(), TokenError> {
        Ok(self.secrets.delete(kind).await?)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SavedTokens {
    pub ai_keys: [(ProviderKind, bool); 3],
    pub github_token: bool,
}

impl SavedTokens {
    pub fn ai_key(&self, provider: ProviderKind) -> bool {
        self.ai_keys
            .iter()
            .any(|(kind, saved)| *kind == provider && *saved)
    }
}

pub struct ReadSavedTokens {
    pub secrets: Arc<dyn SecretStore>,
}

impl ReadSavedTokens {
    pub async fn run(&self) -> Result<SavedTokens, TokenError> {
        let mut ai_keys = ProviderKind::ALL.map(|kind| (kind, false));
        for (kind, saved) in &mut ai_keys {
            *saved = self.secrets.read(SecretKind::AiKey(*kind)).await?.is_some();
        }
        Ok(SavedTokens {
            ai_keys,
            github_token: self.secrets.read(SecretKind::GithubToken).await?.is_some(),
        })
    }
}

pub struct ReadPreferences {
    pub transactor: Arc<dyn Transactor>,
    pub store: Arc<dyn Store>,
}

impl ReadPreferences {
    pub async fn run(&self) -> Result<Settings, SettingsError> {
        let mut tx = self.transactor.begin().await?;
        let settings = self.store.settings(&mut *tx).await?;
        tx.commit().await?;
        Ok(settings)
    }
}

pub struct SavePreferences {
    pub transactor: Arc<dyn Transactor>,
    pub store: Arc<dyn Store>,
}

impl SavePreferences {
    pub async fn run(
        &self,
        provider: ProviderKind,
        model: &str,
        token_budget: u64,
        daily_review_limit: u32,
        scan: ScanPreferences,
    ) -> Result<Settings, SettingsError> {
        let checked = Settings::new(model, token_budget, daily_review_limit)?;
        let mut tx = self.transactor.begin().await?;
        let saved = self.store.settings(&mut *tx).await?;
        let settings = Settings {
            scan_interval_minutes: saved.scan_interval_minutes,
            auto_scan: saved.auto_scan,
            smart_routing: saved.smart_routing,
            model_low: saved.model_low,
            model_high: saved.model_high,
            ..checked.with_provider(provider)
        }
        .with_scan(scan)?;
        self.store.save_settings(&mut *tx, &settings).await?;
        tx.commit().await?;
        Ok(settings)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProviderOption {
    pub kind: ProviderKind,
    pub key_saved: bool,
}

pub struct ListAiProviders {
    pub secrets: Arc<dyn SecretStore>,
}

impl ListAiProviders {
    pub async fn run(&self) -> Result<Vec<ProviderOption>, TokenError> {
        let mut options = Vec::with_capacity(ProviderKind::ALL.len());
        for kind in ProviderKind::ALL {
            let key_saved = self.secrets.read(SecretKind::AiKey(kind)).await?.is_some();
            options.push(ProviderOption { kind, key_saved });
        }
        Ok(options)
    }
}

pub struct ListRepositories {
    pub transactor: Arc<dyn Transactor>,
    pub store: Arc<dyn Store>,
}

impl ListRepositories {
    pub async fn run(&self, page: PageRequest) -> Result<Page<Repository>, SettingsError> {
        let mut tx = self.transactor.begin().await?;
        let repositories = self.store.repositories(&mut *tx, page).await?;
        tx.commit().await?;
        Ok(repositories)
    }
}

pub struct AddRepository {
    pub transactor: Arc<dyn Transactor>,
    pub store: Arc<dyn Store>,
}

impl AddRepository {
    pub async fn run(&self, owner: &str, name: &str) -> Result<Repository, SettingsError> {
        let (owner, name) = (owner.trim(), name.trim());
        Repository::check_names(owner, name)?;
        let repository = Repository::watch(Uuid::now_v7(), owner.to_owned(), name.to_owned());
        let mut tx = self.transactor.begin().await?;
        self.store
            .insert_repository(&mut *tx, &repository)
            .await
            .map_err(|error| match error {
                StoreError::Conflict => SettingsError::AlreadyWatched,
                other => other.into(),
            })?;
        tx.commit().await?;
        Ok(repository)
    }
}

pub struct UpdateRepository {
    pub transactor: Arc<dyn Transactor>,
    pub store: Arc<dyn Store>,
}

impl UpdateRepository {
    pub async fn run(
        &self,
        id: Uuid,
        branch_pattern: &str,
        auto_post: bool,
    ) -> Result<Repository, SettingsError> {
        let mut tx = self.transactor.begin().await?;
        let mut repository = self
            .store
            .repository(&mut *tx, id)
            .await?
            .ok_or(SettingsError::UnknownRepository)?;
        repository.set_branch_pattern(branch_pattern)?;
        repository.auto_post = auto_post;
        self.store.update_repository(&mut *tx, &repository).await?;
        tx.commit().await?;
        Ok(repository)
    }
}

#[cfg(test)]
mod tests {
    use std::any::Any;
    use std::sync::atomic::{AtomicBool, Ordering};

    use async_trait::async_trait;
    use chrono::{TimeZone, Utc};

    use super::*;
    use crate::platform::port::ai_provider::{AiError, MockAiProvider};
    use crate::platform::port::ai_providers::MockAiProviders;
    use crate::platform::port::code_host::{Account, CodeHostError, MockCodeHost};
    use crate::platform::port::secret_store::MockSecretStore;
    use crate::platform::port::store::{MockStore, MockTransactor, Transaction, Tx};

    struct FakeTx(Arc<AtomicBool>);

    #[async_trait]
    impl Transaction for FakeTx {
        async fn commit(self: Box<Self>) -> Result<(), StoreError> {
            self.0.store(true, Ordering::SeqCst);
            Ok(())
        }

        fn as_any_mut(&mut self) -> &mut dyn Any {
            self
        }
    }

    fn transactor() -> (Arc<MockTransactor>, Arc<AtomicBool>) {
        let committed = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&committed);
        let mut transactor = MockTransactor::new();
        transactor
            .expect_begin()
            .returning(move || Ok(Box::new(FakeTx(Arc::clone(&flag))) as Box<Tx>));
        (Arc::new(transactor), committed)
    }

    fn registry(ai: MockAiProvider) -> Arc<dyn AiProviders> {
        let ai: Arc<dyn crate::platform::port::ai_provider::AiProvider> = Arc::new(ai);
        let mut providers = MockAiProviders::new();
        providers.expect_for_kind().returning(move |_| ai.clone());
        Arc::new(providers)
    }

    fn save_token(ai: MockAiProvider, host: MockCodeHost, secrets: MockSecretStore) -> SaveToken {
        SaveToken {
            ai: registry(ai),
            host: Arc::new(host),
            secrets: Arc::new(secrets),
        }
    }

    fn secrets_that_store_nothing() -> MockSecretStore {
        let mut secrets = MockSecretStore::new();
        secrets.expect_save().never();
        secrets
    }

    #[tokio::test]
    async fn a_rejected_ai_key_stores_nothing_and_says_why() {
        let mut ai = MockAiProvider::new();
        ai.expect_check_key()
            .returning(|_| Ok(KeyCheck::Rejected("bad key".into())));
        let flow = save_token(ai, MockCodeHost::new(), secrets_that_store_nothing());

        let saved = flow
            .run(SecretKind::AiKey(ProviderKind::Anthropic), "wrong".into())
            .await;

        assert_eq!(saved, Err(TokenError::Rejected("bad key".into())));
    }

    #[tokio::test]
    async fn a_rejected_github_token_stores_nothing_and_never_repeats_it() {
        let mut host = MockCodeHost::new();
        host.expect_check_token()
            .returning(|_| Ok(TokenCheck::Rejected("wrong-one is not valid".into())));
        let flow = save_token(MockAiProvider::new(), host, secrets_that_store_nothing());

        let saved = flow.run(SecretKind::GithubToken, "wrong-one".into()).await;

        assert_eq!(
            saved,
            Err(TokenError::Rejected("[token] is not valid".into()))
        );
    }

    #[tokio::test]
    async fn a_token_that_could_not_be_checked_is_not_stored() {
        let mut ai = MockAiProvider::new();
        ai.expect_check_key()
            .returning(|_| Err(AiError::Network("offline".into())));
        let mut host = MockCodeHost::new();
        host.expect_check_token()
            .returning(|_| Err(CodeHostError::Unauthorized));
        let flow = save_token(ai, host, secrets_that_store_nothing());

        for kind in [
            SecretKind::AiKey(ProviderKind::Anthropic),
            SecretKind::GithubToken,
        ] {
            let saved = flow.run(kind, "maybe".into()).await;

            assert!(matches!(saved, Err(TokenError::Unchecked(_))), "{saved:?}");
        }
    }

    #[tokio::test]
    async fn a_blank_token_is_refused_without_asking_anyone() {
        let flow = save_token(
            MockAiProvider::new(),
            MockCodeHost::new(),
            secrets_that_store_nothing(),
        );

        let saved = flow
            .run(SecretKind::AiKey(ProviderKind::Anthropic), "  \n".into())
            .await;

        assert_eq!(saved, Err(TokenError::Empty));
    }

    #[tokio::test]
    async fn an_accepted_token_is_stored_trimmed_under_its_kind() {
        let mut host = MockCodeHost::new();
        host.expect_check_token()
            .withf(|token| token.expose_secret() == "good")
            .returning(|_| {
                Ok(TokenCheck::Accepted(Account {
                    id: 1,
                    login: "octo".into(),
                }))
            });
        let mut secrets = MockSecretStore::new();
        secrets
            .expect_save()
            .withf(|kind, token| {
                *kind == SecretKind::GithubToken && token.expose_secret() == "good"
            })
            .once()
            .returning(|_, _| Ok(()));
        let flow = save_token(MockAiProvider::new(), host, secrets);

        let saved = flow.run(SecretKind::GithubToken, " good\n".into()).await;

        assert_eq!(saved, Ok(()));
    }

    #[tokio::test]
    async fn an_added_repository_is_committed_with_the_default_pattern_and_auto_post_off() {
        let (transactor, committed) = transactor();
        let mut store = MockStore::new();
        store
            .expect_insert_repository()
            .withf(|_, repository| repository.branch_pattern == "task/*" && !repository.auto_post)
            .once()
            .returning(|_, _| Ok(()));
        let flow = AddRepository {
            transactor,
            store: Arc::new(store),
        };

        let added = flow.run(" acme ", "web").await.unwrap();

        assert_eq!((added.owner.as_str(), added.name.as_str()), ("acme", "web"));
        assert!(committed.load(Ordering::SeqCst));
    }

    #[tokio::test]
    async fn a_repository_already_watched_is_refused_and_nothing_is_committed() {
        let (transactor, committed) = transactor();
        let mut store = MockStore::new();
        store
            .expect_insert_repository()
            .returning(|_, _| Err(StoreError::Conflict));
        let flow = AddRepository {
            transactor,
            store: Arc::new(store),
        };

        let added = flow.run("acme", "web").await;

        assert_eq!(added, Err(SettingsError::AlreadyWatched));
        assert!(!committed.load(Ordering::SeqCst));
    }

    #[tokio::test]
    async fn an_update_changes_pattern_and_auto_post_and_keeps_the_feedback_mark() {
        let (transactor, committed) = transactor();
        let mark = Utc.with_ymd_and_hms(2026, 1, 2, 3, 4, 5).single();
        let mut store = MockStore::new();
        store.expect_repository().returning(move |_, id| {
            let mut repository = Repository::watch(id, "acme".into(), "web".into());
            repository.feedback_mark = mark;
            Ok(Some(repository))
        });
        store
            .expect_update_repository()
            .withf(move |_, repository| {
                repository.auto_post
                    && repository.branch_pattern == "fix/*"
                    && repository.feedback_mark == mark
            })
            .once()
            .returning(|_, _| Ok(()));
        let flow = UpdateRepository {
            transactor,
            store: Arc::new(store),
        };

        flow.run(Uuid::nil(), "fix/*", true).await.unwrap();

        assert!(committed.load(Ordering::SeqCst));
    }

    #[tokio::test]
    async fn a_name_that_is_not_a_repository_name_opens_no_transaction() {
        let flow = AddRepository {
            transactor: Arc::new(MockTransactor::new()),
            store: Arc::new(MockStore::new()),
        };

        let added = flow.run("acme", "../web").await;

        assert_eq!(added, Err(SettingsError::Invalid(InvalidInput::Name)));
    }

    #[tokio::test]
    async fn an_update_of_an_unknown_repository_or_a_bad_pattern_commits_nothing() {
        let (transactor, committed) = transactor();
        let mut store = MockStore::new();
        store.expect_repository().returning(|_, id| {
            Ok((!id.is_nil()).then(|| Repository::watch(id, "acme".into(), "web".into())))
        });
        store.expect_update_repository().never();
        let flow = UpdateRepository {
            transactor,
            store: Arc::new(store),
        };

        let unknown = flow.run(Uuid::nil(), "fix/*", true).await;
        let invalid = flow.run(Uuid::max(), "[", true).await;

        assert_eq!(unknown, Err(SettingsError::UnknownRepository));
        assert_eq!(
            invalid,
            Err(SettingsError::Invalid(InvalidInput::BranchPattern))
        );
        assert!(!committed.load(Ordering::SeqCst));
    }

    #[tokio::test]
    async fn a_key_is_checked_with_the_chosen_provider_and_stored_under_its_entry() {
        let mut accepting = MockAiProvider::new();
        accepting
            .expect_check_key()
            .once()
            .returning(|_| Ok(KeyCheck::Accepted));
        let accepting: Arc<dyn crate::platform::port::ai_provider::AiProvider> =
            Arc::new(accepting);
        let mut providers = MockAiProviders::new();
        providers
            .expect_for_kind()
            .withf(|kind| *kind == ProviderKind::OpenAi)
            .once()
            .returning(move |_| accepting.clone());
        let mut secrets = MockSecretStore::new();
        secrets
            .expect_save()
            .withf(|kind, _| *kind == SecretKind::AiKey(ProviderKind::OpenAi))
            .once()
            .returning(|_, _| Ok(()));
        let flow = SaveToken {
            ai: Arc::new(providers),
            host: Arc::new(MockCodeHost::new()),
            secrets: Arc::new(secrets),
        };

        let saved = flow
            .run(SecretKind::AiKey(ProviderKind::OpenAi), "k".into())
            .await;

        assert_eq!(saved, Ok(()));
    }

    #[tokio::test]
    async fn an_accepted_key_that_the_keychain_refuses_reports_it_without_the_key() {
        let mut ai = MockAiProvider::new();
        ai.expect_check_key().returning(|_| Ok(KeyCheck::Accepted));
        let mut secrets = MockSecretStore::new();
        secrets
            .expect_save()
            .returning(|_, _| Err(SecretError::Failed("locked".into())));
        let flow = save_token(ai, MockCodeHost::new(), secrets);

        let saved = flow
            .run(SecretKind::AiKey(ProviderKind::Gemini), "sekret".into())
            .await;

        let Err(TokenError::Keychain(error)) = saved else {
            panic!("expected a keychain error");
        };
        assert!(!error.to_string().contains("sekret"));
    }

    #[tokio::test]
    async fn saved_tokens_and_provider_options_report_each_providers_key() {
        let mut secrets = MockSecretStore::new();
        secrets.expect_read().returning(|kind| {
            Ok((kind == SecretKind::AiKey(ProviderKind::Gemini)).then(|| SecretString::from("x")))
        });
        let secrets: Arc<dyn SecretStore> = Arc::new(secrets);

        let saved = ReadSavedTokens {
            secrets: secrets.clone(),
        }
        .run()
        .await
        .unwrap();
        let options = ListAiProviders { secrets }.run().await.unwrap();

        assert!(saved.ai_key(ProviderKind::Gemini));
        assert!(!saved.ai_key(ProviderKind::Anthropic));
        assert!(!saved.github_token);
        let flags: Vec<_> = options.iter().map(|o| (o.kind, o.key_saved)).collect();
        assert_eq!(
            flags,
            vec![
                (ProviderKind::Anthropic, false),
                (ProviderKind::OpenAi, false),
                (ProviderKind::Gemini, true)
            ]
        );
    }

    #[tokio::test]
    async fn preferences_are_saved_with_the_provider_and_invalid_input_commits_nothing() {
        let (transactor, committed) = transactor();
        let mut store = MockStore::new();
        store
            .expect_settings()
            .returning(|_| Ok(Settings::default()));
        store
            .expect_save_settings()
            .withf(|_, settings| settings.provider == ProviderKind::OpenAi)
            .once()
            .returning(|_, _| Ok(()));
        let flow = SavePreferences {
            transactor,
            store: Arc::new(store),
        };

        let saved = flow
            .run(
                ProviderKind::OpenAi,
                "gpt-5",
                10,
                2,
                ScanPreferences::default(),
            )
            .await
            .unwrap();
        let refused = flow
            .run(
                ProviderKind::Gemini,
                "bad model",
                10,
                2,
                ScanPreferences::default(),
            )
            .await;

        assert_eq!(saved.provider, ProviderKind::OpenAi);
        assert_eq!(refused, Err(SettingsError::Invalid(InvalidInput::Model)));
        assert!(committed.load(Ordering::SeqCst));
    }

    #[tokio::test]
    async fn omitted_scan_preferences_keep_the_saved_ones_and_bad_ones_save_nothing() {
        let (transactor, _) = transactor();
        let mut store = MockStore::new();
        store.expect_settings().returning(|_| {
            Ok(Settings {
                scan_interval_minutes: 30,
                auto_scan: false,
                ..Settings::default()
            })
        });
        store
            .expect_save_settings()
            .withf(|_, s| s.scan_interval_minutes == 30 && !s.auto_scan)
            .once()
            .returning(|_, _| Ok(()));
        let flow = SavePreferences {
            transactor,
            store: Arc::new(store),
        };

        let kept = flow
            .run(
                ProviderKind::Anthropic,
                "m",
                10,
                2,
                ScanPreferences::default(),
            )
            .await
            .unwrap();
        let refused = flow
            .run(
                ProviderKind::Anthropic,
                "m",
                10,
                2,
                ScanPreferences {
                    scan_interval_minutes: Some(0),
                    ..Default::default()
                },
            )
            .await;

        assert_eq!((kept.scan_interval_minutes, kept.auto_scan), (30, false));
        assert_eq!(
            refused,
            Err(SettingsError::Invalid(InvalidInput::ScanInterval))
        );
    }
}
