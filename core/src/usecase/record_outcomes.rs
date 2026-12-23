use std::sync::Arc;

use chrono::{DateTime, Utc};
use secrecy::SecretString;
use uuid::Uuid;

use crate::domain::finding::{Finding, Placement, Verdict};
use crate::domain::repository::Repository;
use crate::domain::review::Review;
use crate::platform::port::code_host::{CodeHost, CodeHostError, RepoName, ReviewComment};
use crate::platform::port::secret_store::{SecretKind, SecretStore};
use crate::platform::port::store::{CommentOutcome, Store, StoreError, Transactor};
use crate::usecase::backoff::with_backoff;
use crate::usecase::post_review::comment_body;
use crate::usecase::reviews::all_findings;

const REVIEWS_PER_SCAN: u32 = 20;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum RecordOutcomesError {
    #[error(transparent)]
    Store(#[from] StoreError),
    #[error("the GitHub token could not be read: {0}")]
    Token(String),
    #[error("what became of the comments on #{number} could not be read: {error}")]
    Read { number: u64, error: CodeHostError },
}

enum Fate {
    Merged(Vec<ReviewComment>),
    ClosedUnmerged,
    Open,
}

pub struct RecordOutcomes {
    pub transactor: Arc<dyn Transactor>,
    pub store: Arc<dyn Store>,
    pub secrets: Arc<dyn SecretStore>,
    pub host: Arc<dyn CodeHost>,
}

impl RecordOutcomes {
    pub async fn run(
        &self,
        repository: &Repository,
        now: DateTime<Utc>,
    ) -> Result<(), RecordOutcomesError> {
        let due = self.due(repository.id).await?;
        if due.is_empty() {
            return Ok(());
        }
        let token = self
            .secrets
            .read(SecretKind::GithubToken)
            .await
            .map_err(|error| RecordOutcomesError::Token(error.to_string()))?
            .ok_or_else(|| RecordOutcomesError::Token("no GitHub token is saved".to_owned()))?;
        let repo = RepoName {
            owner: repository.owner.clone(),
            name: repository.name.clone(),
        };
        let mut recorded = 0;
        let mut failed = None;
        for review in due {
            match self.record(&token, &repo, &review, now).await {
                Ok(written) => recorded += written,
                Err(error) => {
                    if let Err(error) = self.put_back(review.state().id, now).await {
                        tracing::warn!(review = %review.state().id, %error, "not put back");
                    }
                    failed.get_or_insert(error);
                }
            }
        }
        tracing::info!(repository = %repository.id, recorded, "comment outcomes recorded");
        failed.map_or(Ok(()), Err)
    }

    async fn record(
        &self,
        token: &SecretString,
        repo: &RepoName,
        review: &Review,
        now: DateTime<Utc>,
    ) -> Result<usize, RecordOutcomesError> {
        let number = review.state().number;
        let fate = self
            .fate(token, repo, number)
            .await
            .map_err(|error| RecordOutcomesError::Read { number, error })?;
        Ok(match fate {
            Fate::Merged(comments) => self.settle(review, &comments, now).await?,
            Fate::ClosedUnmerged => self.settle(review, &[], now).await?,
            Fate::Open => {
                self.put_back(review.state().id, now).await?;
                0
            }
        })
    }

    async fn due(&self, repository_id: Uuid) -> Result<Vec<Review>, StoreError> {
        let mut tx = self.transactor.begin().await?;
        let due = self
            .store
            .unsettled_posted_reviews(&mut *tx, repository_id, REVIEWS_PER_SCAN)
            .await?;
        tx.commit().await?;
        Ok(due)
    }

    async fn fate(
        &self,
        token: &SecretString,
        repo: &RepoName,
        number: u64,
    ) -> Result<Fate, CodeHostError> {
        let pull = with_backoff(|| self.host.pull_request(token, repo, number)).await?;
        if pull.merged_at.is_some() {
            let comments = with_backoff(|| self.host.review_comments(token, repo, number)).await?;
            return Ok(Fate::Merged(comments));
        }
        Ok(if pull.closed {
            Fate::ClosedUnmerged
        } else {
            Fate::Open
        })
    }

    async fn settle(
        &self,
        review: &Review,
        comments: &[ReviewComment],
        now: DateTime<Utc>,
    ) -> Result<usize, StoreError> {
        let mut tx = self.transactor.begin().await?;
        let review_id = review.state().id;
        let findings = all_findings(self.store.as_ref(), &mut *tx, review_id).await?;
        let outcomes = outcomes(review, &findings, comments);
        for (finding_id, outcome) in &outcomes {
            self.store
                .record_outcome(&mut *tx, *finding_id, *outcome, now)
                .await?;
        }
        self.store.settle_outcomes(&mut *tx, review_id, now).await?;
        tx.commit().await?;
        Ok(outcomes.len())
    }

    async fn put_back(&self, review_id: Uuid, now: DateTime<Utc>) -> Result<(), StoreError> {
        let mut tx = self.transactor.begin().await?;
        self.store
            .mark_outcome_checked(&mut *tx, review_id, now)
            .await?;
        tx.commit().await
    }
}

fn outcomes(
    review: &Review,
    findings: &[Finding],
    comments: &[ReviewComment],
) -> Vec<(Uuid, CommentOutcome)> {
    let Some(posted) = &review.state().github else {
        return Vec::new();
    };
    let mut own: Vec<&ReviewComment> = comments
        .iter()
        .filter(|comment| {
            comment.review_id == Some(posted.review_id) && comment.in_reply_to.is_none()
        })
        .collect();
    own.sort_by_key(|comment| comment.id);
    findings
        .iter()
        .filter(|finding| {
            finding.verdict == Verdict::Confirmed && finding.placement == Placement::Line
        })
        .filter_map(|finding| {
            let path = &finding.location.as_ref()?.path;
            let body = comment_body(finding);
            let at = own
                .iter()
                .position(|comment| comment.path == *path && comment.body == body)?;
            let outcome = match own.remove(at).line {
                Some(_) => CommentOutcome::Unchanged,
                None => CommentOutcome::Changed,
            };
            Some((finding.id, outcome))
        })
        .collect()
}
