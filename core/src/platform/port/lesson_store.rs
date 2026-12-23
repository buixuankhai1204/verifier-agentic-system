use std::collections::{HashMap, HashSet};

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use uuid::Uuid;

use crate::domain::bug_fix::FixAttempt;
use crate::domain::lesson::{CommentResults, Lesson, LessonRecord, LessonStatus};
use crate::domain::pagination::{Page, PageRequest};
use crate::domain::review::Review;
use crate::platform::port::store::{StoreError, Tx};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CorrectionKind {
    Removed,
    Edited,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Correction {
    pub finding_id: Uuid,
    pub kind: CorrectionKind,
    pub number: u64,
    pub path: Option<String>,
    pub body: String,
    pub original_body: Option<String>,
}

#[cfg_attr(test, mockall::automock)]
#[async_trait]
pub trait LessonStore: Send + Sync {
    async fn insert_lesson(&self, tx: &mut Tx, lesson: &Lesson) -> Result<(), StoreError>;

    async fn update_lesson(&self, tx: &mut Tx, lesson: &Lesson) -> Result<(), StoreError>;

    async fn delete_lesson(&self, tx: &mut Tx, id: Uuid) -> Result<(), StoreError>;

    async fn lesson(&self, tx: &mut Tx, id: Uuid) -> Result<Option<Lesson>, StoreError>;

    async fn lessons(
        &self,
        tx: &mut Tx,
        repository_id: Uuid,
        status: Option<LessonStatus>,
        page: PageRequest,
    ) -> Result<Page<Lesson>, StoreError>;

    async fn lesson_records(
        &self,
        tx: &mut Tx,
        repository_id: Uuid,
    ) -> Result<HashMap<Uuid, LessonRecord>, StoreError>;

    async fn comment_results(
        &self,
        tx: &mut Tx,
        repository_id: Uuid,
    ) -> Result<CommentResults, StoreError>;

    async fn posted_reviews(
        &self,
        tx: &mut Tx,
        repository_id: Uuid,
        page: PageRequest,
    ) -> Result<Page<Review>, StoreError>;

    async fn corrections(
        &self,
        tx: &mut Tx,
        repository_id: Uuid,
        page: PageRequest,
    ) -> Result<Page<Correction>, StoreError>;

    async fn learned_feedback(
        &self,
        tx: &mut Tx,
        repository_id: Uuid,
        keys: &[String],
    ) -> Result<HashSet<String>, StoreError>;

    async fn record_feedback(
        &self,
        tx: &mut Tx,
        repository_id: Uuid,
        key: &str,
    ) -> Result<bool, StoreError>;

    async fn fix_attempts(
        &self,
        tx: &mut Tx,
        repository_id: Uuid,
        numbers: &[u64],
    ) -> Result<Vec<FixAttempt>, StoreError>;

    async fn record_fix_attempt(
        &self,
        tx: &mut Tx,
        repository_id: Uuid,
        number: u64,
        failures: u32,
        at: DateTime<Utc>,
    ) -> Result<(), StoreError>;

    async fn move_feedback_mark(
        &self,
        tx: &mut Tx,
        repository_id: Uuid,
        mark: DateTime<Utc>,
    ) -> Result<(), StoreError>;
}
