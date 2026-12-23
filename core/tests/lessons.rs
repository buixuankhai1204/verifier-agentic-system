use std::sync::Arc;

use chrono::{DateTime, TimeZone, Utc};
use pr_reviewer_core::adapter::sqlite::SqliteStore;
use pr_reviewer_core::domain::bug_fix::FixAttempt;
use pr_reviewer_core::domain::finding::{Finding, Placement, Severity, Verdict};
use pr_reviewer_core::domain::lesson::{
    CommentResults, Evidence, EvidenceSource, InvalidLesson, Lesson, LessonOrigin, LessonRecord,
    LessonStatus,
};
use pr_reviewer_core::domain::pagination::PageRequest;
use pr_reviewer_core::domain::repository::Repository;
use pr_reviewer_core::domain::review::{
    Coverage, DraftContent, GithubIds, NewReview, Review, TokenUsage,
};
use pr_reviewer_core::platform::port::lesson_store::{Correction, CorrectionKind, LessonStore};
use pr_reviewer_core::platform::port::store::{CommentOutcome, Store, Transactor};
use pr_reviewer_core::usecase::lessons::{LessonError, ListedLesson, ManageLessons};
use pr_reviewer_core::usecase::reviews::{EditComment, ListFindings, RemoveComment};
use sqlx::sqlite::{SqliteConnectOptions, SqliteConnection};
use sqlx::{ConnectOptions, Executor};
use tempfile::TempDir;
use uuid::Uuid;

fn day(day: u32) -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, day, 12, 0, 0).unwrap()
}

async fn watching() -> (TempDir, Arc<SqliteStore>, Uuid) {
    let directory = tempfile::tempdir().unwrap();
    let store = SqliteStore::open(&directory.path().join("reviewer.db"))
        .await
        .unwrap();
    let repository = Repository::watch(Uuid::new_v4(), "octo".to_owned(), "app".to_owned());
    let mut tx = store.begin().await.unwrap();
    store
        .insert_repository(tx.as_mut(), &repository)
        .await
        .unwrap();
    tx.commit().await.unwrap();
    (directory, Arc::new(store), repository.id)
}

fn lesson(repository_id: Uuid, status: LessonStatus, created_at: DateTime<Utc>) -> Lesson {
    let sources = [
        EvidenceSource::File,
        EvidenceSource::ReviewComment,
        EvidenceSource::IssueComment,
        EvidenceSource::Review,
        EvidenceSource::Reaction,
        EvidenceSource::Commit,
    ];
    Lesson {
        id: Uuid::now_v7(),
        repository_id,
        status,
        text: "Money is in cents".to_owned(),
        path: Some("core/**".to_owned()),
        evidence: sources
            .map(|source| Evidence {
                source,
                reference: "pull/7#discussion_r1".to_owned(),
                author: Some("owner".to_owned()),
                excerpt: "cents".to_owned(),
            })
            .to_vec(),
        origin: Some(LessonOrigin::Correction),
        created_at,
    }
}

async fn add(store: &SqliteStore, lesson: &Lesson) {
    let mut tx = store.begin().await.unwrap();
    store.insert_lesson(tx.as_mut(), lesson).await.unwrap();
    tx.commit().await.unwrap();
}

fn manage(store: &Arc<SqliteStore>) -> ManageLessons {
    ManageLessons {
        transactor: store.clone(),
        lessons: store.clone(),
    }
}

#[tokio::test]
async fn lessons_are_listed_by_status_newest_first_and_a_page_at_a_time() {
    let (_directory, store, repository) = watching().await;
    let older = lesson(repository, LessonStatus::Accepted, day(1));
    let newer = lesson(repository, LessonStatus::Accepted, day(2));
    let proposed = lesson(repository, LessonStatus::Proposed, day(3));
    for one in [&older, &newer, &proposed] {
        add(&store, one).await;
    }
    let manage = manage(&store);

    let accepted = manage
        .list(
            repository,
            Some(LessonStatus::Accepted),
            PageRequest::new(1, 1),
        )
        .await
        .unwrap();
    let all = manage
        .list(repository, None, PageRequest::default())
        .await
        .unwrap();
    let elsewhere = manage
        .list(Uuid::new_v4(), None, PageRequest::default())
        .await
        .unwrap();

    assert_eq!(accepted.total, 2);
    assert_eq!(texts(accepted.items), std::slice::from_ref(&newer));
    assert_eq!(texts(all.items), [proposed, newer, older]);
    assert_eq!(elsewhere.total, 0);
}

#[tokio::test]
async fn a_lesson_is_accepted_edited_retired_and_deleted() {
    let (_directory, store, repository) = watching().await;
    let proposed = lesson(repository, LessonStatus::Proposed, day(1));
    add(&store, &proposed).await;
    let manage = manage(&store);

    manage.accept(proposed.id).await.unwrap();
    manage.accept(proposed.id).await.unwrap();
    manage
        .edit(proposed.id, "Money is in minor units", None)
        .await
        .unwrap();
    let refused = manage.edit(proposed.id, " ", None).await;
    let retired = manage.retire(proposed.id).await.unwrap();
    let stored = manage
        .list(repository, None, PageRequest::default())
        .await
        .unwrap();
    manage.delete(proposed.id).await.unwrap();

    assert_eq!(refused, Err(LessonError::Invalid(InvalidLesson::Empty)));
    assert_eq!(retired.lesson.status, LessonStatus::Retired);
    assert_eq!(retired.lesson.text, "Money is in minor units");
    assert_eq!(retired.lesson.path, None);
    assert_eq!(stored.items, [retired]);
    assert_eq!(manage.delete(proposed.id).await, Err(LessonError::Unknown));
    assert_eq!(manage.accept(proposed.id).await, Err(LessonError::Unknown));
}

#[tokio::test]
async fn feedback_is_recorded_once_and_the_mark_only_moves_forward() {
    let (_directory, store, repository) = watching().await;
    let keys = ["commit:a".to_owned(), "commit:b".to_owned()];

    let mut tx = store.begin().await.unwrap();
    let first = store
        .record_feedback(tx.as_mut(), repository, &keys[0])
        .await
        .unwrap();
    let again = store
        .record_feedback(tx.as_mut(), repository, &keys[0])
        .await
        .unwrap();
    let seen = store
        .learned_feedback(tx.as_mut(), repository, &keys)
        .await
        .unwrap();
    for mark in [day(5), day(2)] {
        store
            .move_feedback_mark(tx.as_mut(), repository, mark)
            .await
            .unwrap();
    }
    let marked = store
        .repository(tx.as_mut(), repository)
        .await
        .unwrap()
        .unwrap();
    tx.commit().await.unwrap();

    assert!(first && !again);
    assert_eq!(seen.into_iter().collect::<Vec<_>>(), [keys[0].clone()]);
    assert_eq!(marked.feedback_mark, Some(day(5)));
}

async fn review(
    store: &SqliteStore,
    repository_id: Uuid,
    number: u64,
    head: char,
    posted: Option<bool>,
) -> Review {
    let new = NewReview {
        id: Uuid::now_v7(),
        repository_id,
        number,
        title: "Add totals".to_owned(),
        head_sha: head.to_string().repeat(40),
        created_at: day(1),
    };
    let mut tx = store.begin().await.unwrap();
    store.insert_review(tx.as_mut(), &new).await.unwrap();
    let mut review = Review::queued(new);
    if let Some(finished) = posted {
        review.start().unwrap();
        review
            .complete(DraftContent {
                summary: String::new(),
                coverage: Coverage::default(),
                usage: TokenUsage::default(),
                served_models: Vec::new(),
            })
            .unwrap();
        review.start_posting().unwrap();
        if finished {
            review
                .mark_posted(GithubIds {
                    review_id: 9,
                    comment_ids: vec![1],
                })
                .unwrap();
        }
    }
    store.update_review(tx.as_mut(), &review).await.unwrap();
    tx.commit().await.unwrap();
    review
}

#[tokio::test]
async fn posted_reviews_leave_out_a_pull_request_still_being_posted() {
    let (_directory, store, repository) = watching().await;
    let posted = review(&store, repository, 1, 'a', Some(true)).await;
    review(&store, repository, 2, 'b', Some(true)).await;
    review(&store, repository, 2, 'c', Some(false)).await;
    review(&store, repository, 3, 'd', None).await;

    let mut tx = store.begin().await.unwrap();
    let found = store
        .posted_reviews(tx.as_mut(), repository, PageRequest::default())
        .await
        .unwrap();

    assert_eq!((found.items, found.total), (vec![posted], 1));
}

async fn draft(store: &SqliteStore, repository_id: Uuid, number: u64, bodies: &[&str]) -> Review {
    let mut review = review(store, repository_id, number, 'a', None).await;
    review.start().unwrap();
    review
        .complete(DraftContent {
            summary: String::new(),
            coverage: Coverage::default(),
            usage: TokenUsage::default(),
            served_models: Vec::new(),
        })
        .unwrap();
    let findings: Vec<Finding> = bodies
        .iter()
        .map(|body| Finding {
            id: Uuid::now_v7(),
            review_id: review.state().id,
            severity: Severity::Nit,
            verdict: Verdict::Confirmed,
            location: None,
            placement: Placement::Summary,
            scenario: None,
            body: (*body).to_owned(),
            trail: Vec::new(),
            lesson_id: None,
        })
        .collect();
    let mut tx = store.begin().await.unwrap();
    store.update_review(tx.as_mut(), &review).await.unwrap();
    store.insert_findings(tx.as_mut(), &findings).await.unwrap();
    tx.commit().await.unwrap();
    review
}

async fn post(store: &SqliteStore, mut review: Review) {
    let mut tx = store.begin().await.unwrap();
    review = store
        .review(tx.as_mut(), review.state().id)
        .await
        .unwrap()
        .unwrap();
    review.start_posting().unwrap();
    review
        .mark_posted(GithubIds {
            review_id: 9,
            comment_ids: Vec::new(),
        })
        .unwrap();
    store.update_review(tx.as_mut(), &review).await.unwrap();
    tx.commit().await.unwrap();
}

async fn corrections(store: &SqliteStore, repository_id: Uuid) -> Vec<Correction> {
    let mut tx = store.begin().await.unwrap();
    let found = store
        .corrections(tx.as_mut(), repository_id, PageRequest::default())
        .await
        .unwrap();
    assert_eq!(found.total, found.items.len() as u64);
    found.items
}

#[tokio::test]
async fn removals_are_corrections_at_once_and_edits_only_after_their_review_is_posted() {
    let (_directory, store, repository) = watching().await;
    let review = draft(&store, repository, 4, &["drop me", "reword me", "keep me"]).await;
    let mut tx = store.begin().await.unwrap();
    let findings = store
        .findings(tx.as_mut(), review.state().id, PageRequest::default())
        .await
        .unwrap()
        .items;
    tx.commit().await.unwrap();
    let edit = EditComment {
        transactor: store.clone(),
        store: store.clone(),
        lessons: store.clone(),
    };
    let remove = RemoveComment {
        transactor: store.clone(),
        store: store.clone(),
    };
    remove.run(findings[0].id).await.unwrap();
    edit.run(findings[1].id, "reworded").await.unwrap();
    edit.run(findings[2].id, "changed").await.unwrap();
    edit.run(findings[2].id, "keep me").await.unwrap();

    let removed = Correction {
        finding_id: findings[0].id,
        kind: CorrectionKind::Removed,
        number: 4,
        path: None,
        body: "drop me".to_owned(),
        original_body: None,
    };
    assert_eq!(
        corrections(&store, repository).await,
        std::slice::from_ref(&removed)
    );

    post(&store, review).await;

    let found = corrections(&store, repository).await;
    assert_eq!(found.len(), 2);
    assert!(found.contains(&removed));
    assert!(found.contains(&Correction {
        finding_id: findings[1].id,
        kind: CorrectionKind::Edited,
        number: 4,
        path: None,
        body: "reworded".to_owned(),
        original_body: Some("reword me".to_owned()),
    }));
    assert!(corrections(&store, Uuid::new_v4()).await.is_empty());
}

#[tokio::test]
async fn a_lessons_origin_is_kept_and_may_be_unknown() {
    let (_directory, store, repository) = watching().await;
    let origins = [
        None,
        Some(LessonOrigin::Document),
        Some(LessonOrigin::Feedback),
        Some(LessonOrigin::Correction),
        Some(LessonOrigin::Fix),
    ];

    for origin in origins {
        let mut added = lesson(repository, LessonStatus::Proposed, day(1));
        added.origin = origin;
        add(&store, &added).await;
        let mut tx = store.begin().await.unwrap();
        let read = store.lesson(tx.as_mut(), added.id).await.unwrap();
        assert_eq!(read, Some(added));
    }
}

#[tokio::test]
async fn fix_attempts_add_up_and_keep_the_latest_time_for_each_fix() {
    let (_directory, store, repository) = watching().await;

    let mut tx = store.begin().await.unwrap();
    for (number, failures, at) in [(7, 1, 1), (7, 0, 2), (7, 1, 3), (8, 0, 4), (9, 1, 5)] {
        store
            .record_fix_attempt(tx.as_mut(), repository, number, failures, day(at))
            .await
            .unwrap();
    }
    tx.commit().await.unwrap();
    let mut tx = store.begin().await.unwrap();
    let mut found = store
        .fix_attempts(tx.as_mut(), repository, &[7, 8, 10])
        .await
        .unwrap();
    let elsewhere = store
        .fix_attempts(tx.as_mut(), Uuid::new_v4(), &[7])
        .await
        .unwrap();
    found.sort_by_key(|tried| tried.number);

    assert_eq!(
        found,
        [(7, 2, 3), (8, 0, 4)].map(|(number, attempts, at)| FixAttempt {
            number,
            attempts,
            attempted_at: day(at),
        })
    );
    assert!(elsewhere.is_empty());
}

fn texts(listed: Vec<ListedLesson>) -> Vec<Lesson> {
    listed.into_iter().map(|listed| listed.lesson).collect()
}

async fn raised(
    store: &SqliteStore,
    repository_id: Uuid,
    number: u64,
    comments: &[(Option<Uuid>, Verdict)],
) -> (Review, Vec<Uuid>) {
    let review = draft(store, repository_id, number, &[]).await;
    let findings: Vec<Finding> = comments
        .iter()
        .map(|(lesson_id, verdict)| Finding {
            id: Uuid::now_v7(),
            review_id: review.state().id,
            severity: Severity::Nit,
            verdict: verdict.clone(),
            location: None,
            placement: Placement::Summary,
            scenario: None,
            body: "A comment.".to_owned(),
            trail: Vec::new(),
            lesson_id: *lesson_id,
        })
        .collect();
    let mut tx = store.begin().await.unwrap();
    store.insert_findings(tx.as_mut(), &findings).await.unwrap();
    tx.commit().await.unwrap();
    (review, findings.iter().map(|finding| finding.id).collect())
}

async fn settle(store: &SqliteStore, finding: Uuid, outcome: CommentOutcome, at: DateTime<Utc>) {
    let mut tx = store.begin().await.unwrap();
    store
        .record_outcome(tx.as_mut(), finding, outcome, at)
        .await
        .unwrap();
    tx.commit().await.unwrap();
}

async fn dismiss(store: &SqliteStore, finding: Uuid, at: DateTime<Utc>) {
    let mut tx = store.begin().await.unwrap();
    store
        .dismiss_finding(tx.as_mut(), finding, at)
        .await
        .unwrap();
    tx.commit().await.unwrap();
}

#[tokio::test]
async fn a_lessons_record_counts_posted_and_removed_comments_and_no_others() {
    let (_directory, store, repository) = watching().await;
    let counted = lesson(repository, LessonStatus::Accepted, day(2));
    let unused = lesson(repository, LessonStatus::Accepted, day(1));
    add(&store, &counted).await;
    add(&store, &unused).await;
    let named = (Some(counted.id), Verdict::Confirmed);
    let rejected = (
        Some(counted.id),
        Verdict::Rejected {
            reason: "no scenario".to_owned(),
        },
    );
    let (posted, comments) = raised(
        &store,
        repository,
        1,
        &[
            named.clone(),
            named.clone(),
            named.clone(),
            named.clone(),
            named.clone(),
            rejected,
            (None, Verdict::Confirmed),
        ],
    )
    .await;
    dismiss(&store, comments[0], day(3)).await;
    post(&store, posted).await;
    settle(&store, comments[1], CommentOutcome::Changed, day(4)).await;
    settle(&store, comments[2], CommentOutcome::Unchanged, day(4)).await;
    settle(&store, comments[3], CommentOutcome::Unchanged, day(4)).await;
    let (_, unposted) = raised(&store, repository, 2, &[named.clone(), named]).await;
    dismiss(&store, unposted[0], day(5)).await;
    let manage = manage(&store);

    let listed = manage
        .list(repository, None, PageRequest::default())
        .await
        .unwrap()
        .items;
    let retired = manage.retire(counted.id).await.unwrap();

    let record = LessonRecord {
        raised: 6,
        changed: 1,
        unchanged: 2,
        removed: 2,
    };
    assert_eq!(
        listed.iter().map(|one| one.record).collect::<Vec<_>>(),
        [record, LessonRecord::default()]
    );
    assert_eq!(listed[0].lesson.status, LessonStatus::Accepted);
    assert!(listed[0].record.not_helping());
    assert_eq!(retired.record, record);
}

#[tokio::test]
async fn results_cover_the_last_fifty_settled_comments_of_one_repository() {
    let (_directory, store, repository) = watching().await;
    let other = Repository::watch(Uuid::new_v4(), "octo".to_owned(), "other".to_owned());
    let mut tx = store.begin().await.unwrap();
    store.insert_repository(tx.as_mut(), &other).await.unwrap();
    tx.commit().await.unwrap();
    let manage = manage(&store);
    assert_eq!(
        manage.results(repository).await.unwrap(),
        CommentResults::default()
    );
    let comment = (None, Verdict::Confirmed);
    let (posted, comments) = raised(&store, repository, 1, &vec![comment.clone(); 52]).await;
    let at = |minute| day(2) + chrono::Duration::minutes(minute);
    dismiss(&store, comments[0], at(0)).await;
    for removed in &comments[46..51] {
        dismiss(&store, *removed, at(60)).await;
    }
    post(&store, posted).await;
    for (minute, finding) in (1..).zip(&comments[1..46]) {
        let outcome = if minute <= 30 {
            CommentOutcome::Changed
        } else {
            CommentOutcome::Unchanged
        };
        settle(&store, *finding, outcome, at(minute)).await;
    }
    let (elsewhere, theirs) = raised(&store, other.id, 2, &[comment]).await;
    post(&store, elsewhere).await;
    settle(&store, theirs[0], CommentOutcome::Changed, at(90)).await;

    let results = manage.results(repository).await.unwrap();

    assert_eq!(
        results,
        CommentResults {
            changed: 30,
            unchanged: 15,
            removed: 5,
        }
    );
}

#[tokio::test]
async fn a_finding_is_served_with_its_lessons_text_until_the_lesson_is_deleted() {
    let (_directory, store, repository) = watching().await;
    let named = lesson(repository, LessonStatus::Accepted, day(1));
    add(&store, &named).await;
    let comment = (Some(named.id), Verdict::Confirmed);
    let (review, comments) = raised(
        &store,
        repository,
        1,
        &[comment.clone(), comment, (None, Verdict::Confirmed)],
    )
    .await;
    let list = ListFindings {
        transactor: store.clone(),
        store: store.clone(),
        lessons: store.clone(),
    };
    let edit = EditComment {
        transactor: store.clone(),
        store: store.clone(),
        lessons: store.clone(),
    };
    let served = async || {
        list.run(review.state().id, PageRequest::default())
            .await
            .unwrap()
            .items
            .into_iter()
            .map(|listed| listed.lesson)
            .collect::<Vec<_>>()
    };
    let text = Some(named.text.clone());

    assert_eq!(served().await, [text.clone(), text.clone(), None]);
    assert_eq!(
        edit.run(comments[0], "reworded").await.unwrap().lesson,
        text
    );

    manage(&store).delete(named.id).await.unwrap();

    assert_eq!(served().await, [None, None, None]);
}

#[tokio::test]
async fn records_that_cannot_be_read_say_why() {
    let (directory, store, repository) = watching().await;
    let mut connection: SqliteConnection = SqliteConnectOptions::new()
        .filename(directory.path().join("reviewer.db"))
        .connect()
        .await
        .unwrap();
    connection
        .execute("DROP TABLE dismissed_findings")
        .await
        .unwrap();
    let manage = manage(&store);

    let listed = manage.list(repository, None, PageRequest::default()).await;
    let results = manage.results(repository).await;

    for error in [listed.unwrap_err(), results.unwrap_err()] {
        assert!(error.to_string().starts_with("the database failed"));
    }
}
