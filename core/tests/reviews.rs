use std::sync::Arc;

use chrono::Utc;
use pr_reviewer_core::adapter::sqlite::SqliteStore;
use pr_reviewer_core::domain::finding::{
    DiffSide, Finding, Location, Placement, Severity, Verdict,
};
use pr_reviewer_core::domain::pagination::PageRequest;
use pr_reviewer_core::domain::repository::Repository;
use pr_reviewer_core::domain::review::{
    Coverage, DraftContent, NewReview, NotADraft, Review, ReviewStatus, TokenUsage,
};
use pr_reviewer_core::platform::port::store::{Store, Transactor};
use pr_reviewer_core::usecase::reviews::{
    EditComment, ListFindings, ListReviews, RemoveComment, ReviewsError,
};
use pr_reviewer_core::usecase::run_review::summary_of;
use tempfile::TempDir;
use uuid::Uuid;

struct Drafted {
    store: Arc<SqliteStore>,
    review: Uuid,
    line: Uuid,
    summary: Uuid,
    rejected: Uuid,
    _data: TempDir,
}

impl Drafted {
    async fn start() -> Self {
        let data = TempDir::new().unwrap();
        let store = Arc::new(
            SqliteStore::open(&data.path().join("app.sqlite"))
                .await
                .unwrap(),
        );
        let repository = Repository::watch(Uuid::new_v4(), "acme".to_owned(), "widgets".to_owned());
        let new = NewReview {
            id: Uuid::new_v4(),
            repository_id: repository.id,
            number: 7,
            title: "Add widgets".to_owned(),
            head_sha: "0123456789abcdef0123456789abcdef01234567".to_owned(),
            created_at: Utc::now(),
        };
        let finding = |placement, verdict, body: &str| Finding {
            id: Uuid::new_v4(),
            review_id: new.id,
            severity: Severity::Nit,
            verdict,
            location: Some(Location {
                path: "src/a.rs".to_owned(),
                line: 3,
                side: DiffSide::Right,
            }),
            placement,
            scenario: None,
            body: body.to_owned(),
        };
        let findings = [
            finding(Placement::Line, Verdict::Confirmed, "On the line."),
            finding(Placement::Summary, Verdict::Confirmed, "In the summary."),
            finding(
                Placement::Summary,
                Verdict::Rejected {
                    reason: "no scenario".to_owned(),
                },
                "Dropped.",
            ),
        ];
        let mut review = Review::queued(new.clone());
        review.start().unwrap();
        review
            .complete(DraftContent {
                summary: summary_of(&findings),
                coverage: Coverage::default(),
                usage: TokenUsage::default(),
                served_models: Vec::new(),
            })
            .unwrap();

        let mut tx = store.begin().await.unwrap();
        store
            .insert_repository(&mut *tx, &repository)
            .await
            .unwrap();
        store.insert_review(&mut *tx, &new).await.unwrap();
        store.update_review(&mut *tx, &review).await.unwrap();
        store.insert_findings(&mut *tx, &findings).await.unwrap();
        tx.commit().await.unwrap();

        Self {
            store,
            review: new.id,
            line: findings[0].id,
            summary: findings[1].id,
            rejected: findings[2].id,
            _data: data,
        }
    }

    async fn edit(&self, finding: Uuid, body: &str) -> Result<Finding, ReviewsError> {
        let flow = EditComment {
            transactor: self.store.clone(),
            store: self.store.clone(),
        };
        flow.run(finding, body).await
    }

    async fn remove(&self, finding: Uuid) -> Result<(), ReviewsError> {
        let flow = RemoveComment {
            transactor: self.store.clone(),
            store: self.store.clone(),
        };
        flow.run(finding).await
    }

    async fn review(&self) -> Review {
        let flow = ListReviews {
            transactor: self.store.clone(),
            store: self.store.clone(),
        };
        flow.run(PageRequest::new(1, 10))
            .await
            .unwrap()
            .items
            .remove(0)
    }

    async fn bodies(&self) -> Vec<String> {
        let flow = ListFindings {
            transactor: self.store.clone(),
            store: self.store.clone(),
        };
        let page = flow.run(self.review, PageRequest::new(1, 10)).await;
        page.unwrap()
            .items
            .into_iter()
            .map(|finding| finding.body)
            .collect()
    }

    async fn start_posting(&self) {
        let mut review = self.review().await;
        review.start_posting().unwrap();
        let mut tx = self.store.begin().await.unwrap();
        self.store.update_review(&mut *tx, &review).await.unwrap();
        tx.commit().await.unwrap();
    }
}

#[tokio::test]
async fn an_edited_comment_is_cleaned_before_it_is_kept() {
    let drafted = Drafted::start().await;

    let edited = drafted
        .edit(drafted.line, "ping @octocat <img src=x> ![p](http://x)")
        .await
        .unwrap();

    assert_eq!(edited.body, "ping octocat &lt;img src=x> [p](http://x)");
    assert_eq!(drafted.bodies().await[0], edited.body);
}

#[tokio::test]
async fn editing_or_removing_a_summary_comment_rewrites_the_summary() {
    let drafted = Drafted::start().await;

    drafted.edit(drafted.summary, "Reworded.").await.unwrap();
    let edited = drafted.review().await.state().summary.clone();
    drafted.remove(drafted.summary).await.unwrap();
    let removed = drafted.review().await.state().summary.clone();

    assert!(edited.contains("Reworded."), "{edited}");
    assert!(!edited.contains("In the summary."), "{edited}");
    assert_eq!(removed, "");
    assert_eq!(drafted.bodies().await, ["On the line.", "Dropped."]);
}

#[tokio::test]
async fn a_review_that_is_no_longer_a_draft_refuses_changes_and_keeps_its_comments() {
    let drafted = Drafted::start().await;
    drafted.start_posting().await;
    let before = drafted.review().await;

    let edit = drafted.edit(drafted.line, "Too late.").await;
    let removal = drafted.remove(drafted.summary).await;

    assert_eq!(edit, Err(ReviewsError::NotADraft(NotADraft)));
    assert_eq!(removal, Err(ReviewsError::NotADraft(NotADraft)));
    assert_eq!(drafted.review().await, before);
    assert_eq!(before.state().status, ReviewStatus::Posting);
    assert_eq!(
        drafted.bodies().await,
        ["On the line.", "In the summary.", "Dropped."]
    );
}

#[tokio::test]
async fn a_rejected_candidate_stays_on_the_record() {
    let drafted = Drafted::start().await;

    let edit = drafted.edit(drafted.rejected, "Revived.").await;
    let removal = drafted.remove(drafted.rejected).await;

    assert_eq!(edit, Err(ReviewsError::UnknownComment));
    assert_eq!(removal, Err(ReviewsError::UnknownComment));
    assert_eq!(drafted.bodies().await.len(), 3);
}

#[tokio::test]
async fn a_comment_removed_twice_is_reported_gone() {
    let drafted = Drafted::start().await;
    drafted.remove(drafted.line).await.unwrap();

    let again = drafted.remove(drafted.line).await;
    let edit = drafted.edit(drafted.line, "Back.").await;

    assert_eq!(again, Err(ReviewsError::UnknownComment));
    assert_eq!(edit, Err(ReviewsError::UnknownComment));
}

#[tokio::test]
async fn a_comment_cannot_be_edited_to_nothing() {
    let drafted = Drafted::start().await;

    let edit = drafted.edit(drafted.line, " \n\t ").await;

    assert_eq!(edit, Err(ReviewsError::EmptyComment));
    assert_eq!(drafted.bodies().await[0], "On the line.");
}

#[tokio::test]
async fn the_findings_of_an_unknown_review_are_refused() {
    let drafted = Drafted::start().await;
    let flow = ListFindings {
        transactor: drafted.store.clone(),
        store: drafted.store.clone(),
    };

    let page = flow.run(Uuid::new_v4(), PageRequest::new(1, 10)).await;

    assert_eq!(page, Err(ReviewsError::UnknownReview));
}
