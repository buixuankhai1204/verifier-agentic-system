use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::platform::port::code_host::{
    Account, ChangedFile, Commit, DiffSide, IssueComment, NewComment, PullRequest, PullReview,
    Reaction, ReviewComment,
};

#[derive(Deserialize)]
pub struct User {
    id: u64,
    login: String,
}

impl From<User> for Account {
    fn from(user: User) -> Self {
        Account {
            id: user.id,
            login: user.login,
        }
    }
}

#[derive(Deserialize)]
struct RepoId {
    id: u64,
}

#[derive(Deserialize)]
struct Branch {
    #[serde(rename = "ref")]
    name: String,
    sha: String,
    repo: Option<RepoId>,
}

#[derive(Deserialize)]
struct Label {
    name: String,
}

#[derive(Deserialize)]
pub struct Pull {
    number: u64,
    title: String,
    body: Option<String>,
    user: Option<User>,
    head: Branch,
    base: Branch,
    #[serde(default)]
    draft: bool,
    changed_files: Option<u64>,
    state: String,
    merged_at: Option<DateTime<Utc>>,
    #[serde(default)]
    labels: Vec<Label>,
}

impl From<Pull> for PullRequest {
    fn from(pull: Pull) -> Self {
        let head_in_repository = matches!(
            (&pull.head.repo, &pull.base.repo),
            (Some(head), Some(base)) if head.id == base.id
        );
        PullRequest {
            number: pull.number,
            title: pull.title,
            body: pull.body.unwrap_or_default(),
            author: pull.user.map(Account::from),
            head_branch: pull.head.name,
            head_sha: pull.head.sha,
            head_in_repository,
            base_branch: pull.base.name,
            base_sha: pull.base.sha,
            draft: pull.draft,
            changed_files: pull.changed_files,
            closed: pull.state == "closed",
            merged_at: pull.merged_at,
            labels: pull.labels.into_iter().map(|label| label.name).collect(),
        }
    }
}

#[derive(Deserialize)]
pub struct File {
    filename: String,
    previous_filename: Option<String>,
    status: String,
    patch: Option<String>,
}

impl From<File> for ChangedFile {
    fn from(file: File) -> Self {
        ChangedFile {
            path: file.filename,
            previous_path: file.previous_filename,
            status: file.status,
            patch: file.patch,
        }
    }
}

#[derive(Default, Deserialize)]
struct ReactionSummary {
    total_count: u64,
}

#[derive(Deserialize)]
pub struct LineComment {
    id: u64,
    pull_request_review_id: Option<u64>,
    in_reply_to_id: Option<u64>,
    user: Option<User>,
    body: String,
    path: String,
    line: Option<u64>,
    #[serde(default)]
    reactions: ReactionSummary,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
}

impl From<LineComment> for ReviewComment {
    fn from(comment: LineComment) -> Self {
        ReviewComment {
            id: comment.id,
            review_id: comment.pull_request_review_id,
            in_reply_to: comment.in_reply_to_id,
            author: comment.user.map(Account::from),
            body: comment.body,
            path: comment.path,
            line: comment.line,
            reaction_count: comment.reactions.total_count,
            created_at: comment.created_at,
            updated_at: comment.updated_at,
        }
    }
}

#[derive(Deserialize)]
pub struct ThreadComment {
    id: u64,
    user: Option<User>,
    body: Option<String>,
    #[serde(default)]
    reactions: ReactionSummary,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
}

impl From<ThreadComment> for IssueComment {
    fn from(comment: ThreadComment) -> Self {
        IssueComment {
            id: comment.id,
            author: comment.user.map(Account::from),
            body: comment.body.unwrap_or_default(),
            reaction_count: comment.reactions.total_count,
            created_at: comment.created_at,
            updated_at: comment.updated_at,
        }
    }
}

#[derive(Deserialize)]
pub struct Review {
    id: u64,
    user: Option<User>,
    body: Option<String>,
    state: String,
    commit_id: Option<String>,
    submitted_at: Option<DateTime<Utc>>,
}

impl From<Review> for PullReview {
    fn from(review: Review) -> Self {
        let body = review.body.unwrap_or_default();
        PullReview {
            id: review.id,
            author: review.user.map(Account::from),
            marked_head: super::marker::head_of(&body),
            body,
            state: review.state,
            commit_id: review.commit_id,
            submitted_at: review.submitted_at,
        }
    }
}

#[derive(Deserialize)]
pub struct Emoji {
    user: Option<User>,
    content: String,
    created_at: DateTime<Utc>,
}

impl From<Emoji> for Reaction {
    fn from(emoji: Emoji) -> Self {
        Reaction {
            author: emoji.user.map(Account::from),
            content: emoji.content,
            created_at: emoji.created_at,
        }
    }
}

#[derive(Deserialize)]
struct Signature {
    date: Option<DateTime<Utc>>,
}

#[derive(Deserialize)]
struct CommitBody {
    message: String,
    committer: Option<Signature>,
}

#[derive(Deserialize)]
pub struct PullCommit {
    sha: String,
    commit: CommitBody,
    author: Option<User>,
}

impl From<PullCommit> for Commit {
    fn from(entry: PullCommit) -> Self {
        Commit {
            sha: entry.sha,
            message: entry.commit.message,
            author: entry.author.map(Account::from),
            committed_at: entry.commit.committer.and_then(|signature| signature.date),
        }
    }
}

#[derive(Deserialize)]
pub struct Permission {
    pub permission: String,
}

#[derive(Deserialize)]
pub struct Created {
    pub id: u64,
}

#[derive(Serialize)]
pub struct ReviewRequest<'a> {
    pub commit_id: &'a str,
    pub event: &'static str,
    pub body: String,
    pub comments: Vec<CommentRequest<'a>>,
}

#[derive(Serialize)]
pub struct CommentRequest<'a> {
    path: &'a str,
    body: &'a str,
    side: &'static str,
    line: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    start_line: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    start_side: Option<&'static str>,
}

impl<'a> From<&'a NewComment> for CommentRequest<'a> {
    fn from(comment: &'a NewComment) -> Self {
        let side = match comment.side {
            DiffSide::Old => "LEFT",
            DiffSide::New => "RIGHT",
        };
        let start_line = comment.start_line.filter(|start| *start < comment.line);
        CommentRequest {
            path: &comment.path,
            body: &comment.body,
            side,
            line: comment.line,
            start_line,
            start_side: start_line.map(|_| side),
        }
    }
}
