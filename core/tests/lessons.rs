use std::sync::Arc;

use chrono::{DateTime, TimeZone, Utc};
use pr_reviewer_core::adapter::sqlite::SqliteStore;
use pr_reviewer_core::domain::lesson::{
    Evidence, EvidenceSource, InvalidLesson, Lesson, LessonStatus,
};
use pr_reviewer_core::domain::pagination::PageRequest;
use pr_reviewer_core::domain::repository::Repository;
use pr_reviewer_core::domain::review::{
    Coverage, DraftContent, GithubIds, NewReview, Review, TokenUsage,
};
use pr_reviewer_core::platform::port::lesson_store::LessonStore;
use pr_reviewer_core::platform::port::store::{Store, Transactor};
use pr_reviewer_core::usecase::lessons::{LessonError, ManageLessons};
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

    assert_eq!((accepted.items, accepted.total), (vec![newer.clone()], 2));
    assert_eq!(all.items, [proposed, newer, older]);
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
    assert_eq!(retired.status, LessonStatus::Retired);
    assert_eq!(retired.text, "Money is in minor units");
    assert_eq!(retired.path, None);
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
