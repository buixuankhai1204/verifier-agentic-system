use std::path::Path;
use std::sync::Arc;

use anthropic::ErrorType;
use anthropic::transport::mock::MockHttpClient;
use pr_reviewer_core::adapter::anthropic::AnthropicProvider;
use pr_reviewer_core::adapter::gemini::GeminiProvider;
use pr_reviewer_core::adapter::github::GitHub;
use pr_reviewer_core::adapter::keychain::Keychain;
use pr_reviewer_core::adapter::openai::OpenAiProvider;
use pr_reviewer_core::adapter::sqlite::SqliteStore;
use pr_reviewer_core::platform::port::ai_providers::AiProviderSet;
use pr_reviewer_lib::{SettingsFlows, handler, open_flows};
use serde_json::{Value, json};
use tauri::ipc::{CallbackFn, InvokeBody};
use tauri::test::{
    INVOKE_KEY, MockRuntime, get_ipc_response, mock_builder, mock_context, noop_assets,
};
use tauri::webview::InvokeRequest;
use tauri::{Manager, WebviewWindow, WebviewWindowBuilder};
use tempfile::TempDir;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

struct Shell {
    window: WebviewWindow<MockRuntime>,
    ai: MockHttpClient,
    data: TempDir,
    responses: Vec<String>,
    wake: Arc<tokio::sync::Notify>,
}

impl Shell {
    async fn start(github: &MockServer) -> Self {
        Self::start_with(
            github,
            &MockServer::start().await,
            &MockServer::start().await,
        )
        .await
    }

    async fn start_with(github: &MockServer, openai: &MockServer, gemini: &MockServer) -> Self {
        let data = TempDir::new().unwrap();
        let ai = MockHttpClient::new();
        let store = Arc::new(
            SqliteStore::open(&data.path().join("test.sqlite"))
                .await
                .unwrap(),
        );
        let secrets = Keychain::with_store(keyring_core::mock::Store::new().unwrap());
        let wake = Arc::new(tokio::sync::Notify::new());
        let app = mock_builder()
            .invoke_handler(handler())
            .build(mock_context(noop_assets()))
            .unwrap();
        app.manage(SettingsFlows::new(
            Arc::new(AiProviderSet::new(
                Arc::new(AnthropicProvider::with_http_client(ai.clone())),
                Arc::new(OpenAiProvider::with_base_url(&openai.uri()).unwrap()),
                Arc::new(GeminiProvider::with_base_url(&gemini.uri()).unwrap()),
            )),
            Arc::new(GitHub::with_base_url(&github.uri()).unwrap()),
            Arc::new(secrets),
            store.clone(),
            store,
            wake.clone(),
        ));
        let window = WebviewWindowBuilder::new(&app, "main", Default::default())
            .build()
            .unwrap();
        Self {
            window,
            ai,
            data,
            responses: Vec::new(),
            wake,
        }
    }

    fn call(&mut self, command: &str, arguments: Value) -> Result<Value, Value> {
        let request = InvokeRequest {
            cmd: command.into(),
            callback: CallbackFn(0),
            error: CallbackFn(1),
            url: "tauri://localhost".parse().unwrap(),
            body: InvokeBody::Json(arguments),
            headers: Default::default(),
            invoke_key: INVOKE_KEY.to_string(),
        };
        let response = get_ipc_response(&self.window, request)
            .map(|body| body.deserialize::<Value>().unwrap());
        self.responses.push(format!("{response:?}"));
        response
    }
}

async fn github_answering(status: u16) -> MockServer {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/user"))
        .respond_with(
            ResponseTemplate::new(status).set_body_json(json!({"id": 1, "login": "octo"})),
        )
        .mount(&server)
        .await;
    server
}

fn accept_key(ai: &MockHttpClient) {
    ai.push_json(200, json!({"data": [], "has_more": false}).to_string());
}

fn files_holding(directory: &Path, text: &str) -> Vec<String> {
    std::fs::read_dir(directory)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|file| {
            std::fs::read(file)
                .unwrap()
                .windows(text.len())
                .any(|window| window == text.as_bytes())
        })
        .map(|file| file.display().to_string())
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn saved_tokens_reach_only_the_keychain() {
    let github = github_answering(200).await;
    let mut shell = Shell::start(&github).await;
    accept_key(&shell.ai);
    let ai_key = ["ai", "value", "under", "test"].join("-");
    let github_token = ["host", "value", "under", "test"].join("-");

    shell
        .call("save_token", json!({"kind": "aiKey", "token": ai_key}))
        .unwrap();
    shell
        .call(
            "save_token",
            json!({"kind": "githubToken", "token": github_token}),
        )
        .unwrap();
    let saved = shell.call("saved_tokens", json!({})).unwrap();
    shell
        .call("add_repository", json!({"owner": "acme", "name": "web"}))
        .unwrap();
    shell.call("list_repositories", json!({"page": 1})).unwrap();
    shell.call("preferences", json!({})).unwrap();

    assert_eq!(
        saved,
        json!({"aiKey": true, "aiKeys": {"anthropic": true, "openai": false, "gemini": false}, "githubToken": true})
    );
    for secret in [&ai_key, &github_token] {
        assert!(shell.responses.iter().all(|reply| !reply.contains(secret)));
        assert_eq!(
            files_holding(shell.data.path(), secret),
            Vec::<String>::new()
        );
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn rejected_tokens_are_reported_and_not_kept() {
    let github = github_answering(401).await;
    let mut shell = Shell::start(&github).await;
    shell
        .ai
        .push_api_error(401, ErrorType::Authentication, "invalid x-api-key");

    let ai = shell.call("save_token", json!({"kind": "aiKey", "token": "nope"}));
    let host = shell.call(
        "save_token",
        json!({"kind": "githubToken", "token": "nope"}),
    );
    let saved = shell.call("saved_tokens", json!({})).unwrap();

    assert_eq!(ai, Err(json!("the AI provider rejected the key")));
    assert_eq!(host, Err(json!("GitHub rejected the token")));
    assert_eq!(
        saved,
        json!({"aiKey": false, "aiKeys": {"anthropic": false, "openai": false, "gemini": false}, "githubToken": false})
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_deleted_token_is_no_longer_reported_saved() {
    let github = github_answering(200).await;
    let mut shell = Shell::start(&github).await;
    let token = json!({"kind": "githubToken", "token": "fine"});
    shell.call("save_token", token).unwrap();

    shell
        .call("delete_token", json!({"kind": "githubToken"}))
        .unwrap();
    let saved = shell.call("saved_tokens", json!({})).unwrap();

    assert_eq!(saved["githubToken"], json!(false));
}

#[tokio::test(flavor = "multi_thread")]
async fn preferences_and_repository_changes_are_read_back() {
    let github = github_answering(200).await;
    let mut shell = Shell::start(&github).await;
    let added = shell
        .call("add_repository", json!({"owner": "acme", "name": "web"}))
        .unwrap();

    shell
        .call(
            "update_repository",
            json!({"id": added["id"], "branchPattern": "fix/*", "autoPost": true}),
        )
        .unwrap();
    shell
        .call(
            "save_preferences",
            json!({"model": "m-2", "tokenBudget": 10, "dailyReviewLimit": 3}),
        )
        .unwrap();
    let listed = shell
        .call("list_repositories", json!({"page": 1, "perPage": 5}))
        .unwrap();
    let preferences = shell.call("preferences", json!({})).unwrap();
    let again = shell.call("add_repository", json!({"owner": "Acme", "name": "WEB"}));

    assert_eq!(listed["items"][0]["branchPattern"], json!("fix/*"));
    assert_eq!(listed["items"][0]["autoPost"], json!(true));
    assert_eq!(
        (listed["total"].clone(), listed["perPage"].clone()),
        (json!(1), json!(5))
    );
    assert_eq!(
        preferences,
        json!({
            "provider": "anthropic", "model": "m-2", "tokenBudget": 10, "dailyReviewLimit": 3,
            "scanIntervalMinutes": 5, "autoScan": true, "smartRouting": false,
            "modelLow": "", "modelHigh": ""
        })
    );
    assert_eq!(again, Err(json!("this repository is already watched")));
}

#[tokio::test]
async fn the_real_adapters_compose_in_a_directory_that_does_not_exist_yet() {
    let data = TempDir::new().unwrap();
    let directory = data.path().join("first").join("run");

    let composed = open_flows(&directory).await;

    assert!(composed.is_ok(), "{:?}", composed.err());
    assert!(directory.join("pr-reviewer.sqlite").exists());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_key_is_checked_only_with_its_provider_and_kept_under_that_provider() {
    let github = github_answering(200).await;
    let openai = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/v1/models"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"data": []})))
        .expect(1)
        .mount(&openai)
        .await;
    let mut shell = Shell::start_with(&github, &openai, &MockServer::start().await).await;
    let key = ["openai", "value", "under", "test"].join("-");

    shell
        .call(
            "save_token",
            json!({"kind": "aiKey", "provider": "openai", "token": key}),
        )
        .unwrap();
    let saved = shell.call("saved_tokens", json!({})).unwrap();
    let providers = shell.call("ai_providers", json!({})).unwrap();

    assert_eq!(
        saved["aiKeys"],
        json!({"anthropic": false, "openai": true, "gemini": false})
    );
    assert_eq!(saved["aiKey"], json!(false));
    let flags: Vec<_> = providers
        .as_array()
        .unwrap()
        .iter()
        .map(|p| (p["id"].clone(), p["keySaved"].clone()))
        .collect();
    assert_eq!(
        flags,
        vec![
            (json!("anthropic"), json!(false)),
            (json!("openai"), json!(true)),
            (json!("gemini"), json!(false))
        ]
    );
    assert_eq!(providers[1]["name"], json!("OpenAI"));
    assert_eq!(providers[1]["defaultModel"], json!("gpt-5"));
    assert!(shell.responses.iter().all(|reply| !reply.contains(&key)));
    assert_eq!(files_holding(shell.data.path(), &key), Vec::<String>::new());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_rejected_provider_key_is_refused_with_the_reason_and_not_kept() {
    let github = github_answering(200).await;
    let gemini = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(403))
        .mount(&gemini)
        .await;
    let mut shell = Shell::start_with(&github, &MockServer::start().await, &gemini).await;
    let key = ["gemini", "value", "under", "test"].join("-");

    let rejected = shell.call(
        "save_token",
        json!({"kind": "aiKey", "provider": "gemini", "token": key}),
    );
    let saved = shell.call("saved_tokens", json!({})).unwrap();

    assert_eq!(rejected, Err(json!("the AI provider rejected the key")));
    assert_eq!(
        saved["aiKeys"],
        json!({"anthropic": false, "openai": false, "gemini": false})
    );
    assert!(shell.responses.iter().all(|reply| !reply.contains(&key)));
}

#[tokio::test(flavor = "multi_thread")]
async fn deleting_one_providers_key_leaves_the_other_providers_keys() {
    let github = github_answering(200).await;
    let accepting = || async {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .respond_with(
                ResponseTemplate::new(200).set_body_json(json!({"data": [], "models": []})),
            )
            .mount(&server)
            .await;
        server
    };
    let (openai, gemini) = (accepting().await, accepting().await);
    let mut shell = Shell::start_with(&github, &openai, &gemini).await;
    for provider in ["openai", "gemini"] {
        shell
            .call(
                "save_token",
                json!({"kind": "aiKey", "provider": provider, "token": "fine"}),
            )
            .unwrap();
    }

    shell
        .call(
            "delete_token",
            json!({"kind": "aiKey", "provider": "gemini"}),
        )
        .unwrap();
    let saved = shell.call("saved_tokens", json!({})).unwrap();

    assert_eq!(
        saved["aiKeys"],
        json!({"anthropic": false, "openai": true, "gemini": false})
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn preferences_carry_the_provider_and_an_unknown_one_changes_nothing() {
    let github = github_answering(200).await;
    let mut shell = Shell::start(&github).await;

    let saved = shell
        .call(
            "save_preferences",
            json!({"provider": "gemini", "model": "gemini-2.5-pro", "tokenBudget": 10, "dailyReviewLimit": 3}),
        )
        .unwrap();
    let unknown = shell.call(
        "save_preferences",
        json!({"provider": "mystery", "model": "m", "tokenBudget": 10, "dailyReviewLimit": 3}),
    );
    let unknown_key = shell.call(
        "save_token",
        json!({"kind": "aiKey", "provider": "mystery", "token": "k"}),
    );
    let read = shell.call("preferences", json!({})).unwrap();

    assert_eq!(saved["provider"], json!("gemini"));
    assert_eq!(read["provider"], json!("gemini"));
    assert!(unknown.is_err());
    assert!(unknown_key.is_err());
}

#[tokio::test(flavor = "multi_thread")]
async fn scan_and_routing_preferences_round_trip_and_wake_the_scanner() {
    let github = github_answering(200).await;
    let mut shell = Shell::start(&github).await;

    let saved = shell
        .call(
            "save_preferences",
            json!({
                "model": "mid", "tokenBudget": 10, "dailyReviewLimit": 3,
                "scanIntervalMinutes": 30, "autoScan": false, "smartRouting": true,
                "modelLow": "small", "modelHigh": "large"
            }),
        )
        .unwrap();
    let read = shell.call("preferences", json!({})).unwrap();
    let kept = shell
        .call(
            "save_preferences",
            json!({"model": "mid", "tokenBudget": 11, "dailyReviewLimit": 3}),
        )
        .unwrap();

    let expected = json!({
        "provider": "anthropic", "model": "mid", "tokenBudget": 10, "dailyReviewLimit": 3,
        "scanIntervalMinutes": 30, "autoScan": false, "smartRouting": true,
        "modelLow": "small", "modelHigh": "large"
    });
    assert_eq!(saved, expected);
    assert_eq!(read, expected);
    assert_eq!(kept["scanIntervalMinutes"], json!(30));
    assert_eq!(kept["modelHigh"], json!("large"));
    tokio::time::timeout(std::time::Duration::from_secs(1), shell.wake.notified())
        .await
        .expect("a valid save wakes the scanner");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_refused_preference_changes_nothing_and_does_not_wake_the_scanner() {
    let github = github_answering(200).await;
    let mut shell = Shell::start(&github).await;
    let before = shell.call("preferences", json!({})).unwrap();
    let base = json!({"model": "mid", "tokenBudget": 10, "dailyReviewLimit": 3});

    let refusals: Vec<_> = [
        json!({"scanIntervalMinutes": 0}),
        json!({"scanIntervalMinutes": 1441}),
        json!({"smartRouting": true, "modelLow": "small", "modelHigh": " "}),
        json!({"smartRouting": true}),
    ]
    .into_iter()
    .map(|extra| {
        let mut arguments = base.clone();
        arguments
            .as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        shell.call("save_preferences", arguments)
    })
    .collect();
    let after = shell.call("preferences", json!({})).unwrap();
    let blank_models_with_routing_off = shell
        .call(
            "save_preferences",
            json!({"model": "mid", "tokenBudget": 10, "dailyReviewLimit": 3, "smartRouting": false, "modelLow": "", "modelHigh": ""}),
        )
        .unwrap();

    assert_eq!(
        refusals[0],
        Err(json!(
            "the scan interval must be between 1 and 1440 minutes"
        ))
    );
    assert_eq!(refusals[1], refusals[0]);
    assert!(refusals[2].is_err() && refusals[3].is_err());
    assert_eq!(before, after);
    assert_eq!(blank_models_with_routing_off["smartRouting"], json!(false));
    assert!(
        tokio::time::timeout(std::time::Duration::from_millis(100), shell.wake.notified())
            .await
            .is_ok(),
        "only the final valid save left a permit"
    );
    assert!(
        tokio::time::timeout(std::time::Duration::from_millis(100), shell.wake.notified())
            .await
            .is_err(),
        "the refused saves woke nothing"
    );
}
