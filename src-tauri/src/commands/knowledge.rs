use std::sync::Arc;

use pr_reviewer_core::domain::pagination::{DEFAULT_PER_PAGE, PageRequest};
use pr_reviewer_core::platform::port::lesson_store::LessonStore;
use pr_reviewer_core::platform::port::store::Transactor;
use pr_reviewer_core::usecase::lessons::{LessonError, ManageLessons};
use tauri::State;
use uuid::Uuid;

use super::response::{CommentResultsResponse, LessonResponse, LessonStatusResponse, PageResponse};

pub struct LessonFlows {
    manage: ManageLessons,
}

impl LessonFlows {
    pub fn new(transactor: Arc<dyn Transactor>, lessons: Arc<dyn LessonStore>) -> Self {
        Self {
            manage: ManageLessons {
                transactor,
                lessons,
            },
        }
    }
}

type Reply<T> = Result<T, String>;

fn reason(error: LessonError) -> String {
    error.to_string()
}

#[tauri::command]
pub async fn list_lessons(
    flows: State<'_, LessonFlows>,
    repository_id: Uuid,
    status: LessonStatusResponse,
    page: u32,
    per_page: Option<u32>,
) -> Reply<PageResponse<LessonResponse>> {
    let request = PageRequest::new(page, per_page.unwrap_or(DEFAULT_PER_PAGE));
    let lessons = flows
        .manage
        .list(repository_id, Some(status.into()), request)
        .await
        .map_err(reason)?;
    Ok(lessons.into())
}

#[tauri::command]
pub async fn comment_results(
    flows: State<'_, LessonFlows>,
    repository_id: Uuid,
) -> Reply<CommentResultsResponse> {
    let results = flows.manage.results(repository_id).await.map_err(reason)?;
    Ok(results.into())
}

#[tauri::command]
pub async fn accept_lesson(flows: State<'_, LessonFlows>, id: Uuid) -> Reply<LessonResponse> {
    let lesson = flows.manage.accept(id).await.map_err(reason)?;
    Ok(lesson.into())
}

#[tauri::command]
pub async fn retire_lesson(flows: State<'_, LessonFlows>, id: Uuid) -> Reply<LessonResponse> {
    let lesson = flows.manage.retire(id).await.map_err(reason)?;
    Ok(lesson.into())
}

#[tauri::command]
pub async fn edit_lesson(
    flows: State<'_, LessonFlows>,
    id: Uuid,
    text: String,
    path: Option<String>,
) -> Reply<LessonResponse> {
    let lesson = flows
        .manage
        .edit(id, &text, path.as_deref())
        .await
        .map_err(reason)?;
    Ok(lesson.into())
}

#[tauri::command]
pub async fn delete_lesson(flows: State<'_, LessonFlows>, id: Uuid) -> Reply<()> {
    flows.manage.delete(id).await.map_err(reason)
}
