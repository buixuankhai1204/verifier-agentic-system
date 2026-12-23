use std::path::{Path, PathBuf};
use std::time::Duration;

use chrono::{DateTime, TimeDelta, TimeZone, Utc};
use pr_reviewer_core::adapter::keychain::Keychain;
use pr_reviewer_core::adapter::sqlite::SqliteStore;
use pr_reviewer_core::domain::complexity::Complexity;
use pr_reviewer_core::domain::finding::{
    DiffSide, Finding, Location, Placement, Severity, TrailRole, TrailStep, Verdict,
};
use pr_reviewer_core::domain::lesson::{Evidence, EvidenceSource, Lesson, LessonStatus};
use pr_reviewer_core::domain::pagination::PageRequest;
use pr_reviewer_core::domain::provider::ProviderKind;
use pr_reviewer_core::domain::repository::{Repository, Settings};
use pr_reviewer_core::domain::review::{
    Coverage, DraftContent, GithubIds, NewReview, Review, ReviewState, ReviewStatus, TokenUsage,
};
use pr_reviewer_core::domain::review_step::{NewStep, StepInsert, StepPage};
use pr_reviewer_core::platform::port::lesson_store::LessonStore;
use pr_reviewer_core::platform::port::secret_store::{SecretKind, SecretStore};
use pr_reviewer_core::platform::port::step_log::StepLog;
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
            provider: ProviderKind::OpenAi,
            model: model.to_owned(),
            token_budget: 7,
            daily_review_limit: 3,
            scan_interval_minutes: 15,
            auto_scan: false,
            smart_routing: true,
            model_low: "small".to_owned(),
            model_high: "large".to_owned(),
        };
        store.save_settings(tx.as_mut(), &settings).await.unwrap();
    }
    tx.commit().await.unwrap();

    let reopened = database.open().await;
    let mut tx = reopened.begin().await.unwrap();

    assert_eq!(
        reopened.settings(tx.as_mut()).await.unwrap(),
        Settings {
            provider: ProviderKind::OpenAi,
            model: "second".to_owned(),
            token_budget: 7,
            daily_review_limit: 3,
            scan_interval_minutes: 15,
            auto_scan: false,
            smart_routing: true,
            model_low: "small".to_owned(),
            model_high: "large".to_owned(),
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

async fn watched(store: &SqliteStore) -> Repository {
    let watched = repository("octo", "app");
    insert(store, &watched).await.unwrap();
    watched
}

fn at(millis: i64) -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, 21, 0, 0, 0).unwrap() + TimeDelta::milliseconds(millis)
}

fn queued(repository: &Repository, number: u64, created_at: DateTime<Utc>) -> NewReview {
    NewReview {
        id: Uuid::new_v4(),
        repository_id: repository.id,
        number,
        title: "Add retries".to_owned(),
        head_sha: "abc123".to_owned(),
        created_at,
    }
}

async fn add(store: &SqliteStore, review: &NewReview) -> bool {
    let mut tx = store.begin().await.unwrap();
    let added = store.insert_review(tx.as_mut(), review).await.unwrap();
    tx.commit().await.unwrap();
    added
}

async fn claim(store: &SqliteStore) -> Option<Review> {
    let mut tx = store.begin().await.unwrap();
    let claimed = store.claim_queued_review(tx.as_mut(), &[]).await.unwrap();
    tx.commit().await.unwrap();
    claimed
}

async fn stored(store: &SqliteStore, id: Uuid) -> Option<Review> {
    let mut tx = store.begin().await.unwrap();
    store.review(tx.as_mut(), id).await.unwrap()
}

#[tokio::test]
async fn a_second_insert_for_the_same_head_changes_nothing() {
    let database = Database::new();
    let store = database.open().await;
    let repository = watched(&store).await;
    let first = queued(&repository, 7, at(0));
    assert!(add(&store, &first).await);
    let mut expected = Review::queued(first);
    expected.start().unwrap();
    let running = claim(&store).await.unwrap();

    let added = add(&store, &queued(&repository, 7, at(1))).await;

    assert!(!added);
    let mut tx = store.begin().await.unwrap();
    let all = store
        .reviews(tx.as_mut(), PageRequest::default())
        .await
        .unwrap();
    assert_eq!(running, expected);
    assert_eq!(all.items, [expected]);
}

#[tokio::test(flavor = "multi_thread")]
async fn concurrent_claimers_get_different_reviews_oldest_first() {
    let database = Database::new();
    let store = database.open().await;
    let repository = watched(&store).await;
    let newer = queued(&repository, 2, at(500));
    let older = queued(&repository, 1, at(0));
    add(&store, &newer).await;
    add(&store, &older).await;
    let mut first = store.begin().await.unwrap();
    let first_claim = store
        .claim_queued_review(first.as_mut(), &[])
        .await
        .unwrap()
        .unwrap();
    let other = store.clone();
    let second = tokio::spawn(async move { claim(&other).await });
    tokio::time::sleep(Duration::from_millis(200)).await;
    first.commit().await.unwrap();

    let second_claim = second.await.unwrap().unwrap();

    assert_eq!(first_claim.state().id, older.id);
    assert_eq!(second_claim.state().id, newer.id);
    assert_eq!(second_claim.state().status, ReviewStatus::Running);
    assert_eq!(claim(&store).await, None);
}

#[tokio::test]
async fn a_review_keeps_its_attempts_draft_and_github_ids_across_a_reopen() {
    let database = Database::new();
    let store = database.open().await;
    let repository = watched(&store).await;
    add(&store, &queued(&repository, 7, at(0))).await;
    let mut review = claim(&store).await.unwrap();
    review
        .retry_later(
            "overloaded".to_owned(),
            TokenUsage {
                input_tokens: 2,
                output_tokens: 1,
            },
        )
        .unwrap();
    let retried = review.clone();
    let mut tx = store.begin().await.unwrap();
    store.update_review(tx.as_mut(), &review).await.unwrap();
    tx.commit().await.unwrap();
    assert_eq!(stored(&store, review.state().id).await, Some(retried));
    review.start().unwrap();
    review
        .complete(DraftContent {
            summary: "One blocker".to_owned(),
            coverage: Coverage {
                files_read: vec!["read".to_owned()],
                files_skipped: vec!["skipped".to_owned()],
                related_skipped: vec!["related".to_owned()],
                checks_applied: vec!["check".to_owned()],
                notes: vec!["note".to_owned()],
            },
            usage: TokenUsage {
                input_tokens: 10,
                output_tokens: 5,
            },
            served_models: vec!["claude-sonnet-5-5".to_owned()],
        })
        .unwrap();
    review.start_posting().unwrap();
    review
        .mark_posted(GithubIds {
            review_id: 11,
            comment_ids: vec![12, 13],
        })
        .unwrap();
    let mut tx = store.begin().await.unwrap();
    store.update_review(tx.as_mut(), &review).await.unwrap();
    tx.commit().await.unwrap();

    let reopened = database.open().await;

    assert_eq!(stored(&reopened, review.state().id).await, Some(review));
}

#[tokio::test]
async fn updating_a_review_that_was_never_stored_is_refused() {
    let database = Database::new();
    let store = database.open().await;
    let repository = watched(&store).await;
    let mut tx = store.begin().await.unwrap();

    let updated = store
        .update_review(tx.as_mut(), &Review::queued(queued(&repository, 7, at(0))))
        .await;

    assert_eq!(updated, Err(StoreError::NotFound));
}

#[tokio::test]
async fn reviews_are_counted_per_repository_from_an_instant_on() {
    let database = Database::new();
    let store = database.open().await;
    let counted = watched(&store).await;
    let other = repository("octo", "other");
    insert(&store, &other).await.unwrap();
    for (number, millis) in [(1, -1), (2, 0), (3, 500)] {
        add(&store, &queued(&counted, number, at(millis))).await;
    }
    add(&store, &queued(&other, 1, at(500))).await;
    let mut tx = store.begin().await.unwrap();

    let count = store
        .reviews_created_since(tx.as_mut(), counted.id, at(0))
        .await;

    assert_eq!(count, Ok(2));
}

#[tokio::test]
async fn the_review_list_is_paginated_newest_first() {
    let database = Database::new();
    let store = database.open().await;
    let repository = watched(&store).await;
    for (number, millis) in [(2, 500), (1, 0), (3, 1000)] {
        add(&store, &queued(&repository, number, at(millis))).await;
    }
    let mut tx = store.begin().await.unwrap();

    let mut pages = Vec::new();
    for number in 1..=2 {
        let page = store
            .reviews(tx.as_mut(), PageRequest::new(number, 2))
            .await
            .unwrap();
        assert_eq!(page.total, 3);
        pages.push(
            page.items
                .iter()
                .map(|review| review.state().number)
                .collect::<Vec<_>>(),
        );
    }

    assert_eq!(pages, [vec![3, 2], vec![1]]);
}

#[tokio::test]
async fn findings_are_read_back_in_order_one_page_of_one_review_at_a_time() {
    let database = Database::new();
    let store = database.open().await;
    let repository = watched(&store).await;
    let review = queued(&repository, 1, at(0));
    let other = queued(&repository, 2, at(0));
    add(&store, &review).await;
    add(&store, &other).await;
    let anchored = Finding {
        id: Uuid::new_v4(),
        review_id: review.id,
        severity: Severity::Blocker,
        verdict: Verdict::Confirmed,
        location: Some(Location {
            path: "src/lib.rs".to_owned(),
            line: 3,
            side: DiffSide::Left,
        }),
        placement: Placement::Line,
        scenario: Some("empty input".to_owned()),
        body: "This panics.".to_owned(),
        trail: vec![
            trail_step(TrailRole::Fix, "src/z.rs", 40, DiffSide::Right, false),
            trail_step(TrailRole::Cause, "src/lib.rs", 3, DiffSide::Left, true),
            trail_step(TrailRole::Through, "src/b.rs", 7, DiffSide::Right, true),
            trail_step(TrailRole::Breaks, "src/a.rs", 1, DiffSide::Right, false),
        ],
        lesson_id: Some(Uuid::new_v4()),
    };
    let findings = [
        anchored.clone(),
        Finding {
            id: Uuid::new_v4(),
            severity: Severity::ShouldFix,
            verdict: Verdict::Rejected {
                reason: "guarded by the caller".to_owned(),
            },
            location: None,
            placement: Placement::Summary,
            scenario: None,
            trail: Vec::new(),
            lesson_id: None,
            ..anchored.clone()
        },
        Finding {
            id: Uuid::new_v4(),
            severity: Severity::Nit,
            location: Some(Location {
                path: "src/main.rs".to_owned(),
                line: 9,
                side: DiffSide::Right,
            }),
            ..anchored.clone()
        },
        Finding {
            id: Uuid::new_v4(),
            severity: Severity::Question,
            ..anchored.clone()
        },
    ];
    let elsewhere = Finding {
        id: Uuid::new_v4(),
        review_id: other.id,
        ..anchored
    };
    let mut tx = store.begin().await.unwrap();
    store.insert_findings(tx.as_mut(), &findings).await.unwrap();
    store
        .insert_findings(tx.as_mut(), &[elsewhere])
        .await
        .unwrap();
    tx.commit().await.unwrap();
    let mut tx = store.begin().await.unwrap();

    let mut read = Vec::new();
    for number in 1..=2 {
        let page = store
            .findings(tx.as_mut(), review.id, PageRequest::new(number, 3))
            .await
            .unwrap();
        assert_eq!(page.total, 4);
        read.extend(page.items);
    }

    assert_eq!(read, findings);
}

fn trail_step(role: TrailRole, path: &str, line: u32, side: DiffSide, checked: bool) -> TrailStep {
    TrailStep {
        role,
        path: path.to_owned(),
        line,
        side,
        checked,
    }
}

const TRAIL_MIGRATION: i64 = 20_261_226_000_000;

#[tokio::test]
async fn a_finding_stored_before_trails_reads_with_an_empty_one() {
    let database = Database::new();
    database_before(&database, TRAIL_MIGRATION).await;
    let (review_id, finding_id) = (Uuid::new_v4(), Uuid::new_v4());
    let mut old = raw(&database.path()).await;
    let repository_id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO repositories (id, owner, name, branch_pattern, auto_post) \
         VALUES (?, 'o', 'n', '*', FALSE)",
    )
    .bind(repository_id)
    .execute(&mut old)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO reviews (id, repository_id, number, title, head_sha, created_at, status, \
         attempts, summary, coverage, input_tokens, output_tokens, served_models) \
         VALUES (?, ?, 1, 'title', 'abc', '2026-12-21T00:00:00Z', 'draft', 0, '', '{}', 0, 0, '[]')",
    )
    .bind(review_id)
    .bind(repository_id)
    .execute(&mut old)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO findings (id, review_id, severity, verdict, path, line, side, placement, \
         body) VALUES (?, ?, 'nit', 'confirmed', 'src/lib.rs', 3, 'right', 'line', 'Old.')",
    )
    .bind(finding_id)
    .bind(review_id)
    .execute(&mut old)
    .await
    .unwrap();
    old.close().await.unwrap();

    let store = database.open().await;
    let mut tx = store.begin().await.unwrap();
    let found = store.finding(tx.as_mut(), finding_id).await.unwrap();

    let found = found.unwrap();
    assert_eq!(found.body, "Old.");
    assert_eq!(found.trail, []);
}

#[tokio::test]
async fn a_damaged_trail_is_a_store_error_and_unreadable_text_is_not_echoed() {
    let database = Database::new();
    let store = database.open().await;
    let repository = watched(&store).await;
    let review = queued(&repository, 1, at(0));
    add(&store, &review).await;
    let finding_id = Uuid::new_v4();
    let mut raw = raw(&database.path()).await;
    sqlx::query(
        "INSERT INTO findings (id, review_id, severity, verdict, placement, body) \
         VALUES (?, ?, 'nit', 'confirmed', 'summary', 'Body.')",
    )
    .bind(finding_id)
    .bind(review.id)
    .execute(&mut raw)
    .await
    .unwrap();

    for damaged in [
        "secret not json",
        "",
        "{}",
        r#"[{"role":"cause","path":"a","line":1,"side":"right"}]"#,
        r#"[{"role":"cause","path":"a","line":-1,"side":"right","checked":true}]"#,
        r#"[{"role":"origin","path":"a","line":1,"side":"right","checked":true}]"#,
        r#"[{"role":"cause","path":"a","line":1,"side":"up","checked":true}]"#,
    ] {
        sqlx::query("UPDATE findings SET trail = ? WHERE id = ?")
            .bind(damaged)
            .bind(finding_id)
            .execute(&mut raw)
            .await
            .unwrap();
        let mut tx = store.begin().await.unwrap();
        let outcome = store.finding(tx.as_mut(), finding_id).await;

        let Err(StoreError::Failed(message)) = outcome else {
            panic!("{damaged} was read as {outcome:?}");
        };
        assert!(!message.contains("secret"), "{message}");
    }
}

const PROVIDER_MIGRATION: i64 = 20_261_223_000_000;

async fn database_from_before_providers(database: &Database) {
    database_before(database, PROVIDER_MIGRATION).await;
}

const SCAN_ROUTING_MIGRATION: i64 = 20_261_225_000_000;

async fn database_before(database: &Database, version: i64) {
    let mut migrator = sqlx::migrate!("../core/migrations");
    migrator.migrations = migrator
        .migrations
        .iter()
        .filter(|migration| migration.version < version)
        .cloned()
        .collect::<Vec<_>>()
        .into();
    let mut old = SqliteConnection::connect_with(
        &SqliteConnectOptions::new()
            .filename(database.path())
            .create_if_missing(true),
    )
    .await
    .unwrap();
    migrator.run(&mut old).await.unwrap();
    sqlx::query(
        "INSERT INTO settings (id, model, token_budget, daily_review_limit) \
         VALUES (1, 'claude-opus-4-5', 9, 4)",
    )
    .execute(&mut old)
    .await
    .unwrap();
    old.close().await.unwrap();
}

#[tokio::test]
async fn an_install_from_before_providers_opens_as_anthropic_with_its_old_key_found() {
    let database = Database::new();
    database_from_before_providers(&database).await;
    let keychain = Keychain::with_store(keyring_core::mock::Store::new().unwrap());
    keychain
        .save(
            SecretKind::AiKey(ProviderKind::Anthropic),
            &"saved-before".into(),
        )
        .await
        .unwrap();

    let store = database.open().await;
    let mut tx = store.begin().await.unwrap();
    let settings = store.settings(tx.as_mut()).await.unwrap();

    assert_eq!(settings.provider, ProviderKind::Anthropic);
    assert_eq!(settings.model, "claude-opus-4-5");
    assert!(
        keychain
            .read(SecretKind::AiKey(settings.provider))
            .await
            .unwrap()
            .is_some()
    );
}

#[tokio::test]
async fn an_unknown_provider_in_the_column_is_a_store_error_not_a_panic() {
    let database = Database::new();
    database_from_before_providers(&database).await;
    let store = database.open().await;
    let mut other = raw(&database.path()).await;
    sqlx::query("UPDATE settings SET provider = 'mystery'")
        .execute(&mut other)
        .await
        .unwrap();
    other.close().await.unwrap();
    let mut tx = store.begin().await.unwrap();

    let loaded = store.settings(tx.as_mut()).await;

    assert!(matches!(loaded, Err(StoreError::Failed(message)) if message.contains("mystery")));
}

fn step(review: Uuid, tool: &str) -> NewStep {
    NewStep {
        id: Uuid::new_v4(),
        review_id: review,
        tool: tool.to_owned(),
        target: format!("src/{tool}.rs"),
        outcome: "ok".to_owned(),
    }
}

async fn queued_review(store: &SqliteStore) -> Uuid {
    let repository = watched(store).await;
    let review = queued(&repository, 1, at(0));
    add(store, &review).await;
    review.id
}

async fn record(store: &SqliteStore, new: &NewStep) -> StepInsert {
    let mut tx = store.begin().await.unwrap();
    let inserted = store.insert_step(tx.as_mut(), new).await.unwrap();
    tx.commit().await.unwrap();
    inserted
}

async fn step_page(store: &SqliteStore, review: Uuid, page: PageRequest) -> StepPage {
    let mut tx = store.begin().await.unwrap();
    store.steps(tx.as_mut(), review, page).await.unwrap()
}

#[tokio::test]
async fn steps_get_the_next_position_and_come_back_in_that_order_across_pages() {
    let database = Database::new();
    let store = database.open().await;
    let review = queued_review(&store).await;
    for tool in ["a", "b", "c"] {
        record(&store, &step(review, tool)).await;
    }

    let first = step_page(&store, review, PageRequest::new(1, 2)).await;
    let second = step_page(&store, review, PageRequest::new(2, 2)).await;

    let tools: Vec<_> = first
        .items
        .iter()
        .chain(&second.items)
        .map(|s| (s.position, s.tool.as_str()))
        .collect();
    assert_eq!(tools, [(1, "a"), (2, "b"), (3, "c")]);
    assert_eq!(first.total, 3);
    assert!(!first.truncated);
}

#[tokio::test]
async fn the_page_size_of_steps_is_clamped() {
    let database = Database::new();
    let store = database.open().await;
    let review = queued_review(&store).await;

    let page = step_page(&store, review, PageRequest::new(1, 100_000)).await;

    assert_eq!(page.request.per_page(), 100);
}

#[tokio::test]
async fn two_concurrent_inserts_for_one_review_get_distinct_positions() {
    let database = Database::new();
    let store = database.open().await;
    let review = queued_review(&store).await;
    let mut tasks = Vec::new();
    for tool in ["a", "b", "c", "d"] {
        let store = store.clone();
        tasks.push(tokio::spawn(async move {
            record(&store, &step(review, tool)).await
        }));
    }
    let mut positions = Vec::new();
    for task in tasks {
        match task.await.unwrap() {
            StepInsert::Stored { position } => positions.push(position),
            StepInsert::Dropped => panic!("dropped"),
        }
    }
    positions.sort();

    assert_eq!(positions, [1, 2, 3, 4]);
}

#[tokio::test]
async fn the_501st_step_is_not_stored_and_the_page_says_so() {
    let database = Database::new();
    let store = database.open().await;
    let review = queued_review(&store).await;
    let mut tx = store.begin().await.unwrap();
    for _ in 0..500 {
        let inserted = store
            .insert_step(tx.as_mut(), &step(review, "read"))
            .await
            .unwrap();
        assert!(matches!(inserted, StepInsert::Stored { .. }));
    }
    let extra = store
        .insert_step(tx.as_mut(), &step(review, "read"))
        .await
        .unwrap();
    tx.commit().await.unwrap();

    let page = step_page(&store, review, PageRequest::new(1, 100)).await;

    assert_eq!(extra, StepInsert::Dropped);
    assert_eq!(page.total, 500);
    assert!(page.truncated);
}

#[tokio::test]
async fn exactly_500_steps_are_not_reported_as_truncated() {
    let database = Database::new();
    let store = database.open().await;
    let review = queued_review(&store).await;
    let mut tx = store.begin().await.unwrap();
    for _ in 0..500 {
        store
            .insert_step(tx.as_mut(), &step(review, "read"))
            .await
            .unwrap();
    }
    tx.commit().await.unwrap();

    assert!(
        !step_page(&store, review, PageRequest::default())
            .await
            .truncated
    );
}

#[tokio::test]
async fn deleting_steps_in_a_transaction_clears_them_and_the_truncation_and_rolls_back_with_it() {
    let database = Database::new();
    let store = database.open().await;
    let review = queued_review(&store).await;
    let other = {
        let repository = repository("octo", "other");
        insert(&store, &repository).await.unwrap();
        let other = queued(&repository, 2, at(1));
        add(&store, &other).await;
        other.id
    };
    let mut tx = store.begin().await.unwrap();
    for _ in 0..501 {
        store
            .insert_step(tx.as_mut(), &step(review, "read"))
            .await
            .unwrap();
    }
    store
        .insert_step(tx.as_mut(), &step(other, "read"))
        .await
        .unwrap();
    tx.commit().await.unwrap();

    let mut abandoned = store.begin().await.unwrap();
    store
        .delete_steps(abandoned.as_mut(), review)
        .await
        .unwrap();
    drop(abandoned);
    assert_eq!(
        step_page(&store, review, PageRequest::default())
            .await
            .total,
        500
    );

    let mut tx = store.begin().await.unwrap();
    store.delete_steps(tx.as_mut(), review).await.unwrap();
    tx.commit().await.unwrap();

    let cleared = step_page(&store, review, PageRequest::default()).await;
    assert_eq!((cleared.total, cleared.truncated), (0, false));
    assert_eq!(
        step_page(&store, other, PageRequest::default()).await.total,
        1
    );
    assert_eq!(
        record(&store, &step(review, "again")).await,
        StepInsert::Stored { position: 1 }
    );
}

#[tokio::test]
async fn an_install_from_before_scan_control_scans_every_five_minutes_and_has_no_routing() {
    let database = Database::new();
    database_before(&database, SCAN_ROUTING_MIGRATION).await;
    let mut old = raw(&database.path()).await;
    let id = Uuid::new_v4();
    sqlx::query("PRAGMA foreign_keys = OFF")
        .execute(&mut old)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO reviews (id, repository_id, number, title, head_sha, created_at, status, \
         attempts, summary, coverage, input_tokens, output_tokens, served_models) \
         VALUES (?, ?, 1, 't', 'sha', '2026-12-21T00:00:00Z', 'draft', 0, '', '{}', 0, 0, '[]')",
    )
    .bind(id)
    .bind(Uuid::new_v4())
    .execute(&mut old)
    .await
    .unwrap();
    old.close().await.unwrap();
    let store = database.open().await;
    let review = stored(&store, id).await.unwrap();
    assert_eq!(review.state().complexity, None);
    assert_eq!(review.state().routed_model, None);
    assert_eq!(review.state().routed_provider, None);
    let mut tx = store.begin().await.unwrap();

    let settings = store.settings(tx.as_mut()).await.unwrap();

    assert_eq!(settings.scan_interval_minutes, 5);
    assert!(settings.auto_scan);
    assert!(!settings.smart_routing);
    assert_eq!(settings.model_low, "");
    assert_eq!(settings.model_high, "");
}

#[tokio::test]
async fn a_review_keeps_its_level_routed_model_and_provider_and_an_old_one_has_none() {
    let database = Database::new();
    let store = database.open().await;
    let repository = watched(&store).await;
    add(&store, &queued(&repository, 1, at(0))).await;
    let review = claim(&store).await.unwrap();
    assert_eq!(review.state().complexity, None);
    assert_eq!(review.state().routed_model, None);
    assert_eq!(review.state().routed_provider, None);
    let routed = Review::restore(ReviewState {
        complexity: Some(Complexity::High),
        routed_model: Some("large".to_owned()),
        routed_provider: Some(ProviderKind::OpenAi),
        ..review.state().clone()
    });
    let mut tx = store.begin().await.unwrap();
    store.update_review(tx.as_mut(), &routed).await.unwrap();
    tx.commit().await.unwrap();

    let reopened = database.open().await;

    assert_eq!(stored(&reopened, routed.state().id).await, Some(routed));
}

#[tokio::test]
async fn an_unknown_complexity_in_the_column_is_a_store_error_not_a_panic() {
    let database = Database::new();
    let store = database.open().await;
    let repository = watched(&store).await;
    let new = queued(&repository, 1, at(0));
    add(&store, &new).await;
    let mut other = raw(&database.path()).await;
    sqlx::query("UPDATE reviews SET complexity = 'extreme'")
        .execute(&mut other)
        .await
        .unwrap();
    other.close().await.unwrap();
    let mut tx = store.begin().await.unwrap();

    let found = store.review(tx.as_mut(), new.id).await;

    assert!(matches!(found, Err(StoreError::Failed(message)) if message.contains("extreme")));
}

const LEARNING_MIGRATION: i64 = 20_261_227_000_000;

#[tokio::test]
async fn an_install_from_before_learning_reads_its_findings_and_lessons_unchanged() {
    let database = Database::new();
    database_before(&database, LEARNING_MIGRATION).await;
    let (repository_id, review_id) = (Uuid::new_v4(), Uuid::new_v4());
    let finding = Finding {
        id: Uuid::new_v4(),
        review_id,
        severity: Severity::Nit,
        verdict: Verdict::Confirmed,
        location: Some(Location {
            path: "src/lib.rs".to_owned(),
            line: 3,
            side: DiffSide::Right,
        }),
        placement: Placement::Line,
        scenario: Some("When it is empty.".to_owned()),
        body: "Old.".to_owned(),
        trail: Vec::new(),
        lesson_id: None,
    };
    let lesson = Lesson {
        id: Uuid::new_v4(),
        repository_id,
        status: LessonStatus::Accepted,
        text: "Check the empty case.".to_owned(),
        path: Some("src/**".to_owned()),
        evidence: vec![Evidence {
            source: EvidenceSource::ReviewComment,
            reference: "7".to_owned(),
            author: Some("octo".to_owned()),
            excerpt: "Empty input panics.".to_owned(),
        }],
        origin: None,
        created_at: at(0),
    };
    let mut old = raw(&database.path()).await;
    sqlx::query(
        "INSERT INTO repositories (id, owner, name, branch_pattern, auto_post) \
         VALUES (?, 'o', 'n', '*', FALSE)",
    )
    .bind(repository_id)
    .execute(&mut old)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO reviews (id, repository_id, number, title, head_sha, created_at, status, \
         attempts, summary, coverage, input_tokens, output_tokens, served_models) \
         VALUES (?, ?, 1, 'title', 'abc', '2026-12-21T00:00:00Z', 'draft', 0, '', '{}', 0, 0, '[]')",
    )
    .bind(review_id)
    .bind(repository_id)
    .execute(&mut old)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO findings (id, review_id, severity, verdict, path, line, side, placement, \
         scenario, body) \
         VALUES (?, ?, 'nit', 'confirmed', 'src/lib.rs', 3, 'right', 'line', \
         'When it is empty.', 'Old.')",
    )
    .bind(finding.id)
    .bind(review_id)
    .execute(&mut old)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO lessons (id, repository_id, status, text, path, evidence, created_at) \
         VALUES (?, ?, 'accepted', 'Check the empty case.', 'src/**', \
         '[{\"source\":\"review_comment\",\"reference\":\"7\",\"author\":\"octo\",\
         \"excerpt\":\"Empty input panics.\"}]', ?)",
    )
    .bind(lesson.id)
    .bind(repository_id)
    .bind(lesson.created_at)
    .execute(&mut old)
    .await
    .unwrap();
    old.close().await.unwrap();

    let store = database.open().await;
    let mut tx = store.begin().await.unwrap();

    assert_eq!(
        store.finding(tx.as_mut(), finding.id).await.unwrap(),
        Some(finding)
    );
    assert_eq!(
        store.lesson(tx.as_mut(), lesson.id).await.unwrap(),
        Some(lesson)
    );
}

async fn columns(connection: &mut SqliteConnection, table: &str) -> Vec<(String, String, bool)> {
    sqlx::query_as("SELECT name, type, \"notnull\" FROM pragma_table_info(?) ORDER BY cid")
        .bind(table)
        .fetch_all(connection)
        .await
        .unwrap()
}

async fn indexes(connection: &mut SqliteConnection, table: &str) -> Vec<(bool, String)> {
    sqlx::query_as(
        "SELECT i.\"unique\", (SELECT group_concat(name) FROM pragma_index_info(i.name)) \
         FROM pragma_index_list(?) AS i ORDER BY 2",
    )
    .bind(table)
    .fetch_all(connection)
    .await
    .unwrap()
}

fn column(name: &str, kind: &str, required: bool) -> (String, String, bool) {
    (name.to_owned(), kind.to_owned(), required)
}

#[tokio::test]
async fn the_schema_holds_removed_comments_and_fix_attempts_with_their_indexes() {
    let database = Database::new();
    database.open().await;
    let mut connection = raw(&database.path()).await;

    assert_eq!(
        columns(&mut connection, "dismissed_findings").await,
        [
            column("id", "BLOB", true),
            column("repository_id", "BLOB", true),
            column("review_id", "BLOB", true),
            column("severity", "TEXT", true),
            column("path", "TEXT", false),
            column("line", "INTEGER", false),
            column("body", "TEXT", true),
            column("original_body", "TEXT", false),
            column("lesson_id", "BLOB", false),
            column("dismissed_at", "TEXT", true),
        ]
    );
    assert_eq!(
        columns(&mut connection, "fix_attempts").await,
        [
            column("repository_id", "BLOB", true),
            column("number", "INTEGER", true),
            column("attempts", "INTEGER", true),
            column("attempted_at", "TEXT", true),
        ]
    );
    let dismissed = indexes(&mut connection, "dismissed_findings").await;
    assert!(dismissed.contains(&(false, "repository_id,dismissed_at".to_owned())));
    assert!(dismissed.contains(&(false, "lesson_id".to_owned())));
    assert_eq!(
        indexes(&mut connection, "fix_attempts").await,
        [(true, "repository_id,number".to_owned())]
    );
}

#[tokio::test]
async fn the_learning_columns_on_older_tables_are_optional_and_findings_are_indexed_by_lesson() {
    let database = Database::new();
    database.open().await;
    let mut connection = raw(&database.path()).await;

    for (table, name, kind) in [
        ("reviews", "outcome_checked_at", "TEXT"),
        ("reviews", "outcome_settled_at", "TEXT"),
        ("findings", "original_body", "TEXT"),
        ("findings", "lesson_id", "BLOB"),
        ("findings", "outcome", "TEXT"),
        ("findings", "outcome_at", "TEXT"),
        ("lessons", "origin", "TEXT"),
    ] {
        let found = columns(&mut connection, table).await;
        assert!(
            found.contains(&column(name, kind, false)),
            "{table}.{name}: {found:?}"
        );
    }
    assert!(
        indexes(&mut connection, "findings")
            .await
            .contains(&(false, "lesson_id".to_owned()))
    );
}

#[tokio::test]
async fn a_lesson_named_by_a_finding_and_a_removed_comment_can_still_be_deleted() {
    let database = Database::new();
    let store = database.open().await;
    let repository = watched(&store).await;
    let review = queued(&repository, 1, at(0));
    add(&store, &review).await;
    let lesson = Lesson {
        id: Uuid::new_v4(),
        repository_id: repository.id,
        status: LessonStatus::Accepted,
        text: "Check the empty case.".to_owned(),
        path: None,
        evidence: Vec::new(),
        origin: None,
        created_at: at(0),
    };
    let mut tx = store.begin().await.unwrap();
    store.insert_lesson(tx.as_mut(), &lesson).await.unwrap();
    tx.commit().await.unwrap();
    let mut connection = raw(&database.path()).await;
    sqlx::query(
        "INSERT INTO findings (id, review_id, severity, verdict, placement, body, lesson_id) \
         VALUES (?, ?, 'nit', 'confirmed', 'summary', 'Body.', ?)",
    )
    .bind(Uuid::new_v4())
    .bind(review.id)
    .bind(lesson.id)
    .execute(&mut connection)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO dismissed_findings (id, repository_id, review_id, severity, body, \
         lesson_id, dismissed_at) VALUES (?, ?, ?, 'nit', 'Body.', ?, ?)",
    )
    .bind(Uuid::new_v4())
    .bind(repository.id)
    .bind(review.id)
    .bind(lesson.id)
    .bind(at(0))
    .execute(&mut connection)
    .await
    .unwrap();

    let mut tx = store.begin().await.unwrap();

    store.delete_lesson(tx.as_mut(), lesson.id).await.unwrap();
    tx.commit().await.unwrap();
}
