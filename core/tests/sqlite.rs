use std::path::{Path, PathBuf};
use std::time::Duration;

use chrono::{TimeZone, Utc};
use pr_reviewer_core::adapter::sqlite::SqliteStore;
use pr_reviewer_core::domain::pagination::PageRequest;
use pr_reviewer_core::domain::repository::{Repository, Settings};
use pr_reviewer_core::platform::port::store::{Store, StoreError, Transactor};
use sqlx::sqlite::SqliteConnectOptions;
use sqlx::{Connection, SqliteConnection};
use tempfile::TempDir;
use uuid::Uuid;

struct Database {
    directory: TempDir,
}

impl Database {
    fn new() -> Self {
        Self {
            directory: tempfile::tempdir().unwrap(),
        }
    }

    fn path(&self) -> PathBuf {
        self.directory.path().join("reviewer.db")
    }

    async fn open(&self) -> SqliteStore {
        SqliteStore::open(&self.path()).await.unwrap()
    }
}

async fn raw(path: &Path) -> SqliteConnection {
    SqliteConnection::connect_with(&SqliteConnectOptions::new().filename(path))
        .await
        .unwrap()
}

fn repository(owner: &str, name: &str) -> Repository {
    Repository::watch(Uuid::new_v4(), owner.to_owned(), name.to_owned())
}

async fn insert(store: &SqliteStore, repository: &Repository) -> Result<(), StoreError> {
    let mut tx = store.begin().await?;
    store.insert_repository(tx.as_mut(), repository).await?;
    tx.commit().await
}

async fn find(store: &SqliteStore, id: Uuid) -> Option<Repository> {
    let mut tx = store.begin().await.unwrap();
    store.repository(tx.as_mut(), id).await.unwrap()
}

#[tokio::test]
async fn a_database_with_an_unknown_newer_migration_still_opens_with_its_data() {
    let database = Database::new();
    let watched = repository("octo", "app");
    insert(&database.open().await, &watched).await.unwrap();
    let mut newer = raw(&database.path()).await;
    sqlx::query(
        "INSERT INTO _sqlx_migrations \
         (version, description, success, checksum, execution_time) \
         VALUES (99990101000000, 'from a newer app', TRUE, x'00', 0)",
    )
    .execute(&mut newer)
    .await
    .unwrap();
    newer.close().await.unwrap();

    let store = database.open().await;

    assert_eq!(find(&store, watched.id).await, Some(watched));
}

#[tokio::test]
async fn settings_are_the_defaults_until_saved_and_then_survive_a_reopen() {
    let database = Database::new();
    let store = database.open().await;
    let mut tx = store.begin().await.unwrap();
    assert_eq!(
        store.settings(tx.as_mut()).await.unwrap(),
        Settings::default()
    );
    for model in ["first", "second"] {
        let settings = Settings {
            model: model.to_owned(),
            token_budget: 7,
            daily_review_limit: 3,
        };
        store.save_settings(tx.as_mut(), &settings).await.unwrap();
    }
    tx.commit().await.unwrap();

    let reopened = database.open().await;
    let mut tx = reopened.begin().await.unwrap();

    assert_eq!(
        reopened.settings(tx.as_mut()).await.unwrap(),
        Settings {
            model: "second".to_owned(),
            token_budget: 7,
            daily_review_limit: 3,
        }
    );
}

#[tokio::test]
async fn a_token_budget_too_large_to_store_is_refused() {
    let database = Database::new();
    let store = database.open().await;
    let mut tx = store.begin().await.unwrap();
    let settings = Settings {
        token_budget: u64::MAX,
        ..Settings::default()
    };

    let saved = store.save_settings(tx.as_mut(), &settings).await;

    assert!(matches!(saved, Err(StoreError::Failed(_))));
}

#[tokio::test]
async fn a_repository_keeps_its_pattern_auto_post_and_feedback_mark() {
    let database = Database::new();
    let store = database.open().await;
    let mut watched = repository("octo", "app");
    insert(&store, &watched).await.unwrap();
    assert_eq!(find(&store, watched.id).await, Some(watched.clone()));
    watched.branch_pattern = "feature/*".to_owned();
    watched.auto_post = true;
    watched.feedback_mark = Some(Utc.with_ymd_and_hms(2026, 12, 21, 8, 30, 0).unwrap());

    let mut tx = store.begin().await.unwrap();
    store
        .update_repository(tx.as_mut(), &watched)
        .await
        .unwrap();
    tx.commit().await.unwrap();

    assert_eq!(find(&store, watched.id).await, Some(watched));
}

#[tokio::test]
async fn watching_the_same_repository_twice_in_any_case_is_a_conflict() {
    let database = Database::new();
    let store = database.open().await;
    insert(&store, &repository("octo", "app")).await.unwrap();

    let again = insert(&store, &repository("Octo", "APP")).await;

    assert_eq!(again, Err(StoreError::Conflict));
}

#[tokio::test]
async fn updating_a_repository_that_is_not_watched_is_refused() {
    let database = Database::new();
    let store = database.open().await;
    let mut tx = store.begin().await.unwrap();

    let updated = store
        .update_repository(tx.as_mut(), &repository("octo", "app"))
        .await;

    assert_eq!(updated, Err(StoreError::NotFound));
}

#[tokio::test]
async fn a_transaction_dropped_without_commit_changes_nothing() {
    let database = Database::new();
    let store = database.open().await;
    let watched = repository("octo", "app");
    let mut tx = store.begin().await.unwrap();
    store
        .insert_repository(tx.as_mut(), &watched)
        .await
        .unwrap();
    drop(tx);

    assert_eq!(find(&store, watched.id).await, None);
}

#[tokio::test]
async fn a_second_writer_waits_for_the_first_and_reads_what_it_wrote() {
    let database = Database::new();
    let store = database.open().await;
    let mut first = store.begin().await.unwrap();
    let mut settings = store.settings(first.as_mut()).await.unwrap();
    let other = store.clone();
    let second = tokio::spawn(async move {
        let mut tx = other.begin().await?;
        let mut settings = other.settings(tx.as_mut()).await?;
        settings.daily_review_limit += 1;
        other.save_settings(tx.as_mut(), &settings).await?;
        tx.commit().await
    });
    tokio::time::sleep(Duration::from_millis(200)).await;
    settings.daily_review_limit += 1;
    store
        .save_settings(first.as_mut(), &settings)
        .await
        .unwrap();
    first.commit().await.unwrap();
    second.await.unwrap().unwrap();

    let mut tx = store.begin().await.unwrap();
    let saved = store.settings(tx.as_mut()).await.unwrap();

    assert_eq!(
        saved.daily_review_limit,
        Settings::default().daily_review_limit + 2
    );
}

#[tokio::test]
async fn the_repository_list_is_paginated_in_name_order() {
    let database = Database::new();
    let store = database.open().await;
    for name in ["c", "a", "B"] {
        insert(&store, &repository("octo", name)).await.unwrap();
    }
    let mut tx = store.begin().await.unwrap();

    let mut pages = Vec::new();
    for number in 1..=3 {
        let page = store
            .repositories(tx.as_mut(), PageRequest::new(number, 2))
            .await
            .unwrap();
        assert_eq!(page.total, 3);
        assert_eq!(page.request, PageRequest::new(number, 2));
        pages.push(
            page.items
                .into_iter()
                .map(|found| found.name)
                .collect::<Vec<_>>(),
        );
    }

    assert_eq!(pages, [vec!["a", "B"], vec!["c"], vec![]]);
}

#[tokio::test]
async fn the_schema_holds_one_review_per_head_with_its_title_and_findings_with_their_side() {
    let database = Database::new();
    let store = database.open().await;
    let watched = repository("octo", "app");
    insert(&store, &watched).await.unwrap();
    let mut connection = raw(&database.path()).await;
    let review = "INSERT INTO reviews (id, repository_id, number, title, head_sha, created_at, \
                  status, attempts, summary, coverage, input_tokens, output_tokens, \
                  served_models) \
                  VALUES (?, ?, 1, 'title', 'abc', '2026-12-21T00:00:00Z', 'queued', 0, '', \
                  '{}', 0, 0, '[]')";
    let review_id = Uuid::new_v4();
    sqlx::query(review)
        .bind(review_id)
        .bind(watched.id)
        .execute(&mut connection)
        .await
        .unwrap();

    let same_head = sqlx::query(review)
        .bind(Uuid::new_v4())
        .bind(watched.id)
        .execute(&mut connection)
        .await;
    let unknown_repository = sqlx::query(review)
        .bind(Uuid::new_v4())
        .bind(Uuid::new_v4())
        .execute(&mut connection)
        .await;
    let finding = sqlx::query(
        "INSERT INTO findings (id, review_id, severity, verdict, path, line, side, placement, \
         body) VALUES (?, ?, 'nit', 'confirmed', 'a.rs', 1, 'left', 'line', 'body')",
    )
    .bind(Uuid::new_v4())
    .bind(review_id)
    .execute(&mut connection)
    .await;

    assert!(same_head.is_err());
    assert!(unknown_repository.is_err());
    assert!(finding.is_ok(), "{finding:?}");
}
