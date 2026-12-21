use pr_reviewer_core::domain::pagination::Page;
use pr_reviewer_core::domain::repository::{Repository, Settings};
use pr_reviewer_core::usecase::settings::SavedTokens;
use serde::Serialize;
use uuid::Uuid;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SavedTokensResponse {
    ai_key: bool,
    github_token: bool,
}

impl From<SavedTokens> for SavedTokensResponse {
    fn from(saved: SavedTokens) -> Self {
        Self {
            ai_key: saved.ai_key,
            github_token: saved.github_token,
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PreferencesResponse {
    model: String,
    token_budget: u64,
    daily_review_limit: u32,
}

impl From<Settings> for PreferencesResponse {
    fn from(settings: Settings) -> Self {
        Self {
            model: settings.model,
            token_budget: settings.token_budget,
            daily_review_limit: settings.daily_review_limit,
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RepositoryResponse {
    id: Uuid,
    owner: String,
    name: String,
    branch_pattern: String,
    auto_post: bool,
}

impl From<Repository> for RepositoryResponse {
    fn from(repository: Repository) -> Self {
        Self {
            id: repository.id,
            owner: repository.owner,
            name: repository.name,
            branch_pattern: repository.branch_pattern,
            auto_post: repository.auto_post,
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PageResponse<T> {
    items: Vec<T>,
    total: u64,
    page: u32,
    per_page: u32,
}

impl<T, U: From<T>> From<Page<T>> for PageResponse<U> {
    fn from(page: Page<T>) -> Self {
        Self {
            items: page.items.into_iter().map(U::from).collect(),
            total: page.total,
            page: page.request.page(),
            per_page: page.request.per_page(),
        }
    }
}
