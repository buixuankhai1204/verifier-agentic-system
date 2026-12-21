use std::collections::HashSet;

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use uuid::Uuid;

use crate::domain::lesson::{Lesson, LessonStatus};
use crate::domain::pagination::{Page, PageRequest};
use crate::domain::review::Review;
use crate::platform::port::store::{StoreError, Tx};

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

    async fn posted_reviews(
        &self,
        tx: &mut Tx,
        repository_id: Uuid,
        page: PageRequest,
    ) -> Result<Page<Review>, StoreError>;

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

    async fn move_feedback_mark(
        &self,
        tx: &mut Tx,
        repository_id: Uuid,
        mark: DateTime<Utc>,
    ) -> Result<(), StoreError>;
}
