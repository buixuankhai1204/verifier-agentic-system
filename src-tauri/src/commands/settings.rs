use std::sync::Arc;

use pr_reviewer_core::domain::pagination::{DEFAULT_PER_PAGE, PageRequest};
use pr_reviewer_core::domain::provider::ProviderKind;
use pr_reviewer_core::platform::port::ai_provider::AiProvider;
use pr_reviewer_core::platform::port::code_host::CodeHost;
use pr_reviewer_core::platform::port::secret_store::{SecretKind, SecretStore};
use pr_reviewer_core::platform::port::store::{Store, Transactor};
use pr_reviewer_core::usecase::settings::{
    AddRepository, DeleteToken, ListRepositories, ReadPreferences, ReadSavedTokens,
    SavePreferences, SaveToken, UpdateRepository,
};
use secrecy::SecretString;
use serde::Deserialize;
use tauri::State;
use uuid::Uuid;

use super::response::{PageResponse, PreferencesResponse, RepositoryResponse, SavedTokensResponse};

pub struct SettingsFlows {
    save_token: SaveToken,
    delete_token: DeleteToken,
    read_saved_tokens: ReadSavedTokens,
    read_preferences: ReadPreferences,
    save_preferences: SavePreferences,
    list_repositories: ListRepositories,
    add_repository: AddRepository,
    update_repository: UpdateRepository,
}

impl SettingsFlows {
    pub fn new(
        ai: Arc<dyn AiProvider>,
        host: Arc<dyn CodeHost>,
        secrets: Arc<dyn SecretStore>,
        transactor: Arc<dyn Transactor>,
        store: Arc<dyn Store>,
    ) -> Self {
        Self {
            save_token: SaveToken {
                ai,
                host,
                secrets: secrets.clone(),
            },
            delete_token: DeleteToken {
                secrets: secrets.clone(),
            },
            read_saved_tokens: ReadSavedTokens { secrets },
            read_preferences: ReadPreferences {
                transactor: transactor.clone(),
                store: store.clone(),
            },
            save_preferences: SavePreferences {
                transactor: transactor.clone(),
                store: store.clone(),
            },
            list_repositories: ListRepositories {
                transactor: transactor.clone(),
                store: store.clone(),
            },
            add_repository: AddRepository {
                transactor: transactor.clone(),
                store: store.clone(),
            },
            update_repository: UpdateRepository { transactor, store },
        }
    }
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TokenKind {
    AiKey,
    GithubToken,
}

impl From<TokenKind> for SecretKind {
    fn from(kind: TokenKind) -> Self {
        match kind {
            TokenKind::AiKey => Self::AiKey(ProviderKind::Anthropic),
            TokenKind::GithubToken => Self::GithubToken,
        }
    }
}

type Reply<T> = Result<T, String>;

fn reason(error: impl std::error::Error) -> String {
    error.to_string()
}

#[tauri::command]
pub async fn save_token(
    flows: State<'_, SettingsFlows>,
    kind: TokenKind,
    token: String,
) -> Reply<()> {
    let token = SecretString::from(token);
    flows
        .save_token
        .run(kind.into(), token)
        .await
        .map_err(reason)
}

#[tauri::command]
pub async fn delete_token(flows: State<'_, SettingsFlows>, kind: TokenKind) -> Reply<()> {
    flows.delete_token.run(kind.into()).await.map_err(reason)
}

#[tauri::command]
pub async fn saved_tokens(flows: State<'_, SettingsFlows>) -> Reply<SavedTokensResponse> {
    let saved = flows.read_saved_tokens.run().await.map_err(reason)?;
    Ok(saved.into())
}

#[tauri::command]
pub async fn preferences(flows: State<'_, SettingsFlows>) -> Reply<PreferencesResponse> {
    let settings = flows.read_preferences.run().await.map_err(reason)?;
    Ok(settings.into())
}

#[tauri::command]
pub async fn save_preferences(
    flows: State<'_, SettingsFlows>,
    model: String,
    token_budget: u64,
    daily_review_limit: u32,
) -> Reply<PreferencesResponse> {
    let settings = flows
        .save_preferences
        .run(&model, token_budget, daily_review_limit)
        .await
        .map_err(reason)?;
    Ok(settings.into())
}

#[tauri::command]
pub async fn list_repositories(
    flows: State<'_, SettingsFlows>,
    page: u32,
    per_page: Option<u32>,
) -> Reply<PageResponse<RepositoryResponse>> {
    let request = PageRequest::new(page, per_page.unwrap_or(DEFAULT_PER_PAGE));
    let repositories = flows.list_repositories.run(request).await.map_err(reason)?;
    Ok(repositories.into())
}

#[tauri::command]
pub async fn add_repository(
    flows: State<'_, SettingsFlows>,
    owner: String,
    name: String,
) -> Reply<RepositoryResponse> {
    let repository = flows
        .add_repository
        .run(&owner, &name)
        .await
        .map_err(reason)?;
    Ok(repository.into())
}

#[tauri::command]
pub async fn update_repository(
    flows: State<'_, SettingsFlows>,
    id: Uuid,
    branch_pattern: String,
    auto_post: bool,
) -> Reply<RepositoryResponse> {
    let repository = flows
        .update_repository
        .run(id, &branch_pattern, auto_post)
        .await
        .map_err(reason)?;
    Ok(repository.into())
}
