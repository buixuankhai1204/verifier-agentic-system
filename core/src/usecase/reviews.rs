use std::collections::HashMap;
use std::sync::Arc;

use chrono::Utc;
use uuid::Uuid;

use crate::domain::anchoring::clean_text;
use crate::domain::finding::{Finding, Verdict};
use crate::domain::pagination::{MAX_PER_PAGE, Page, PageRequest};
use crate::domain::review::{NotADraft, Review, ReviewStatus};
use crate::domain::review_step::StepPage;
use crate::platform::port::lesson_store::LessonStore;
use crate::platform::port::step_log::StepLog;
use crate::platform::port::store::{Store, StoreError, Transactor, Tx};
use crate::usecase::run_review::summary_of;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ReviewsError {
    #[error("there is no such review")]
    UnknownReview,
    #[error("there is no such comment")]
    UnknownComment,
    #[error("a comment cannot be empty, remove it instead")]
    EmptyComment,
    #[error(transparent)]
    NotADraft(#[from] NotADraft),
    #[error(transparent)]
    Store(#[from] StoreError),
}

pub(crate) async fn all_findings(
    store: &dyn Store,
    tx: &mut Tx,
    review_id: Uuid,
) -> Result<Vec<Finding>, StoreError> {
    let mut findings = Vec::new();
    for page in 1.. {
        let found = store
            .findings(tx, review_id, PageRequest::new(page, MAX_PER_PAGE))
            .await?;
        let last = found.items.len() < MAX_PER_PAGE as usize;
        findings.extend(found.items);
        if last {
            break;
        }
    }
    Ok(findings)
}

pub struct ListReviews {
    pub transactor: Arc<dyn Transactor>,
    pub store: Arc<dyn Store>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListedReview {
    pub review: Review,
    pub repository: String,
}

impl ListReviews {
    pub async fn run(
        &self,
        status: Option<ReviewStatus>,
        page: PageRequest,
    ) -> Result<Page<ListedReview>, ReviewsError> {
        let mut tx = self.transactor.begin().await?;
        let found = match status {
            Some(status) => {
                self.store
                    .reviews_with_status(&mut *tx, status, page)
                    .await?
            }
            None => self.store.reviews(&mut *tx, page).await?,
        };
        let mut items = Vec::with_capacity(found.items.len());
        for review in found.items {
            let repository = self
                .store
                .repository(&mut *tx, review.state().repository_id)
                .await?
                .map_or_else(
                    || "unknown repository".to_owned(),
                    |repository| format!("{}/{}", repository.owner, repository.name),
                );
            items.push(ListedReview { review, repository });
        }
        Ok(Page {
            items,
            total: found.total,
            request: found.request,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListedFinding {
    pub finding: Finding,
    pub lesson: Option<String>,
}

async fn with_lessons(
    lessons: &dyn LessonStore,
    tx: &mut Tx,
    findings: Vec<Finding>,
) -> Result<Vec<ListedFinding>, StoreError> {
    let mut texts: HashMap<Uuid, Option<String>> = HashMap::new();
    let mut listed = Vec::with_capacity(findings.len());
    for finding in findings {
        let lesson = match finding.lesson_id {
            Some(id) => match texts.get(&id) {
                Some(text) => text.clone(),
                None => {
                    let text = lessons.lesson(tx, id).await?.map(|lesson| lesson.text);
                    texts.insert(id, text.clone());
                    text
                }
            },
            None => None,
        };
        listed.push(ListedFinding { finding, lesson });
    }
    Ok(listed)
}

pub struct ListFindings {
    pub transactor: Arc<dyn Transactor>,
    pub store: Arc<dyn Store>,
    pub lessons: Arc<dyn LessonStore>,
}

impl ListFindings {
    pub async fn run(
        &self,
        review_id: Uuid,
        page: PageRequest,
    ) -> Result<Page<ListedFinding>, ReviewsError> {
        let mut tx = self.transactor.begin().await?;
        self.store
            .review(&mut *tx, review_id)
            .await?
            .ok_or(ReviewsError::UnknownReview)?;
        let found = self.store.findings(&mut *tx, review_id, page).await?;
        Ok(Page {
            items: with_lessons(self.lessons.as_ref(), &mut *tx, found.items).await?,
            total: found.total,
            request: found.request,
        })
    }
}

pub struct ListReviewSteps {
    pub transactor: Arc<dyn Transactor>,
    pub store: Arc<dyn Store>,
    pub steps: Arc<dyn StepLog>,
}

impl ListReviewSteps {
    pub async fn run(&self, review_id: Uuid, page: PageRequest) -> Result<StepPage, ReviewsError> {
        let mut tx = self.transactor.begin().await?;
        self.store
            .review(&mut *tx, review_id)
            .await?
            .ok_or(ReviewsError::UnknownReview)?;
        Ok(self.steps.steps(&mut *tx, review_id, page).await?)
    }
}

pub struct EditComment {
    pub transactor: Arc<dyn Transactor>,
    pub store: Arc<dyn Store>,
    pub lessons: Arc<dyn LessonStore>,
}

impl EditComment {
    pub async fn run(&self, finding_id: Uuid, body: &str) -> Result<ListedFinding, ReviewsError> {
        let body = clean_text(body);
        if body.trim().is_empty() {
            return Err(ReviewsError::EmptyComment);
        }
        let mut tx = self.transactor.begin().await?;
        let (mut review, mut findings, at) =
            comment(self.store.as_ref(), &mut *tx, finding_id).await?;
        findings[at].body = body;
        review.revise(summary_of(&findings))?;
        self.store
            .update_finding_body(&mut *tx, finding_id, &findings[at].body)
            .await?;
        self.store.update_review(&mut *tx, &review).await?;
        let edited = vec![findings.swap_remove(at)];
        let mut listed = with_lessons(self.lessons.as_ref(), &mut *tx, edited).await?;
        tx.commit().await?;
        Ok(listed.remove(0))
    }
}

pub struct RemoveComment {
    pub transactor: Arc<dyn Transactor>,
    pub store: Arc<dyn Store>,
}

impl RemoveComment {
    pub async fn run(&self, finding_id: Uuid) -> Result<(), ReviewsError> {
        let mut tx = self.transactor.begin().await?;
        let (mut review, mut findings, at) =
            comment(self.store.as_ref(), &mut *tx, finding_id).await?;
        findings.remove(at);
        review.revise(summary_of(&findings))?;
        self.store
            .dismiss_finding(&mut *tx, finding_id, Utc::now())
            .await?;
        self.store.update_review(&mut *tx, &review).await?;
        tx.commit().await?;
        Ok(())
    }
}

async fn comment(
    store: &dyn Store,
    tx: &mut Tx,
    finding_id: Uuid,
) -> Result<(Review, Vec<Finding>, usize), ReviewsError> {
    let finding = store
        .finding(tx, finding_id)
        .await?
        .filter(|finding| finding.verdict == Verdict::Confirmed)
        .ok_or(ReviewsError::UnknownComment)?;
    let review = store
        .review(tx, finding.review_id)
        .await?
        .ok_or(ReviewsError::UnknownReview)?;
    let findings = all_findings(store, tx, finding.review_id).await?;
    let at = findings
        .iter()
        .position(|found| found.id == finding_id)
        .ok_or(ReviewsError::UnknownComment)?;
    Ok((review, findings, at))
}
