mod findings;
pub mod lessons;
mod repositories;
mod reviews;
mod settings;
mod steps;

use std::any::Any;
use std::path::Path;

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use sqlx::migrate::Migrator;
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions};
use sqlx::{Sqlite, SqliteConnection, SqlitePool};
use uuid::Uuid;

use crate::domain::finding::Finding;
use crate::domain::pagination::{Page, PageRequest};
use crate::domain::repository::{Repository, Settings};
use crate::domain::review::{NewReview, Review, ReviewStatus};
use crate::platform::port::store::{
    CommentOutcome, Store, StoreError, Transaction, Transactor, Tx,
};

#[derive(Debug, Clone)]
pub struct SqliteStore {
    pool: SqlitePool,
}

impl SqliteStore {
    pub async fn open(path: &Path) -> Result<Self, StoreError> {
        let options = SqliteConnectOptions::new()
            .filename(path)
            .create_if_missing(true)
            .foreign_keys(true)
            .journal_mode(SqliteJournalMode::Wal);
        let pool = SqlitePoolOptions::new().connect_with(options).await?;
        migrator().run(&pool).await?;
        Ok(Self { pool })
    }
}

fn migrator() -> Migrator {
    let mut migrator = sqlx::migrate!("./migrations");
    migrator.set_ignore_missing(true);
    migrator
}

struct SqliteTransaction(sqlx::Transaction<'static, Sqlite>);

#[async_trait]
impl Transaction for SqliteTransaction {
    async fn commit(self: Box<Self>) -> Result<(), StoreError> {
        Ok(self.0.commit().await?)
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

fn connection(tx: &mut Tx) -> Result<&mut SqliteConnection, StoreError> {
    tx.as_any_mut()
        .downcast_mut::<SqliteTransaction>()
        .map(|transaction| &mut *transaction.0)
        .ok_or_else(|| StoreError::Failed("the transaction is not a SQLite one".to_owned()))
}

#[async_trait]
impl Transactor for SqliteStore {
    async fn begin(&self) -> Result<Box<Tx>, StoreError> {
        let transaction = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        Ok(Box::new(SqliteTransaction(transaction)))
    }
}

#[async_trait]
impl Store for SqliteStore {
    async fn settings(&self, tx: &mut Tx) -> Result<Settings, StoreError> {
        settings::load(connection(tx)?).await
    }

    async fn save_settings(&self, tx: &mut Tx, settings: &Settings) -> Result<(), StoreError> {
        settings::save(connection(tx)?, settings).await
    }

    async fn insert_repository(
        &self,
        tx: &mut Tx,
        repository: &Repository,
    ) -> Result<(), StoreError> {
        repositories::insert(connection(tx)?, repository).await
    }

    async fn update_repository(
        &self,
        tx: &mut Tx,
        repository: &Repository,
    ) -> Result<(), StoreError> {
        repositories::update(connection(tx)?, repository).await
    }

    async fn repository(&self, tx: &mut Tx, id: Uuid) -> Result<Option<Repository>, StoreError> {
        repositories::find(connection(tx)?, id).await
    }

    async fn repositories(
        &self,
        tx: &mut Tx,
        page: PageRequest,
    ) -> Result<Page<Repository>, StoreError> {
        repositories::list(connection(tx)?, page).await
    }

    async fn insert_review(&self, tx: &mut Tx, review: &NewReview) -> Result<bool, StoreError> {
        reviews::insert(connection(tx)?, review).await
    }

    async fn update_review(&self, tx: &mut Tx, review: &Review) -> Result<(), StoreError> {
        reviews::update(connection(tx)?, review).await
    }

    async fn claim_queued_review(
        &self,
        tx: &mut Tx,
        skipping: &[Uuid],
    ) -> Result<Option<Review>, StoreError> {
        reviews::claim_queued(connection(tx)?, skipping).await
    }

    async fn reviews_with_status(
        &self,
        tx: &mut Tx,
        status: ReviewStatus,
        page: PageRequest,
    ) -> Result<Page<Review>, StoreError> {
        reviews::list_with_status(connection(tx)?, status, page).await
    }

    async fn review(&self, tx: &mut Tx, id: Uuid) -> Result<Option<Review>, StoreError> {
        reviews::find(connection(tx)?, id).await
    }

    async fn reviews_created_since(
        &self,
        tx: &mut Tx,
        repository_id: Uuid,
        since: DateTime<Utc>,
    ) -> Result<u64, StoreError> {
        reviews::created_since(connection(tx)?, repository_id, since).await
    }

    async fn reviews(&self, tx: &mut Tx, page: PageRequest) -> Result<Page<Review>, StoreError> {
        reviews::list(connection(tx)?, page).await
    }

    async fn insert_findings(&self, tx: &mut Tx, findings: &[Finding]) -> Result<(), StoreError> {
        findings::insert(connection(tx)?, findings).await
    }

    async fn findings(
        &self,
        tx: &mut Tx,
        review_id: Uuid,
        page: PageRequest,
    ) -> Result<Page<Finding>, StoreError> {
        findings::list(connection(tx)?, review_id, page).await
    }

    async fn finding(&self, tx: &mut Tx, id: Uuid) -> Result<Option<Finding>, StoreError> {
        findings::find(connection(tx)?, id).await
    }

    async fn update_finding_body(
        &self,
        tx: &mut Tx,
        id: Uuid,
        body: &str,
    ) -> Result<(), StoreError> {
        findings::update_body(connection(tx)?, id, body).await
    }

    async fn dismiss_finding(
        &self,
        tx: &mut Tx,
        id: Uuid,
        at: DateTime<Utc>,
    ) -> Result<(), StoreError> {
        findings::dismiss(connection(tx)?, id, at).await
    }

    async fn unsettled_posted_reviews(
        &self,
        tx: &mut Tx,
        repository_id: Uuid,
        limit: u32,
    ) -> Result<Vec<Review>, StoreError> {
        reviews::unsettled_posted(connection(tx)?, repository_id, limit).await
    }

    async fn mark_outcome_checked(
        &self,
        tx: &mut Tx,
        review_id: Uuid,
        at: DateTime<Utc>,
    ) -> Result<(), StoreError> {
        reviews::mark_outcome_checked(connection(tx)?, review_id, at).await
    }

    async fn record_outcome(
        &self,
        tx: &mut Tx,
        finding_id: Uuid,
        outcome: CommentOutcome,
        at: DateTime<Utc>,
    ) -> Result<(), StoreError> {
        findings::record_outcome(connection(tx)?, finding_id, outcome, at).await
    }

    async fn settle_outcomes(
        &self,
        tx: &mut Tx,
        review_id: Uuid,
        at: DateTime<Utc>,
    ) -> Result<(), StoreError> {
        reviews::settle_outcomes(connection(tx)?, review_id, at).await
    }
}

fn integer<T, U>(value: T) -> Result<U, StoreError>
where
    U: TryFrom<T>,
{
    U::try_from(value).map_err(|_| StoreError::Failed("a number is out of range".to_owned()))
}

impl From<sqlx::Error> for StoreError {
    fn from(error: sqlx::Error) -> Self {
        match &error {
            sqlx::Error::Database(database) if database.is_unique_violation() => Self::Conflict,
            _ => Self::Failed(error.to_string()),
        }
    }
}

impl From<sqlx::migrate::MigrateError> for StoreError {
    fn from(error: sqlx::migrate::MigrateError) -> Self {
        Self::Failed(error.to_string())
    }
}
