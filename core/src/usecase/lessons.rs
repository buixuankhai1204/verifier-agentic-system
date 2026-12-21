use std::sync::Arc;

use uuid::Uuid;

use crate::domain::lesson::{InvalidLesson, Lesson, LessonStatus};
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
    ) -> Result<Page<Lesson>, LessonError> {
        let mut tx = self.transactor.begin().await?;
        let found = self
            .lessons
            .lessons(&mut *tx, repository_id, status, page)
            .await?;
        tx.commit().await?;
        Ok(found)
    }

    pub async fn accept(&self, id: Uuid) -> Result<Lesson, LessonError> {
        self.change(id, |lesson| {
            lesson.accept();
            Ok(())
        })
        .await
    }

    pub async fn retire(&self, id: Uuid) -> Result<Lesson, LessonError> {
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
    ) -> Result<Lesson, LessonError> {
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
    ) -> Result<Lesson, LessonError> {
        let mut tx = self.transactor.begin().await?;
        let mut lesson = self
            .lessons
            .lesson(&mut *tx, id)
            .await?
            .ok_or(LessonError::Unknown)?;
        apply(&mut lesson)?;
        self.lessons.update_lesson(&mut *tx, &lesson).await?;
        tx.commit().await?;
        Ok(lesson)
    }
}
