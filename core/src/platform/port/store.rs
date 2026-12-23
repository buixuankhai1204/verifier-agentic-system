use std::any::Any;

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use uuid::Uuid;

use crate::domain::finding::Finding;
use crate::domain::pagination::{Page, PageRequest};
use crate::domain::repository::{Repository, Settings};
use crate::domain::review::{NewReview, Review, ReviewStatus};

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum StoreError {
    #[error("it already exists")]
    Conflict,
    #[error("it does not exist")]
    NotFound,
    #[error("the database failed: {0}")]
    Failed(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommentOutcome {
    Changed,
    Unchanged,
}

#[async_trait]
pub trait Transaction: Send {
    async fn commit(self: Box<Self>) -> Result<(), StoreError>;

    fn as_any_mut(&mut self) -> &mut dyn Any;
}

pub type Tx = dyn Transaction;

#[cfg_attr(test, mockall::automock)]
#[async_trait]
pub trait Transactor: Send + Sync {
    async fn begin(&self) -> Result<Box<Tx>, StoreError>;
}

#[cfg_attr(test, mockall::automock)]
#[async_trait]
pub trait Store: Send + Sync {
    async fn settings(&self, tx: &mut Tx) -> Result<Settings, StoreError>;

    async fn save_settings(&self, tx: &mut Tx, settings: &Settings) -> Result<(), StoreError>;

    async fn insert_repository(
        &self,
        tx: &mut Tx,
        repository: &Repository,
    ) -> Result<(), StoreError>;

    async fn update_repository(
        &self,
        tx: &mut Tx,
        repository: &Repository,
    ) -> Result<(), StoreError>;

    async fn repository(&self, tx: &mut Tx, id: Uuid) -> Result<Option<Repository>, StoreError>;

    async fn repositories(
        &self,
        tx: &mut Tx,
        page: PageRequest,
    ) -> Result<Page<Repository>, StoreError>;

    async fn insert_review(&self, tx: &mut Tx, review: &NewReview) -> Result<bool, StoreError>;

    async fn update_review(&self, tx: &mut Tx, review: &Review) -> Result<(), StoreError>;

    async fn claim_queued_review(
        &self,
        tx: &mut Tx,
        skipping: &[Uuid],
    ) -> Result<Option<Review>, StoreError>;

    async fn reviews_with_status(
        &self,
        tx: &mut Tx,
        status: ReviewStatus,
        page: PageRequest,
    ) -> Result<Page<Review>, StoreError>;

    async fn review(&self, tx: &mut Tx, id: Uuid) -> Result<Option<Review>, StoreError>;

    async fn reviews_created_since(
        &self,
        tx: &mut Tx,
        repository_id: Uuid,
        since: DateTime<Utc>,
    ) -> Result<u64, StoreError>;

    async fn reviews(&self, tx: &mut Tx, page: PageRequest) -> Result<Page<Review>, StoreError>;

    async fn insert_findings(&self, tx: &mut Tx, findings: &[Finding]) -> Result<(), StoreError>;

    async fn findings(
        &self,
        tx: &mut Tx,
        review_id: Uuid,
        page: PageRequest,
    ) -> Result<Page<Finding>, StoreError>;

    async fn finding(&self, tx: &mut Tx, id: Uuid) -> Result<Option<Finding>, StoreError>;

    async fn update_finding_body(
        &self,
        tx: &mut Tx,
        id: Uuid,
        body: &str,
    ) -> Result<(), StoreError>;

    async fn dismiss_finding(
        &self,
        tx: &mut Tx,
        id: Uuid,
        at: DateTime<Utc>,
    ) -> Result<(), StoreError>;

    async fn unsettled_posted_reviews(
        &self,
        tx: &mut Tx,
        repository_id: Uuid,
        limit: u32,
    ) -> Result<Vec<Review>, StoreError>;

    async fn mark_outcome_checked(
        &self,
        tx: &mut Tx,
        review_id: Uuid,
        at: DateTime<Utc>,
    ) -> Result<(), StoreError>;

    async fn record_outcome(
        &self,
        tx: &mut Tx,
        finding_id: Uuid,
        outcome: CommentOutcome,
        at: DateTime<Utc>,
    ) -> Result<(), StoreError>;

    async fn settle_outcomes(
        &self,
        tx: &mut Tx,
        review_id: Uuid,
        at: DateTime<Utc>,
    ) -> Result<(), StoreError>;
}
