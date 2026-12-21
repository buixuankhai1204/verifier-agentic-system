use chrono::{DateTime, Utc};
use uuid::Uuid;

pub const DEFAULT_BRANCH_PATTERN: &str = "task/*";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Repository {
    pub id: Uuid,
    pub owner: String,
    pub name: String,
    pub branch_pattern: String,
    pub auto_post: bool,
    pub feedback_mark: Option<DateTime<Utc>>,
}

impl Repository {
    pub fn watch(id: Uuid, owner: String, name: String) -> Self {
        Self {
            id,
            owner,
            name,
            branch_pattern: DEFAULT_BRANCH_PATTERN.to_owned(),
            auto_post: false,
            feedback_mark: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settings {
    pub model: String,
    pub token_budget: u64,
    pub daily_review_limit: u32,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            model: "claude-opus-5-5".to_owned(),
            token_budget: 1_500_000,
            daily_review_limit: 20,
        }
    }
}
