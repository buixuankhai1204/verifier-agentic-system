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
use sqlx::sqlite::{SqliteConnectOptions, SqliteRow};
use sqlx::{ConnectOptions, Row, SqliteConnection};
use tempfile::TempDir;
use uuid::Uuid;

struct Drafted {
    store: Arc<SqliteStore>,
    review: Uuid,
    line: Uuid,
    summary: Uuid,
    rejected: Uuid,
    repository: Uuid,
    data: TempDir,
}

#[derive(Debug, PartialEq)]
struct Dismissed {
    id: Uuid,
    repository: Uuid,
    review: Uuid,
    severity: String,
    path: Option<String>,
    line: Option<u32>,
    body: String,
    original_body: Option<String>,
    lesson: Option<Uuid>,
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
            trail: Vec::new(),
            lesson_id: None,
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
            repository: repository.id,
            data,
        }
    }

    async fn edit(&self, finding: Uuid, body: &str) -> Result<Finding, ReviewsError> {
        let flow = EditComment {
            transactor: self.store.clone(),
            store: self.store.clone(),
            lessons: self.store.clone(),
        };
        flow.run(finding, body).await.map(|edited| edited.finding)
    }

    async fn remove(&self, finding: Uuid) -> Result<(), ReviewsError> {
        let flow = RemoveComment {
            transactor: self.store.clone(),
            store: self.store.clone(),
        };
        flow.run(finding).await
    }

    async fn database(&self) -> SqliteConnection {
        SqliteConnectOptions::new()
            .filename(self.data.path().join("app.sqlite"))
            .connect()
            .await
            .unwrap()
    }

    async fn dismissed(&self) -> Vec<Dismissed> {
        sqlx::query("SELECT * FROM dismissed_findings ORDER BY rowid")
            .fetch_all(&mut self.database().await)
            .await
            .unwrap()
            .iter()
            .map(|row: &SqliteRow| Dismissed {
                id: row.get("id"),
                repository: row.get("repository_id"),
                review: row.get("review_id"),
                severity: row.get("severity"),
                path: row.get("path"),
                line: row.get("line"),
                body: row.get("body"),
                original_body: row.get("original_body"),
                lesson: row.get("lesson_id"),
            })
            .collect()
    }

    async fn original_body(&self, finding: Uuid) -> Option<String> {
        sqlx::query_scalar("SELECT original_body FROM findings WHERE id = ?")
            .bind(finding)
            .fetch_one(&mut self.database().await)
            .await
            .unwrap()
    }

    async fn review(&self) -> Review {
        let flow = ListReviews {
            transactor: self.store.clone(),
            store: self.store.clone(),
        };
        flow.run(None, PageRequest::new(1, 10))
            .await
            .unwrap()
            .items
            .remove(0)
            .review
    }

    async fn bodies(&self) -> Vec<String> {
        let flow = ListFindings {
            transactor: self.store.clone(),
            store: self.store.clone(),
            lessons: self.store.clone(),
        };
        let page = flow.run(self.review, PageRequest::new(1, 10)).await;
        page.unwrap()
            .items
            .into_iter()
            .map(|listed| listed.finding.body)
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
    assert_eq!(drafted.dismissed().await, []);
    assert_eq!(drafted.original_body(drafted.line).await, None);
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
    assert_eq!(drafted.dismissed().await, []);
}

#[tokio::test]
async fn a_comment_removed_twice_is_reported_gone() {
    let drafted = Drafted::start().await;
    drafted.remove(drafted.line).await.unwrap();

    let again = drafted.remove(drafted.line).await;
    let edit = drafted.edit(drafted.line, "Back.").await;

    assert_eq!(again, Err(ReviewsError::UnknownComment));
    assert_eq!(edit, Err(ReviewsError::UnknownComment));
    assert_eq!(drafted.dismissed().await.len(), 1);
}

#[tokio::test]
async fn a_removed_comment_is_kept_apart_with_its_text_place_and_lesson() {
    let drafted = Drafted::start().await;
    let lesson = Uuid::new_v4();
    sqlx::query("UPDATE findings SET lesson_id = ? WHERE id = ?")
        .bind(lesson)
        .bind(drafted.line)
        .execute(&mut drafted.database().await)
        .await
        .unwrap();

    drafted.remove(drafted.line).await.unwrap();

    assert_eq!(drafted.bodies().await, ["In the summary.", "Dropped."]);
    assert_eq!(
        drafted.dismissed().await,
        [Dismissed {
            id: drafted.line,
            repository: drafted.repository,
            review: drafted.review,
            severity: "nit".to_owned(),
            path: Some("src/a.rs".to_owned()),
            line: Some(3),
            body: "On the line.".to_owned(),
            original_body: None,
            lesson: Some(lesson),
        }]
    );
}

#[tokio::test]
async fn a_removal_that_cannot_finish_keeps_the_comment_and_records_nothing() {
    let drafted = Drafted::start().await;
    sqlx::query(
        "CREATE TRIGGER refuse_review_update BEFORE UPDATE ON reviews \
         BEGIN SELECT RAISE(ABORT, 'refused'); END",
    )
    .execute(&mut drafted.database().await)
    .await
    .unwrap();

    let removal = drafted.remove(drafted.line).await;

    assert!(
        matches!(removal, Err(ReviewsError::Store(_))),
        "{removal:?}"
    );
    assert_eq!(drafted.dismissed().await, []);
    assert_eq!(drafted.bodies().await.len(), 3);
}

#[tokio::test]
async fn removing_one_comment_twice_at_once_keeps_one_record() {
    let drafted = Drafted::start().await;

    let (first, second) = tokio::join!(drafted.remove(drafted.line), drafted.remove(drafted.line));

    assert_ne!(first.is_ok(), second.is_ok(), "{first:?} {second:?}");
    assert_eq!(drafted.dismissed().await.len(), 1);
}

#[tokio::test]
async fn later_edits_keep_the_text_the_model_wrote() {
    let drafted = Drafted::start().await;

    drafted
        .edit(drafted.line, "First rewording.")
        .await
        .unwrap();
    drafted
        .edit(drafted.line, "Second rewording.")
        .await
        .unwrap();

    assert_eq!(
        drafted.original_body(drafted.line).await.as_deref(),
        Some("On the line.")
    );
    assert_eq!(drafted.bodies().await[0], "Second rewording.");
}

#[tokio::test]
async fn saving_unchanged_text_keeps_no_original() {
    let drafted = Drafted::start().await;

    drafted.edit(drafted.line, "On the line.").await.unwrap();

    assert_eq!(drafted.original_body(drafted.line).await, None);
}

#[tokio::test]
async fn removing_an_edited_comment_records_the_model_text_beside_the_edit() {
    let drafted = Drafted::start().await;
    drafted.edit(drafted.line, "Reworded.").await.unwrap();

    drafted.remove(drafted.line).await.unwrap();

    let dismissed = drafted.dismissed().await;
    assert_eq!(dismissed[0].body, "Reworded.");
    assert_eq!(dismissed[0].original_body.as_deref(), Some("On the line."));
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
        lessons: drafted.store.clone(),
    };

    let page = flow.run(Uuid::new_v4(), PageRequest::new(1, 10)).await;

    assert_eq!(page, Err(ReviewsError::UnknownReview));
}

async fn mixed_reviews() -> (Arc<SqliteStore>, TempDir) {
    let data = TempDir::new().unwrap();
    let store = Arc::new(
        SqliteStore::open(&data.path().join("app.sqlite"))
            .await
            .unwrap(),
    );
    let repository = Repository::watch(Uuid::new_v4(), "acme".to_owned(), "widgets".to_owned());
    let mut tx = store.begin().await.unwrap();
    store
        .insert_repository(&mut *tx, &repository)
        .await
        .unwrap();
    for number in 1..=5_u64 {
        let new = NewReview {
            id: Uuid::new_v4(),
            repository_id: repository.id,
            number,
            title: format!("Change {number}"),
            head_sha: format!("{number:040x}"),
            created_at: Utc::now() + chrono::Duration::seconds(number as i64),
        };
        store.insert_review(&mut *tx, &new).await.unwrap();
        if number % 2 == 0 {
            let mut review = Review::queued(new);
            review.start().unwrap();
            store.update_review(&mut *tx, &review).await.unwrap();
        }
    }
    tx.commit().await.unwrap();
    (store, data)
}

fn listing(store: &Arc<SqliteStore>) -> ListReviews {
    ListReviews {
        transactor: store.clone(),
        store: store.clone(),
    }
}

#[tokio::test]
async fn a_status_filter_returns_only_that_status_across_pages() {
    let (store, _data) = mixed_reviews().await;
    let flow = listing(&store);

    let first = flow
        .run(Some(ReviewStatus::Running), PageRequest::new(1, 1))
        .await
        .unwrap();
    let second = flow
        .run(Some(ReviewStatus::Running), PageRequest::new(2, 1))
        .await
        .unwrap();
    let queued = flow
        .run(Some(ReviewStatus::Queued), PageRequest::new(1, 10))
        .await
        .unwrap();

    let numbers = |page: &pr_reviewer_core::domain::pagination::Page<_>| -> Vec<u64> {
        page.items
            .iter()
            .map(
                |listed: &pr_reviewer_core::usecase::reviews::ListedReview| {
                    listed.review.state().number
                },
            )
            .collect()
    };
    assert_eq!((first.total, second.total, queued.total), (2, 2, 3));
    assert_eq!(numbers(&first), [4]);
    assert_eq!(numbers(&second), [2]);
    assert_eq!(numbers(&queued), [5, 3, 1]);
}

#[tokio::test]
async fn no_status_filter_returns_every_review_with_its_repository_name() {
    let (store, _data) = mixed_reviews().await;

    let all = listing(&store)
        .run(None, PageRequest::new(1, 10))
        .await
        .unwrap();

    assert_eq!(all.total, 5);
    assert!(
        all.items
            .iter()
            .all(|listed| listed.repository == "acme/widgets")
    );
}
