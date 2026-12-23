use std::collections::HashMap;
use std::sync::Arc;

use uuid::Uuid;

use crate::domain::lesson::{CommentResults, InvalidLesson, Lesson, LessonRecord, LessonStatus};
use crate::domain::pagination::{Page, PageRequest};
use crate::platform::port::lesson_store::LessonStore;
use crate::platform::port::store::{StoreError, Transactor};

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum LessonError {
    #[error("there is no such lesson")]
    Unknown,
    #[error(transparent)]
    Invalid(#[from] InvalidLesson),
    #[error(transparent)]
    Store(#[from] StoreError),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListedLesson {
    pub lesson: Lesson,
    pub record: LessonRecord,
}

impl ListedLesson {
    fn new(lesson: Lesson, records: &HashMap<Uuid, LessonRecord>) -> Self {
        let record = records.get(&lesson.id).copied().unwrap_or_default();
        Self { lesson, record }
    }
}

pub struct ManageLessons {
    pub transactor: Arc<dyn Transactor>,
    pub lessons: Arc<dyn LessonStore>,
}

impl ManageLessons {
    pub async fn list(
        &self,
        repository_id: Uuid,
        status: Option<LessonStatus>,
        page: PageRequest,
    ) -> Result<Page<ListedLesson>, LessonError> {
        let mut tx = self.transactor.begin().await?;
        let found = self
            .lessons
            .lessons(&mut *tx, repository_id, status, page)
            .await?;
        let records = self.lessons.lesson_records(&mut *tx, repository_id).await?;
        tx.commit().await?;
        Ok(Page {
            items: found
                .items
                .into_iter()
                .map(|lesson| ListedLesson::new(lesson, &records))
                .collect(),
            total: found.total,
            request: found.request,
        })
    }

    pub async fn results(&self, repository_id: Uuid) -> Result<CommentResults, LessonError> {
        let mut tx = self.transactor.begin().await?;
        let results = self
            .lessons
            .comment_results(&mut *tx, repository_id)
            .await?;
        tx.commit().await?;
        Ok(results)
    }

    pub async fn accept(&self, id: Uuid) -> Result<ListedLesson, LessonError> {
        self.change(id, |lesson| {
            lesson.accept();
            Ok(())
        })
        .await
    }

    pub async fn retire(&self, id: Uuid) -> Result<ListedLesson, LessonError> {
        self.change(id, |lesson| {
            lesson.retire();
            Ok(())
        })
        .await
    }

    pub async fn edit(
        &self,
        id: Uuid,
        text: &str,
        path: Option<&str>,
    ) -> Result<ListedLesson, LessonError> {
        self.change(id, |lesson| lesson.edit(text, path)).await
    }

    pub async fn delete(&self, id: Uuid) -> Result<(), LessonError> {
        let mut tx = self.transactor.begin().await?;
        self.lessons
            .delete_lesson(&mut *tx, id)
            .await
            .map_err(|error| match error {
                StoreError::NotFound => LessonError::Unknown,
                other => other.into(),
            })?;
        tx.commit().await?;
        Ok(())
    }

    async fn change(
        &self,
        id: Uuid,
        apply: impl FnOnce(&mut Lesson) -> Result<(), InvalidLesson> + Send,
    ) -> Result<ListedLesson, LessonError> {
        let mut tx = self.transactor.begin().await?;
        let mut lesson = self
            .lessons
            .lesson(&mut *tx, id)
            .await?
            .ok_or(LessonError::Unknown)?;
        apply(&mut lesson)?;
        self.lessons.update_lesson(&mut *tx, &lesson).await?;
        let records = self
            .lessons
            .lesson_records(&mut *tx, lesson.repository_id)
            .await?;
        tx.commit().await?;
        Ok(ListedLesson::new(lesson, &records))
    }
}
