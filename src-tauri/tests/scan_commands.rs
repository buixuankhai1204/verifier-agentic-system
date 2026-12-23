use std::sync::Arc;
use std::time::Duration;

use chrono::Utc;
use pr_reviewer_core::adapter::anthropic::AnthropicProvider;
use pr_reviewer_core::adapter::gemini::GeminiProvider;
use pr_reviewer_core::adapter::github::GitHub;
use pr_reviewer_core::adapter::gitmirror::GitMirror;
use pr_reviewer_core::adapter::keychain::Keychain;
use pr_reviewer_core::adapter::openai::OpenAiProvider;
use pr_reviewer_core::adapter::sqlite::SqliteStore;
use pr_reviewer_core::domain::pagination::PageRequest;
use pr_reviewer_core::domain::repository::{Repository, Settings};
use pr_reviewer_core::domain::review::{NewReview, Review, ReviewStatus, TokenUsage};
use pr_reviewer_core::platform::port::ai_providers::AiProviderSet;
use pr_reviewer_core::platform::port::secret_store::{SecretKind, SecretStore};
use pr_reviewer_core::platform::port::store::{Store, Transactor};
use pr_reviewer_lib::{ScanFlows, ScanPorts, handler, open_flows, start_scanning};
use secrecy::SecretString;
use serde_json::{Value, json};
use tauri::ipc::{CallbackFn, InvokeBody};
use tauri::test::{
    INVOKE_KEY, MockRuntime, get_ipc_response, mock_builder, mock_context, noop_assets,
};
use tauri::webview::InvokeRequest;
use tauri::{App, Manager, WebviewWindow, WebviewWindowBuilder};
use tempfile::TempDir;
use uuid::Uuid;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const HEAD: &str = "0123456789abcdef0123456789abcdef01234567";

async fn watched(directory: &TempDir) -> (Arc<SqliteStore>, Repository) {
    let store = Arc::new(
        SqliteStore::open(&directory.path().join("pr-reviewer.sqlite"))
            .await
            .unwrap(),
    );
    let repository = Repository::watch(Uuid::new_v4(), "acme".to_owned(), "web".to_owned());
    let mut tx = store.begin().await.unwrap();
    store
        .insert_repository(tx.as_mut(), &repository)
        .await
        .unwrap();
    tx.commit().await.unwrap();
    (store, repository)
}

async fn seeded(store: &SqliteStore, repository: &Repository, status: ReviewStatus) -> Uuid {
    let new = NewReview {
        id: Uuid::new_v4(),
        repository_id: repository.id,
        number: 7,
        title: "Add widgets".to_owned(),
        head_sha: HEAD.to_owned(),
        created_at: Utc::now(),
    };
    let mut state = Review::queued(new.clone()).state().clone();
    state.status = status;
    state.attempts = 3;
    state.usage = TokenUsage {
        input_tokens: 9,
        output_tokens: 9,
    };
    let mut tx = store.begin().await.unwrap();
    store.insert_review(tx.as_mut(), &new).await.unwrap();
    store
        .update_review(tx.as_mut(), &Review::restore(state))
        .await
        .unwrap();
    tx.commit().await.unwrap();
    new.id
}

async fn first_review(store: &SqliteStore) -> Option<Review> {
    let mut tx = store.begin().await.unwrap();
    let reviews = store
        .reviews(tx.as_mut(), PageRequest::new(1, 1))
        .await
        .unwrap();
    reviews.items.into_iter().next()
}

async fn shell(
    directory: &TempDir,
    store: Arc<SqliteStore>,
    github: &MockServer,
) -> (App<MockRuntime>, WebviewWindow<MockRuntime>) {
    shell_with_token(directory, store, github, true).await
}

async fn shell_with_token(
    directory: &TempDir,
    store: Arc<SqliteStore>,
    github: &MockServer,
    token_saved: bool,
) -> (App<MockRuntime>, WebviewWindow<MockRuntime>) {
    let secrets = Arc::new(Keychain::with_store(
        keyring_core::mock::Store::new().unwrap(),
    ));
    let token = ["host", "value", "under", "test"].join("-");
    if token_saved {
        secrets
            .save(SecretKind::GithubToken, &SecretString::from(token))
            .await
            .unwrap();
    }
    let app = mock_builder()
        .invoke_handler(handler())
        .build(mock_context(noop_assets()))
        .unwrap();
    app.manage(ScanFlows::new(ScanPorts {
        providers: Arc::new(AiProviderSet::new(
            Arc::new(AnthropicProvider::new().unwrap()),
            Arc::new(OpenAiProvider::new().unwrap()),
            Arc::new(GeminiProvider::new().unwrap()),
        )),
        host: Arc::new(GitHub::with_base_url(&github.uri()).unwrap()),
        secrets,
        reader: Arc::new(GitMirror::new(directory.path().join("mirrors"))),
        transactor: store.clone(),
        store: store.clone(),
        lessons: store.clone(),
        steps: store,
        wake: Arc::new(tokio::sync::Notify::new()),
    }));
    let window = WebviewWindowBuilder::new(&app, "main", Default::default())
        .build()
        .unwrap();
    (app, window)
}

fn call(
    window: &WebviewWindow<MockRuntime>,
    command: &str,
    arguments: Value,
) -> Result<Value, Value> {
    let request = InvokeRequest {
        cmd: command.into(),
        callback: CallbackFn(0),
        error: CallbackFn(1),
        url: "tauri://localhost".parse().unwrap(),
        body: InvokeBody::Json(arguments),
        headers: Default::default(),
        invoke_key: INVOKE_KEY.to_string(),
    };
    get_ipc_response(window, request).map(|body| body.deserialize::<Value>().unwrap())
}

#[tokio::test(flavor = "multi_thread")]
async fn a_failed_review_is_queued_again_once_and_the_status_names_each_repository() {
    let github = MockServer::start().await;
    let data = TempDir::new().unwrap();
    let (store, repository) = watched(&data).await;
    let review = seeded(&store, &repository, ReviewStatus::Failed).await;
    let (_app, window) = shell(&data, store, &github).await;

    let queued = call(&window, "review_now", json!({"reviewId": review})).unwrap();
    let again = call(&window, "review_now", json!({"reviewId": review}));
    let status = call(&window, "scan_status", json!({"page": 1, "perPage": 5})).unwrap();

    assert_eq!(queued["status"], "queued");
    assert_eq!(
        (&queued["inputTokens"], &queued["outputTokens"]),
        (&json!(0), &json!(0))
    );
    assert!(again.is_err(), "{again:?}");
    assert_eq!(
        status,
        json!({
            "scanning": false,
            "lastFinishedAt": null,
            "repositories": {
                "items": [{
                    "repositoryId": repository.id,
                    "dailyLimitReached": false,
                    "error": null,
                }],
                "total": 1,
                "page": 1,
                "perPage": 5,
            },
        })
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn the_status_reports_a_reached_daily_limit() {
    let github = MockServer::start().await;
    let data = TempDir::new().unwrap();
    let (store, repository) = watched(&data).await;
    seeded(&store, &repository, ReviewStatus::Draft).await;
    let mut tx = store.begin().await.unwrap();
    store
        .save_settings(tx.as_mut(), &Settings::new("model", 1, 1).unwrap())
        .await
        .unwrap();
    tx.commit().await.unwrap();
    let (_app, window) = shell(&data, store, &github).await;

    let status = call(&window, "scan_status", json!({"page": 1})).unwrap();

    assert_eq!(
        status["repositories"]["items"][0]["dailyLimitReached"],
        true
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn the_started_scanner_queues_an_open_pull_request_and_runs_it() {
    let github = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/repos/acme/web/pulls"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([{
            "number": 7, "title": "Add widgets", "body": null, "user": null,
            "state": "open",
            "head": {"ref": "task/1", "sha": HEAD, "repo": {"id": 1}},
            "base": {"ref": "main", "sha": HEAD, "repo": {"id": 1}},
            "draft": false,
        }])))
        .mount(&github)
        .await;
    let data = TempDir::new().unwrap();
    let (store, _) = watched(&data).await;
    let (app, window) = shell(&data, store.clone(), &github).await;

    start_scanning(app.handle());

    let failed = tokio::time::timeout(Duration::from_secs(20), async {
        loop {
            match first_review(&store).await {
                Some(review) if review.state().status == ReviewStatus::Failed => break review,
                _ => tokio::time::sleep(Duration::from_millis(20)).await,
            }
        }
    })
    .await
    .expect("the queued review runs");
    assert_eq!(
        failed.state().reason.as_deref(),
        Some("no Anthropic key is saved")
    );
    let status = call(&window, "scan_status", json!({"page": 1})).unwrap();
    assert_eq!(
        status["repositories"]["items"][0]["error"],
        "no Anthropic key is saved"
    );
    assert!(status["lastFinishedAt"].is_string(), "{status}");

    let queued = call(
        &window,
        "review_now",
        json!({"reviewId": failed.state().id}),
    )
    .unwrap();

    assert_eq!(queued["status"], "queued");
    tokio::time::timeout(Duration::from_secs(20), async {
        while first_review(&store).await.unwrap().state().status != ReviewStatus::Failed {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("review now wakes the queue");
}

#[tokio::test]
async fn starting_the_app_recovers_interrupted_reviews() {
    let data = TempDir::new().unwrap();
    let (store, repository) = watched(&data).await;
    seeded(&store, &repository, ReviewStatus::Running).await;

    let composed = open_flows(data.path()).await;

    assert!(composed.is_ok(), "{:?}", composed.err());
    assert_eq!(
        first_review(&store).await.unwrap().state().status,
        ReviewStatus::Queued
    );
}

fn open_pull_mock() -> Mock {
    Mock::given(method("GET"))
        .and(path("/repos/acme/web/pulls"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([{
            "number": 7, "title": "Add widgets", "body": null, "user": null,
            "state": "open",
            "head": {"ref": "task/1", "sha": HEAD, "repo": {"id": 1}},
            "base": {"ref": "main", "sha": HEAD, "repo": {"id": 1}},
            "draft": false,
        }])))
}

async fn turn_off_automatic_scan(store: &SqliteStore) {
    let mut settings = Settings::new("model", 1_000, 20).unwrap();
    settings.auto_scan = false;
    let mut tx = store.begin().await.unwrap();
    store.save_settings(tx.as_mut(), &settings).await.unwrap();
    tx.commit().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn scan_now_returns_started_then_queues_and_wakes_the_queue_worker() {
    let github = MockServer::start().await;
    open_pull_mock().mount(&github).await;
    let data = TempDir::new().unwrap();
    let (store, repository) = watched(&data).await;
    turn_off_automatic_scan(&store).await;
    let (app, window) = shell(&data, store.clone(), &github).await;
    start_scanning(app.handle());
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(first_review(&store).await.is_none());

    let started = call(&window, "scan_now", json!({"repositoryId": repository.id})).unwrap();

    assert_eq!(started, json!({"started": true}));
    let failed = tokio::time::timeout(Duration::from_secs(20), async {
        loop {
            match first_review(&store).await {
                Some(review) if review.state().status == ReviewStatus::Failed => break review,
                _ => tokio::time::sleep(Duration::from_millis(20)).await,
            }
        }
    })
    .await
    .expect("the queue worker runs the review the manual scan queued");
    assert_eq!(failed.state().number, 7);
    assert_eq!(
        failed.state().reason.as_deref(),
        Some("no Anthropic key is saved")
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn scan_now_refuses_an_unknown_repository_and_a_reached_limit_with_a_reason() {
    let github = MockServer::start().await;
    let data = TempDir::new().unwrap();
    let (store, repository) = watched(&data).await;
    let (_app, window) = shell(&data, store.clone(), &github).await;

    let unknown = call(&window, "scan_now", json!({"repositoryId": Uuid::new_v4()}));
    assert_eq!(unknown, Err(json!("the repository is not watched")));

    seeded(&store, &repository, ReviewStatus::Draft).await;
    let mut tx = store.begin().await.unwrap();
    store
        .save_settings(tx.as_mut(), &Settings::new("model", 1, 1).unwrap())
        .await
        .unwrap();
    tx.commit().await.unwrap();
    let limited = call(&window, "scan_now", json!({}));
    assert_eq!(
        limited,
        Err(json!("every repository has reached its daily review limit"))
    );

    let status = call(&window, "scan_status", json!({"page": 1})).unwrap();
    assert_eq!(status["scanning"], false);
}

#[tokio::test(flavor = "multi_thread")]
async fn scan_now_refusal_reasons_are_the_exact_texts_the_window_matches() {
    let github = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/repos/acme/web/pulls"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!([]))
                .set_delay(Duration::from_secs(2)),
        )
        .mount(&github)
        .await;
    let data = TempDir::new().unwrap();
    let (store, _repository) = watched(&data).await;
    let (_app, window) = shell(&data, store.clone(), &github).await;

    let started = call(&window, "scan_now", json!({}));
    let second = call(&window, "scan_now", json!({}));

    assert_eq!(started, Ok(json!({"started": true})));
    assert_eq!(second, Err(json!("a scan is already running")));
}

#[tokio::test(flavor = "multi_thread")]
async fn scan_now_token_failure_is_not_worded_like_a_refusal() {
    let github = MockServer::start().await;
    let data = TempDir::new().unwrap();
    let (store, _repository) = watched(&data).await;
    let (_app, window) = shell_with_token(&data, store, &github, false).await;

    let failed = call(&window, "scan_now", json!({})).unwrap_err();

    let reason = failed.as_str().unwrap();
    assert!(reason.contains("token"));
    for refusal in [
        "a scan is already running",
        "every repository has reached its daily review limit",
        "the repository is not watched",
    ] {
        assert!(!reason.contains(refusal));
    }
}
