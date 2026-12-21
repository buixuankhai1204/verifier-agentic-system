use std::sync::Arc;

use secrecy::SecretString;
use uuid::Uuid;

use crate::domain::anchoring::clean_text;
use crate::domain::finding::{DiffSide, Finding, Placement, Verdict};
use crate::domain::pagination::{MAX_PER_PAGE, PageRequest};
use crate::domain::repository::Repository;
use crate::domain::review::{GithubIds, IllegalTransition, Review, ReviewStatus};
use crate::platform::port::code_host::{
    Account, CodeHost, CodeHostError, DiffSide as CommentSide, NewComment, NewReview, PullReview,
    RepoName, TokenCheck,
};
use crate::platform::port::secret_store::{SecretKind, SecretStore};
use crate::platform::port::store::{Store, StoreError, Transactor, Tx};
use crate::usecase::run_review::summary_of;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PostReviewError {
    #[error("there is no such review")]
    UnknownReview,
    #[error("this repository is no longer watched")]
    UnknownRepository,
    #[error(transparent)]
    NotADraft(#[from] IllegalTransition),
    #[error(transparent)]
    Store(#[from] StoreError),
}

struct Draft {
    review: Review,
    repository: Repository,
    findings: Vec<Finding>,
}

enum Claim {
    AlreadyPosted(Review),
    Claimed(Draft),
}

enum Delivery {
    Posted(u64),
    HeadMoved,
}

pub struct PostReview {
    pub transactor: Arc<dyn Transactor>,
    pub store: Arc<dyn Store>,
    pub secrets: Arc<dyn SecretStore>,
    pub host: Arc<dyn CodeHost>,
}

impl PostReview {
    pub async fn post(&self, review_id: Uuid) -> Result<Review, PostReviewError> {
        let draft = match self.claim(review_id).await? {
            Claim::AlreadyPosted(review) => return Ok(review),
            Claim::Claimed(draft) => draft,
        };
        let delivery = self.deliver(&draft).await;
        let review = self.settle(review_id, delivery).await?;
        tracing::info!(
            review = %review_id,
            status = ?review.state().status,
            "the post ended"
        );
        Ok(review)
    }

    async fn claim(&self, review_id: Uuid) -> Result<Claim, PostReviewError> {
        let mut tx = self.transactor.begin().await?;
        let mut review = self.review(&mut tx, review_id).await?;
        if review.state().status == ReviewStatus::Posted {
            return Ok(Claim::AlreadyPosted(review));
        }
        review.start_posting()?;
        let repository = self
            .store
            .repository(&mut *tx, review.state().repository_id)
            .await?
            .ok_or(PostReviewError::UnknownRepository)?;
        let mut findings = Vec::new();
        for page in 1.. {
            let found = self
                .store
                .findings(&mut *tx, review_id, PageRequest::new(page, MAX_PER_PAGE))
                .await?;
            let last = found.items.len() < MAX_PER_PAGE as usize;
            findings.extend(found.items);
            if last {
                break;
            }
        }
        self.store.update_review(&mut *tx, &review).await?;
        tx.commit().await?;
        Ok(Claim::Claimed(Draft {
            review,
            repository,
            findings,
        }))
    }

    async fn deliver(&self, draft: &Draft) -> Result<Delivery, String> {
        let token = self
            .secrets
            .read(SecretKind::GithubToken)
            .await
            .map_err(|error| error.to_string())?
            .ok_or("no GitHub token is saved")?;
        let repo = RepoName {
            owner: draft.repository.owner.clone(),
            name: draft.repository.name.clone(),
        };
        let number = draft.review.state().number;
        let reviewed = &draft.review.state().head_sha;
        let account = self.account(&token).await?;
        let pull = self
            .host
            .pull_request(&token, &repo, number)
            .await
            .map_err(reason)?;
        let existing = self
            .host
            .reviews(&token, &repo, number)
            .await
            .map_err(reason)?;
        if let Some(found) = existing
            .iter()
            .find(|review| is_own_post(review, &account, reviewed))
        {
            return Ok(Delivery::Posted(found.id));
        }
        if pull.head_sha != *reviewed {
            return Ok(Delivery::HeadMoved);
        }
        self.host
            .create_review(
                &token,
                &repo,
                number,
                &submission(reviewed, &draft.findings),
            )
            .await
            .map(Delivery::Posted)
            .map_err(reason)
    }

    async fn account(&self, token: &SecretString) -> Result<Account, String> {
        match self.host.check_token(token).await.map_err(reason)? {
            TokenCheck::Accepted(account) => Ok(account),
            TokenCheck::Rejected(rejection) => Err(rejection),
        }
    }

    async fn settle(
        &self,
        review_id: Uuid,
        delivery: Result<Delivery, String>,
    ) -> Result<Review, PostReviewError> {
        let mut tx = self.transactor.begin().await?;
        let mut review = self.review(&mut tx, review_id).await?;
        match delivery {
            Ok(Delivery::Posted(github_review_id)) => review.mark_posted(GithubIds {
                review_id: github_review_id,
                comment_ids: Vec::new(),
            })?,
            Ok(Delivery::HeadMoved) => review.mark_stale()?,
            Err(reason) => review.return_to_draft(Some(reason))?,
        }
        self.store.update_review(&mut *tx, &review).await?;
        tx.commit().await?;
        Ok(review)
    }

    async fn review(&self, tx: &mut Box<Tx>, id: Uuid) -> Result<Review, PostReviewError> {
        self.store
            .review(&mut **tx, id)
            .await?
            .ok_or(PostReviewError::UnknownReview)
    }
}

fn reason(error: CodeHostError) -> String {
    error.to_string()
}

fn is_own_post(review: &PullReview, account: &Account, head: &str) -> bool {
    review.marked_head.as_deref() == Some(head)
        && review
            .author
            .as_ref()
            .is_some_and(|author| author.id == account.id)
}

fn submission(head: &str, findings: &[Finding]) -> NewReview {
    let comments = findings
        .iter()
        .filter(|finding| {
            finding.verdict == Verdict::Confirmed && finding.placement == Placement::Line
        })
        .filter_map(|finding| {
            let location = finding.location.as_ref()?;
            Some(NewComment {
                path: location.path.clone(),
                side: match location.side {
                    DiffSide::Left => CommentSide::Old,
                    DiffSide::Right => CommentSide::New,
                },
                line: u64::from(location.line),
                start_line: None,
                body: clean_text(&format!(
                    "**{}**\n\n{}",
                    finding.severity.label(),
                    finding.body
                )),
            })
        })
        .collect();
    NewReview {
        commit_id: head.to_owned(),
        summary: summary_of(findings),
        comments,
    }
}
