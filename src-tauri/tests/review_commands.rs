use std::sync::Arc;

use chrono::Utc;
use pr_reviewer_core::adapter::github::GitHub;
use pr_reviewer_core::adapter::keychain::Keychain;
use pr_reviewer_core::adapter::sqlite::SqliteStore;
use pr_reviewer_core::domain::complexity::Complexity;
use pr_reviewer_core::domain::finding::{
    DiffSide, Finding, Location, Placement, Severity, Verdict,
};
use pr_reviewer_core::domain::provider::ProviderKind;
use pr_reviewer_core::domain::repository::Repository;
use pr_reviewer_core::domain::review::{Coverage, DraftContent, NewReview, Review, TokenUsage};
use pr_reviewer_core::domain::review_step::NewStep;
use pr_reviewer_core::platform::port::secret_store::{SecretKind, SecretStore};
use pr_reviewer_core::platform::port::step_log::StepLog;
use pr_reviewer_core::platform::port::store::{Store, Transactor};
use pr_reviewer_lib::{ReviewFlows, handler};
use secrecy::SecretString;
use serde_json::{Value, json};
use tauri::ipc::{CallbackFn, InvokeBody};
use tauri::test::{
    INVOKE_KEY, MockRuntime, get_ipc_response, mock_builder, mock_context, noop_assets,
};
use tauri::webview::InvokeRequest;
use tauri::{Manager, WebviewWindow, WebviewWindowBuilder};
use tempfile::TempDir;
use uuid::Uuid;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const HEAD: &str = "0123456789abcdef0123456789abcdef01234567";

struct Shell {
    window: WebviewWindow<MockRuntime>,
    review: Uuid,
    line: Uuid,
    rejected: Uuid,
    store: Arc<SqliteStore>,
    _data: TempDir,
}

impl Shell {
    async fn with_draft(github: &MockServer) -> Self {
        Self::with_routed_draft(github, None, 0).await
    }

    async fn with_routed_draft(
        github: &MockServer,
        route: Option<(Complexity, &str)>,
        retries: u32,
    ) -> Self {
        let data = TempDir::new().unwrap();
        let store = Arc::new(
            SqliteStore::open(&data.path().join("test.sqlite"))
                .await
                .unwrap(),
        );
        let secrets = Arc::new(Keychain::with_store(
            keyring_core::mock::Store::new().unwrap(),
        ));
        let token = ["host", "value", "under", "test"].join("-");
        secrets
            .save(SecretKind::GithubToken, &SecretString::from(token))
            .await
            .unwrap();

        let repository = Repository::watch(Uuid::new_v4(), "acme".to_owned(), "web".to_owned());
        let new = NewReview {
            id: Uuid::new_v4(),
            repository_id: repository.id,
            number: 7,
            title: "Add widgets".to_owned(),
            head_sha: HEAD.to_owned(),
            created_at: Utc::now(),
        };
        let finding = |verdict, body: &str| Finding {
            id: Uuid::new_v4(),
            review_id: new.id,
            severity: Severity::ShouldFix,
            verdict,
            location: Some(Location {
                path: "src/a.rs".to_owned(),
                line: 3,
                side: DiffSide::Right,
            }),
            placement: Placement::Line,
            scenario: Some("an empty list".to_owned()),
            body: body.to_owned(),
        };
        let findings = [
            finding(Verdict::Confirmed, "This panics."),
            finding(
                Verdict::Rejected {
                    reason: "no scenario".to_owned(),
                },
                "Dropped.",
            ),
        ];
        let mut review = Review::queued(new.clone());
        review.start().unwrap();
        if let Some((complexity, model)) = route {
            review
                .route(complexity, model.to_owned(), ProviderKind::Anthropic)
                .unwrap();
        }
        for _ in 0..retries {
            review
                .retry_later("slow".to_owned(), TokenUsage::default())
                .unwrap();
            review.start().unwrap();
        }
        review
            .complete(DraftContent {
                summary: String::new(),
                coverage: Coverage {
                    files_read: vec!["src/a.rs".to_owned()],
                    ..Coverage::default()
                },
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

        let app = mock_builder()
            .invoke_handler(handler())
            .build(mock_context(noop_assets()))
            .unwrap();
        app.manage(ReviewFlows::new(
            Arc::new(GitHub::with_base_url(&github.uri()).unwrap()),
            secrets,
            store.clone(),
            store.clone(),
            store.clone(),
        ));
        let window = WebviewWindowBuilder::new(&app, "main", Default::default())
            .build()
            .unwrap();
        Self {
            window,
            review: new.id,
            line: findings[0].id,
            rejected: findings[1].id,
            store,
            _data: data,
        }
    }

    fn call(&self, command: &str, arguments: Value) -> Result<Value, Value> {
        let request = InvokeRequest {
            cmd: command.into(),
            callback: CallbackFn(0),
            error: CallbackFn(1),
            url: "tauri://localhost".parse().unwrap(),
            body: InvokeBody::Json(arguments),
            headers: Default::default(),
            invoke_key: INVOKE_KEY.to_string(),
        };
        get_ipc_response(&self.window, request).map(|body| body.deserialize::<Value>().unwrap())
    }
}

async fn github() -> MockServer {
    let server = MockServer::start().await;
    let answers = [
        ("GET", "/user", json!({"id": 1, "login": "me"})),
        (
            "GET",
            "/repos/acme/web/pulls/7",
            json!({
                "number": 7, "title": "Add widgets", "body": null, "user": null,
                "head": {"ref": "task/1", "sha": HEAD, "repo": null},
                "base": {"ref": "main", "sha": HEAD, "repo": null},
                "draft": false,
            }),
        ),
        ("GET", "/repos/acme/web/pulls/7/reviews", json!([])),
        (
            "POST",
            "/repos/acme/web/pulls/7/reviews",
            json!({"id": 500}),
        ),
    ];
    for (verb, route, body) in answers {
        Mock::given(method(verb))
            .and(path(route))
            .respond_with(ResponseTemplate::new(200).set_body_json(body))
            .mount(&server)
            .await;
    }
    server
}

async fn requests_to(github: &MockServer) -> usize {
    github.received_requests().await.unwrap().len()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_draft_is_read_and_changed_without_reaching_github_until_it_is_posted() {
    let github = github().await;
    let shell = Shell::with_draft(&github).await;

    let reviews = shell
        .call("list_reviews", json!({"page": 1, "perPage": 5}))
        .unwrap();
    let findings = shell
        .call(
            "list_findings",
            json!({"reviewId": shell.review, "page": 2, "perPage": 1}),
        )
        .unwrap();
    let edited = shell
        .call(
            "edit_comment",
            json!({"findingId": shell.line, "body": "Ask @octocat."}),
        )
        .unwrap();

    assert_eq!(reviews["total"], json!(1));
    assert_eq!(reviews["perPage"], json!(5));
    assert_eq!(reviews["items"][0]["status"], json!("draft"));
    assert_eq!(reviews["items"][0]["repository"], json!("acme/web"));
    assert!(reviews["items"][0]["createdAt"].is_string());
    assert_eq!(reviews["items"][0]["filesRead"], json!(["src/a.rs"]));
    assert_eq!(findings["total"], json!(2));
    assert_eq!(findings["items"][0]["id"], json!(shell.rejected));
    assert_eq!(
        findings["items"][0]["rejectionReason"],
        json!("no scenario")
    );
    assert_eq!(edited["body"], json!("Ask octocat."));
    assert_eq!(edited["severity"], json!("shouldFix"));
    assert_eq!(requests_to(&github).await, 0);

    let posted = shell
        .call("post_review", json!({"reviewId": shell.review}))
        .unwrap();

    assert_eq!(posted["status"], json!("posted"));
    let sent = github.received_requests().await.unwrap();
    assert_eq!(
        sent.iter()
            .filter(|request| request.method.as_str() == "POST")
            .count(),
        1
    );
    assert_eq!(
        shell.call("remove_comment", json!({"findingId": shell.line})),
        Err(json!("only a draft can be changed"))
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_removed_comment_is_gone_from_the_list() {
    let github = github().await;
    let shell = Shell::with_draft(&github).await;

    shell
        .call("remove_comment", json!({"findingId": shell.line}))
        .unwrap();
    let findings = shell
        .call(
            "list_findings",
            json!({"reviewId": shell.review, "page": 1}),
        )
        .unwrap();

    assert_eq!(findings["total"], json!(1));
    assert_eq!(requests_to(&github).await, 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn steps_are_listed_in_order_by_page_and_say_when_the_cap_cut_them() {
    let github = github().await;
    let shell = Shell::with_draft(&github).await;
    let mut tx = shell.store.begin().await.unwrap();
    for number in 0..502 {
        shell
            .store
            .insert_step(
                &mut *tx,
                &NewStep {
                    id: Uuid::new_v4(),
                    review_id: shell.review,
                    tool: "read_file".to_owned(),
                    target: format!("src/{number}.rs"),
                    outcome: "ok".to_owned(),
                },
            )
            .await
            .unwrap();
    }
    tx.commit().await.unwrap();

    let steps = shell
        .call(
            "list_review_steps",
            json!({"reviewId": shell.review, "page": 3, "perPage": 2}),
        )
        .unwrap();

    assert_eq!(steps["total"], json!(500));
    assert_eq!(steps["truncated"], json!(true));
    assert_eq!(steps["page"], json!(3));
    assert_eq!(steps["perPage"], json!(2));
    assert_eq!(steps["items"].as_array().unwrap().len(), 2);
    assert_eq!(steps["items"][0]["position"], json!(5));
    assert_eq!(steps["items"][0]["target"], json!("src/4.rs"));
    assert_eq!(steps["items"][1]["outcome"], json!("ok"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_review_with_no_steps_is_an_empty_untruncated_page_and_an_unknown_review_is_refused() {
    let github = github().await;
    let shell = Shell::with_draft(&github).await;

    let steps = shell
        .call(
            "list_review_steps",
            json!({"reviewId": shell.review, "page": 1}),
        )
        .unwrap();

    assert_eq!(steps["total"], json!(0));
    assert_eq!(steps["truncated"], json!(false));
    assert_eq!(steps["items"], json!([]));
    assert_eq!(
        shell.call(
            "list_review_steps",
            json!({"reviewId": Uuid::new_v4(), "page": 1})
        ),
        Err(json!("there is no such review"))
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn the_review_list_can_be_filtered_by_status() {
    let github = github().await;
    let shell = Shell::with_draft(&github).await;

    let drafts = shell
        .call("list_reviews", json!({"page": 1, "status": "draft"}))
        .unwrap();
    let posted = shell
        .call("list_reviews", json!({"page": 1, "status": "posted"}))
        .unwrap();

    assert_eq!(drafts["total"], json!(1));
    assert_eq!(posted["total"], json!(0));
    assert_eq!(posted["items"], json!([]));
}

#[tokio::test(flavor = "multi_thread")]
async fn the_review_list_carries_the_level_and_model_a_review_ran_on() {
    let github = github().await;
    let cases = [
        ("routed", Some((Complexity::High, "big-model")), 0),
        ("unrouted", None, 0),
        (
            "routed after retry",
            Some((Complexity::Low, "small-model")),
            1,
        ),
        (
            "blank model fallback",
            Some((Complexity::High, "claude-sonnet-5-5")),
            0,
        ),
    ];
    let expected = [
        (json!("high"), json!("big-model")),
        (json!(null), json!(null)),
        (json!("low"), json!("small-model")),
        (json!("high"), json!("claude-sonnet-5-5")),
    ];
    for ((name, route, retries), (complexity, model)) in cases.into_iter().zip(expected) {
        let shell = Shell::with_routed_draft(&github, route, retries).await;
        let arguments = json!({"page": 1, "perPage": 5});

        let reviews = shell.call("list_reviews", arguments.clone()).unwrap();

        let item = &reviews["items"][0];
        assert_eq!(item["complexity"], complexity, "{name}");
        assert_eq!(item["routedModel"], model, "{name}");
        assert_eq!(item.get("routedProvider"), None);
        if let Ok(directory) = std::env::var("E2E_EVIDENCE_DIR") {
            let line = format!(
                "list_reviews {arguments} => Ok(status={}, complexity={}, routedModel={})",
                item["status"], item["complexity"], item["routedModel"]
            );
            std::fs::write(format!("{directory}/list_reviews ok {name}.txt"), line).unwrap();
        }
    }
}
