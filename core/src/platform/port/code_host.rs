use std::time::Duration;

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use secrecy::SecretString;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepoName {
    pub owner: String,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Account {
    pub id: u64,
    pub login: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TokenCheck {
    Accepted(Account),
    Rejected(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PullRequest {
    pub number: u64,
    pub title: String,
    pub body: String,
    pub author: Option<Account>,
    pub head_branch: String,
    pub head_sha: String,
    pub head_in_repository: bool,
    pub base_branch: String,
    pub base_sha: String,
    pub draft: bool,
    pub changed_files: Option<u64>,
    pub closed: bool,
    pub merged_at: Option<DateTime<Utc>>,
    pub labels: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChangedFile {
    pub path: String,
    pub previous_path: Option<String>,
    pub status: String,
    pub patch: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReviewComment {
    pub id: u64,
    pub review_id: Option<u64>,
    pub in_reply_to: Option<u64>,
    pub author: Option<Account>,
    pub body: String,
    pub path: String,
    pub line: Option<u64>,
    pub reaction_count: u64,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IssueComment {
    pub id: u64,
    pub author: Option<Account>,
    pub body: String,
    pub reaction_count: u64,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PullReview {
    pub id: u64,
    pub author: Option<Account>,
    pub body: String,
    pub state: String,
    pub commit_id: Option<String>,
    pub marked_head: Option<String>,
    pub submitted_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommentKind {
    Review,
    Issue,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reaction {
    pub author: Option<Account>,
    pub content: String,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Commit {
    pub sha: String,
    pub message: String,
    pub author: Option<Account>,
    pub committed_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiffSide {
    Old,
    New,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewComment {
    pub path: String,
    pub side: DiffSide,
    pub line: u64,
    pub start_line: Option<u64>,
    pub body: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewReview {
    pub commit_id: String,
    pub summary: String,
    pub comments: Vec<NewComment>,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CodeHostError {
    #[error("GitHub rejected the token")]
    Unauthorized,
    #[error("GitHub denied access: {0}")]
    Forbidden(String),
    #[error("GitHub found nothing: {0}")]
    NotFound(String),
    #[error("GitHub refused the content: {0}")]
    Unprocessable(String),
    #[error("GitHub rate limit reached")]
    RateLimited {
        retry_after: Option<Duration>,
        reset_at: Option<DateTime<Utc>>,
    },
    #[error("GitHub is unavailable, status {0}")]
    Unavailable(u16),
    #[error("GitHub could not be reached: {0}")]
    Network(String),
    #[error("GitHub sent an unexpected response: {0}")]
    UnexpectedResponse(String),
    #[error("request not sent: {0}")]
    InvalidRequest(String),
}

#[cfg_attr(test, mockall::automock)]
#[async_trait]
pub trait CodeHost: Send + Sync {
    async fn check_token(&self, token: &SecretString) -> Result<TokenCheck, CodeHostError>;

    async fn head_commit(
        &self,
        token: &SecretString,
        repo: &RepoName,
    ) -> Result<String, CodeHostError>;

    async fn open_pull_requests(
        &self,
        token: &SecretString,
        repo: &RepoName,
    ) -> Result<Vec<PullRequest>, CodeHostError>;

    async fn closed_pull_requests(
        &self,
        token: &SecretString,
        repo: &RepoName,
    ) -> Result<Vec<PullRequest>, CodeHostError>;

    async fn pull_request(
        &self,
        token: &SecretString,
        repo: &RepoName,
        number: u64,
    ) -> Result<PullRequest, CodeHostError>;

    async fn changed_files(
        &self,
        token: &SecretString,
        repo: &RepoName,
        number: u64,
    ) -> Result<Vec<ChangedFile>, CodeHostError>;

    async fn review_comments(
        &self,
        token: &SecretString,
        repo: &RepoName,
        number: u64,
    ) -> Result<Vec<ReviewComment>, CodeHostError>;

    async fn issue_comments(
        &self,
        token: &SecretString,
        repo: &RepoName,
        number: u64,
    ) -> Result<Vec<IssueComment>, CodeHostError>;

    async fn reviews(
        &self,
        token: &SecretString,
        repo: &RepoName,
        number: u64,
    ) -> Result<Vec<PullReview>, CodeHostError>;

    async fn commits(
        &self,
        token: &SecretString,
        repo: &RepoName,
        number: u64,
    ) -> Result<Vec<Commit>, CodeHostError>;

    async fn reactions(
        &self,
        token: &SecretString,
        repo: &RepoName,
        kind: CommentKind,
        comment_id: u64,
    ) -> Result<Vec<Reaction>, CodeHostError>;

    async fn has_write_access(
        &self,
        token: &SecretString,
        repo: &RepoName,
        login: &str,
    ) -> Result<bool, CodeHostError>;

    async fn create_review(
        &self,
        token: &SecretString,
        repo: &RepoName,
        number: u64,
        review: &NewReview,
    ) -> Result<u64, CodeHostError>;
}
