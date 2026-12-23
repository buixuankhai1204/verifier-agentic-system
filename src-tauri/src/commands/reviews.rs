use std::sync::Arc;

use pr_reviewer_core::domain::pagination::{DEFAULT_PER_PAGE, PageRequest};
use pr_reviewer_core::platform::port::code_host::CodeHost;
use pr_reviewer_core::platform::port::lesson_store::LessonStore;
use pr_reviewer_core::platform::port::secret_store::SecretStore;
use pr_reviewer_core::platform::port::step_log::StepLog;
use pr_reviewer_core::platform::port::store::{Store, Transactor};
use pr_reviewer_core::usecase::post_review::PostReview;
use pr_reviewer_core::usecase::reviews::{
    EditComment, ListFindings, ListReviewSteps, ListReviews, RemoveComment,
};
use tauri::State;
use uuid::Uuid;

use super::response::{
    FindingResponse, ListedReviewResponse, PageResponse, ReviewResponse, StatusResponse,
    StepPageResponse,
};

pub struct ReviewFlows {
    list_reviews: ListReviews,
    list_findings: ListFindings,
    list_review_steps: ListReviewSteps,
    edit_comment: EditComment,
    remove_comment: RemoveComment,
    post_review: PostReview,
}

impl ReviewFlows {
    pub fn new(
        host: Arc<dyn CodeHost>,
        secrets: Arc<dyn SecretStore>,
        transactor: Arc<dyn Transactor>,
        store: Arc<dyn Store>,
        steps: Arc<dyn StepLog>,
        lessons: Arc<dyn LessonStore>,
    ) -> Self {
        Self {
            list_reviews: ListReviews {
                transactor: transactor.clone(),
                store: store.clone(),
            },
            list_findings: ListFindings {
                transactor: transactor.clone(),
                store: store.clone(),
                lessons: lessons.clone(),
            },
            list_review_steps: ListReviewSteps {
                transactor: transactor.clone(),
                store: store.clone(),
                steps,
            },
            edit_comment: EditComment {
                transactor: transactor.clone(),
                store: store.clone(),
                lessons,
            },
            remove_comment: RemoveComment {
                transactor: transactor.clone(),
                store: store.clone(),
            },
            post_review: PostReview {
                transactor,
                store,
                secrets,
                host,
            },
        }
    }
}

type Reply<T> = Result<T, String>;

fn reason(error: impl std::error::Error) -> String {
    error.to_string()
}

fn request(page: u32, per_page: Option<u32>) -> PageRequest {
    PageRequest::new(page, per_page.unwrap_or(DEFAULT_PER_PAGE))
}

#[tauri::command]
pub async fn list_reviews(
    flows: State<'_, ReviewFlows>,
    page: u32,
    per_page: Option<u32>,
    status: Option<StatusResponse>,
) -> Reply<PageResponse<ListedReviewResponse>> {
    let reviews = flows
        .list_reviews
        .run(status.map(Into::into), request(page, per_page))
        .await
        .map_err(reason)?;
    Ok(reviews.into())
}

#[tauri::command]
pub async fn list_findings(
    flows: State<'_, ReviewFlows>,
    review_id: Uuid,
    page: u32,
    per_page: Option<u32>,
) -> Reply<PageResponse<FindingResponse>> {
    let findings = flows
        .list_findings
        .run(review_id, request(page, per_page))
        .await
        .map_err(reason)?;
    Ok(findings.into())
}

#[tauri::command]
pub async fn list_review_steps(
    flows: State<'_, ReviewFlows>,
    review_id: Uuid,
    page: u32,
    per_page: Option<u32>,
) -> Reply<StepPageResponse> {
    let steps = flows
        .list_review_steps
        .run(review_id, request(page, per_page))
        .await
        .map_err(reason)?;
    Ok(steps.into())
}

#[tauri::command]
pub async fn edit_comment(
    flows: State<'_, ReviewFlows>,
    finding_id: Uuid,
    body: String,
) -> Reply<FindingResponse> {
    let finding = flows
        .edit_comment
        .run(finding_id, &body)
        .await
        .map_err(reason)?;
    Ok(finding.into())
}

#[tauri::command]
pub async fn remove_comment(flows: State<'_, ReviewFlows>, finding_id: Uuid) -> Reply<()> {
    flows.remove_comment.run(finding_id).await.map_err(reason)
}

#[tauri::command]
pub async fn post_review(flows: State<'_, ReviewFlows>, review_id: Uuid) -> Reply<ReviewResponse> {
    let review = flows.post_review.post(review_id).await.map_err(reason)?;
    Ok(review.into())
}
