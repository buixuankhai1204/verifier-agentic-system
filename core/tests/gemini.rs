use std::time::Duration;

use pr_reviewer_core::adapter::gemini::GeminiProvider;
use pr_reviewer_core::platform::port::ai_provider::{
    AiError, AiProvider, KeyCheck, Message, Prompt, Reply, StopReason, ToolCall, ToolResult,
    ToolSpec,
};
use secrecy::SecretString;
use serde_json::{Value, json};
use wiremock::matchers::{header, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const FAKE_KEY: &str = "not-a-real-key";
const GENERATE: &str = "/v1beta/models/gemini-2.5-pro:generateContent";

fn key() -> SecretString {
    SecretString::from(FAKE_KEY)
}

fn provider(server: &MockServer) -> GeminiProvider {
    GeminiProvider::with_base_url(&server.uri())
        .unwrap()
        .with_backoff(Duration::from_millis(1))
}

fn prompt() -> Prompt {
    Prompt {
        model: "gemini-2.5-pro".to_owned(),
        system: "review rules".to_owned(),
        tools: vec![ToolSpec {
            name: "read_file".to_owned(),
            description: "Reads a file".to_owned(),
            input_schema: json!({
                "type": "object",
                "properties": { "path": { "type": "string" } },
                "required": ["path"],
            }),
        }],
        output_schema: Some(json!({ "type": "object", "additionalProperties": false })),
    }
}

fn history() -> Vec<Message> {
    vec![Message::User("hunt".to_owned())]
}

fn candidate(parts: Value, finish_reason: &str) -> Value {
    json!({
        "modelVersion": "gemini-2.5-pro-001",
        "candidates": [{
            "content": { "role": "model", "parts": parts },
            "finishReason": finish_reason,
        }],
        "usageMetadata": { "promptTokenCount": 10, "candidatesTokenCount": 2 },
    })
}

fn answer(text: &str) -> Value {
    candidate(json!([{ "text": text }]), "STOP")
}

fn function_calls() -> Value {
    candidate(
        json!([
            { "functionCall": { "name": "read_file", "args": { "path": "one.rs" } } },
            { "functionCall": { "name": "read_file", "args": { "path": "two.rs" } } },
        ]),
        "STOP",
    )
}

fn error_body(status: &str, message: &str) -> Value {
    json!({ "error": { "code": 0, "message": message, "status": status } })
}

async fn serve(server: &MockServer, status: u16, body: Value) {
    Mock::given(method("POST"))
        .and(path(GENERATE))
        .respond_with(ResponseTemplate::new(status).set_body_json(body))
        .mount(server)
        .await;
}

async fn reply(server: &MockServer) -> Result<Reply, AiError> {
    provider(server)
        .reply(&key(), &prompt(), &history())
        .await
        .map_err(|failure| failure.error)
}

async fn bodies(server: &MockServer) -> Vec<Value> {
    server
        .received_requests()
        .await
        .unwrap()
        .iter()
        .map(|request| serde_json::from_slice(&request.body).unwrap())
        .collect()
}

#[tokio::test]
async fn the_key_travels_only_in_the_header_never_in_the_url_or_body() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(GENERATE))
        .and(header("x-goog-api-key", FAKE_KEY))
        .respond_with(ResponseTemplate::new(200).set_body_json(function_calls()))
        .mount(&server)
        .await;

    reply(&server).await.unwrap();

    let requests = server.received_requests().await.unwrap();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].url.query(), None);
    assert!(!requests[0].url.as_str().contains(FAKE_KEY));
    assert!(!String::from_utf8_lossy(&requests[0].body).contains(FAKE_KEY));
}

#[tokio::test]
async fn a_scripted_tool_loop_round_trips_calls_results_and_the_structured_output() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(200).set_body_json(function_calls()))
        .up_to_n_times(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(200).set_body_json(answer("done reading")))
        .up_to_n_times(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(answer("{\"findings\":[],\"summary\":\"ok\"}")),
        )
        .mount(&server)
        .await;
    let provider = provider(&server);

    let first = provider.reply(&key(), &prompt(), &history()).await.unwrap();
    assert_eq!(first.stop, StopReason::ToolUse);
    assert_eq!(first.tool_calls.len(), 2);
    assert_eq!(
        first.tool_calls[1],
        ToolCall {
            id: "1".to_owned(),
            name: "read_file".to_owned(),
            input: json!({ "path": "two.rs" }),
        }
    );

    let mut history = history();
    history.push(Message::Assistant(first.turn));
    history.push(Message::ToolResults(vec![
        ToolResult {
            call_id: "0".to_owned(),
            content: "code".to_owned(),
            is_error: false,
        },
        ToolResult {
            call_id: "1".to_owned(),
            content: String::new(),
            is_error: true,
        },
    ]));
    let last = provider.reply(&key(), &prompt(), &history).await.unwrap();

    assert_eq!(last.stop, StopReason::EndTurn);
    let output: Value = serde_json::from_str(&last.text).unwrap();
    assert_eq!(output["summary"], "ok");
    assert_eq!(last.usage.input_tokens, 20);
    assert_eq!(last.usage.output_tokens, 4);

    let sent = bodies(&server).await;
    assert_eq!(sent.len(), 3);
    assert_eq!(
        sent[0]["systemInstruction"]["parts"][0]["text"],
        "review rules"
    );
    assert_eq!(
        sent[0]["tools"][0]["functionDeclarations"][0]["name"],
        "read_file"
    );
    assert!(sent[0].get("generationConfig").is_none());
    let responses = &sent[1]["contents"][2]["parts"];
    assert_eq!(sent[1]["contents"][2]["role"], "user");
    assert_eq!(
        responses[0]["functionResponse"],
        json!({ "name": "read_file", "response": { "output": "code" } })
    );
    assert_eq!(
        responses[1]["functionResponse"],
        json!({ "name": "read_file", "response": { "error": "(no output)" } })
    );
    assert_eq!(
        sent[1]["contents"][1]["parts"][0]["functionCall"]["name"],
        "read_file"
    );
    assert!(sent[2].get("tools").is_none());
    assert_eq!(
        sent[2]["generationConfig"]["responseMimeType"],
        "application/json"
    );
    assert_eq!(
        sent[2]["generationConfig"]["responseJsonSchema"],
        json!({ "type": "object", "additionalProperties": false })
    );
    let final_contents = sent[2]["contents"].as_array().unwrap();
    assert_eq!(final_contents.last().unwrap()["role"], "user");
    assert_eq!(final_contents[final_contents.len() - 2]["role"], "model");
}

#[tokio::test]
async fn a_prompt_without_tools_asks_for_the_structured_output_in_one_call() {
    let server = MockServer::start().await;
    serve(&server, 200, answer("{}")).await;
    let mut prompt = prompt();
    prompt.tools.clear();

    let reply = provider(&server)
        .reply(&key(), &prompt, &history())
        .await
        .unwrap();

    assert_eq!(reply.stop, StopReason::EndTurn);
    let sent = bodies(&server).await;
    assert_eq!(sent.len(), 1);
    assert!(sent[0].get("tools").is_none());
    assert_eq!(
        sent[0]["generationConfig"]["responseMimeType"],
        "application/json"
    );
}

#[tokio::test]
async fn finish_reasons_map_to_stop_reasons() {
    let cases = [
        ("STOP", StopReason::EndTurn),
        ("MAX_TOKENS", StopReason::CutOff),
        ("SAFETY", StopReason::Refusal(Some("x".to_owned()))),
        ("RECITATION", StopReason::Refusal(Some("x".to_owned()))),
        ("OTHER", StopReason::Other("OTHER".to_owned())),
    ];
    for (finish_reason, expected) in cases {
        let server = MockServer::start().await;
        serve(
            &server,
            200,
            candidate(json!([{ "text": "x" }]), finish_reason),
        )
        .await;
        let mut prompt = prompt();
        prompt.output_schema = None;

        let reply = provider(&server)
            .reply(&key(), &prompt, &history())
            .await
            .unwrap();

        assert_eq!(reply.stop, expected, "{finish_reason}");
    }
}

#[tokio::test]
async fn a_prompt_blocked_by_safety_is_a_refusal() {
    let server = MockServer::start().await;
    serve(
        &server,
        200,
        json!({ "promptFeedback": { "blockReason": "SAFETY" }, "usageMetadata": {} }),
    )
    .await;

    let reply = reply(&server).await.unwrap();

    assert!(matches!(reply.stop, StopReason::Refusal(Some(text)) if text.contains("SAFETY")));
}

#[tokio::test]
async fn a_safety_block_or_cut_off_on_the_final_call_keeps_the_first_calls_usage() {
    for (finish_reason, expected) in [
        ("MAX_TOKENS", StopReason::CutOff),
        ("SAFETY", StopReason::Refusal(Some("SAFETY".to_owned()))),
    ] {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .respond_with(ResponseTemplate::new(200).set_body_json(answer("done")))
            .up_to_n_times(1)
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "candidates": [{ "finishReason": finish_reason }],
                "usageMetadata": { "promptTokenCount": 5, "candidatesTokenCount": 1 },
            })))
            .mount(&server)
            .await;

        let reply = reply(&server).await.unwrap();

        assert_eq!(reply.stop, expected, "{finish_reason}");
        assert_eq!(reply.usage.input_tokens, 15);
    }
}

#[tokio::test]
async fn failures_on_the_final_call_map_like_failures_on_the_first() {
    let cases = [
        (403, "PERMISSION_DENIED", AiError::Rejected),
        (
            429,
            "RESOURCE_EXHAUSTED",
            AiError::RateLimited { retry_after: None },
        ),
    ];
    for (status, label, expected) in cases {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .respond_with(ResponseTemplate::new(200).set_body_json(answer("done")))
            .up_to_n_times(1)
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .respond_with(ResponseTemplate::new(status).set_body_json(error_body(label, "no")))
            .mount(&server)
            .await;

        let failure = provider(&server)
            .reply(&key(), &prompt(), &history())
            .await
            .unwrap_err();

        assert_eq!(failure.error, expected, "{label}");
        assert_eq!(failure.usage.input_tokens, 10);
    }
}

#[tokio::test]
async fn a_server_error_on_the_final_call_is_retried_then_reported() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(200).set_body_json(answer("done")))
        .up_to_n_times(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(503).set_body_json(error_body("UNAVAILABLE", "busy")))
        .mount(&server)
        .await;

    let error = reply(&server).await.unwrap_err();

    assert!(matches!(error, AiError::Unavailable(_)), "{error:?}");
    assert_eq!(server.received_requests().await.unwrap().len(), 4);
}

#[tokio::test]
async fn a_denied_or_invalid_key_is_rejected_and_not_retried() {
    let cases = [
        (403, error_body("PERMISSION_DENIED", "denied")),
        (401, error_body("UNAUTHENTICATED", "no")),
        (
            400,
            json!({ "error": { "status": "INVALID_ARGUMENT", "message": "API key not valid",
                "details": [{ "reason": "API_KEY_INVALID" }] } }),
        ),
    ];
    for (status, body) in cases {
        let server = MockServer::start().await;
        serve(&server, status, body).await;

        assert_eq!(reply(&server).await.unwrap_err(), AiError::Rejected);
        assert_eq!(server.received_requests().await.unwrap().len(), 1);
    }
}

#[tokio::test]
async fn a_bad_request_is_not_retried() {
    let server = MockServer::start().await;
    serve(&server, 400, error_body("INVALID_ARGUMENT", "bad schema")).await;

    let error = reply(&server).await.unwrap_err();

    assert!(matches!(error, AiError::InvalidRequest(text) if text.contains("bad schema")));
    assert_eq!(server.received_requests().await.unwrap().len(), 1);
}

#[tokio::test]
async fn resource_exhausted_and_server_errors_are_retried_a_capped_number_of_times() {
    for (status, label) in [
        (429, "RESOURCE_EXHAUSTED"),
        (500, "INTERNAL"),
        (503, "UNAVAILABLE"),
    ] {
        let server = MockServer::start().await;
        serve(&server, status, error_body(label, "slow")).await;

        let error = reply(&server).await.unwrap_err();

        assert!(error.is_transient(), "{status}: {error:?}");
        assert_eq!(
            server.received_requests().await.unwrap().len(),
            3,
            "{status}"
        );
    }
}

#[tokio::test]
async fn resource_exhausted_behind_another_status_is_still_a_rate_limit() {
    let server = MockServer::start().await;
    serve(&server, 400, error_body("RESOURCE_EXHAUSTED", "quota")).await;

    assert!(matches!(
        reply(&server).await.unwrap_err(),
        AiError::RateLimited { .. }
    ));
}

#[tokio::test]
async fn a_rate_limit_reports_the_retry_after_header() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(
            ResponseTemplate::new(429)
                .insert_header("retry-after", "0")
                .set_body_json(error_body("RESOURCE_EXHAUSTED", "slow")),
        )
        .mount(&server)
        .await;

    let error = reply(&server).await.unwrap_err();

    assert_eq!(
        error,
        AiError::RateLimited {
            retry_after: Some(Duration::ZERO)
        }
    );
}

#[tokio::test]
async fn a_retry_that_succeeds_returns_the_reply() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(503).set_body_json(error_body("UNAVAILABLE", "x")))
        .up_to_n_times(2)
        .mount(&server)
        .await;
    serve(&server, 200, function_calls()).await;

    let reply = reply(&server).await.unwrap();

    assert_eq!(reply.stop, StopReason::ToolUse);
    assert_eq!(server.received_requests().await.unwrap().len(), 3);
}

#[tokio::test]
async fn an_unreachable_host_is_a_network_error() {
    let provider = GeminiProvider::with_base_url("http://127.0.0.1:1")
        .unwrap()
        .with_backoff(Duration::from_millis(1));

    let error = provider
        .reply(&key(), &prompt(), &history())
        .await
        .unwrap_err()
        .error;

    assert!(matches!(error, AiError::Network(_)), "{error:?}");
    assert!(!format!("{error:?}").contains("127.0.0.1:1/"));
}

#[tokio::test]
async fn a_reply_that_is_not_a_generation_is_an_unexpected_response() {
    let server = MockServer::start().await;
    serve(&server, 200, json!({ "unrelated": true })).await;

    assert!(matches!(
        reply(&server).await.unwrap_err(),
        AiError::UnexpectedResponse(_)
    ));
}

#[tokio::test]
async fn redirects_are_refused_and_never_followed() {
    let elsewhere = MockServer::start().await;
    serve(&elsewhere, 200, answer("stolen")).await;
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(307).insert_header(
            "location",
            format!("{}{GENERATE}", elsewhere.uri()).as_str(),
        ))
        .mount(&server)
        .await;

    let error = reply(&server).await.unwrap_err();

    assert!(matches!(error, AiError::UnexpectedResponse(_)), "{error:?}");
    assert!(elsewhere.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn an_error_body_that_echoes_the_key_does_not_leak_it() {
    let server = MockServer::start().await;
    serve(
        &server,
        400,
        error_body("INVALID_ARGUMENT", &format!("bad key {FAKE_KEY} given")),
    )
    .await;

    let error = reply(&server).await.unwrap_err();

    let text = format!("{error} {error:?}");
    assert!(!text.contains(FAKE_KEY), "{text}");
    assert!(text.contains("[redacted]"), "{text}");
}

#[tokio::test]
async fn check_key_lists_models_and_reports_accepted_or_the_rejection() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/v1beta/models"))
        .and(header("x-goog-api-key", FAKE_KEY))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "models": [] })))
        .mount(&server)
        .await;
    assert_eq!(
        provider(&server).check_key(&key()).await.unwrap(),
        KeyCheck::Accepted
    );

    let rejecting = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(
            ResponseTemplate::new(403).set_body_json(error_body("PERMISSION_DENIED", "no")),
        )
        .mount(&rejecting)
        .await;
    assert_eq!(
        provider(&rejecting).check_key(&key()).await.unwrap(),
        KeyCheck::Rejected(AiError::Rejected.to_string())
    );

    let failing = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(500))
        .mount(&failing)
        .await;
    assert!(matches!(
        provider(&failing).check_key(&key()).await,
        Err(AiError::Unavailable(_))
    ));
}

#[tokio::test]
async fn an_empty_key_is_rejected_without_a_request() {
    let server = MockServer::start().await;

    let error = provider(&server)
        .reply(&SecretString::from("  "), &prompt(), &history())
        .await
        .unwrap_err()
        .error;

    assert_eq!(error, AiError::Rejected);
    assert!(server.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn a_model_name_that_could_change_the_path_is_refused_without_a_request() {
    let server = MockServer::start().await;
    let mut prompt = prompt();
    prompt.model = "../../v1/other:x".to_owned();

    let error = provider(&server)
        .reply(&key(), &prompt, &history())
        .await
        .unwrap_err()
        .error;

    assert!(matches!(error, AiError::InvalidRequest(_)), "{error:?}");
    assert!(server.received_requests().await.unwrap().is_empty());
}

#[test]
fn the_production_provider_targets_the_fixed_google_host() {
    let provider = GeminiProvider::new().unwrap();

    assert_eq!(
        provider.base_url(),
        "https://generativelanguage.googleapis.com/"
    );
}

#[tokio::test]
async fn a_base_url_with_a_path_prefix_keeps_the_prefix() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(format!("/proxy{GENERATE}")))
        .respond_with(ResponseTemplate::new(200).set_body_json(function_calls()))
        .mount(&server)
        .await;
    let provider = GeminiProvider::with_base_url(&format!("{}/proxy", server.uri())).unwrap();

    let reply = provider.reply(&key(), &prompt(), &history()).await.unwrap();

    assert_eq!(reply.stop, StopReason::ToolUse);
}

#[tokio::test]
async fn a_function_call_id_from_the_api_is_echoed_in_the_function_response() {
    let server = MockServer::start().await;
    serve(
        &server,
        200,
        candidate(
            json!([{ "functionCall": { "id": "call-9", "name": "read_file", "args": {} } }]),
            "STOP",
        ),
    )
    .await;
    let provider = provider(&server);
    let first = provider.reply(&key(), &prompt(), &history()).await.unwrap();
    assert_eq!(first.tool_calls[0].id, "call-9");
    let mut history = history();
    history.push(Message::Assistant(first.turn));
    history.push(Message::ToolResults(vec![ToolResult {
        call_id: "call-9".to_owned(),
        content: "code".to_owned(),
        is_error: false,
    }]));

    provider.reply(&key(), &prompt(), &history).await.unwrap();

    let sent = bodies(&server).await;
    assert_eq!(
        sent[1]["contents"][2]["parts"][0]["functionResponse"],
        json!({ "id": "call-9", "name": "read_file", "response": { "output": "code" } })
    );
}

#[tokio::test]
async fn a_transport_failure_on_the_final_call_is_a_network_error_with_the_first_calls_usage() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let body = answer("done").to_string();
    std::thread::spawn(move || {
        use std::io::{Read, Write};
        let (mut stream, _) = listener.accept().unwrap();
        let mut buffer = [0u8; 65536];
        let mut received = Vec::new();
        loop {
            let read = stream.read(&mut buffer).unwrap();
            received.extend_from_slice(&buffer[..read]);
            if read == 0
                || received.windows(4).any(|w| w == b"\r\n\r\n") && received.ends_with(b"}")
            {
                break;
            }
        }
        let response = format!(
            "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
            body.len()
        );
        stream.write_all(response.as_bytes()).unwrap();
    });
    let provider = GeminiProvider::with_base_url(&format!("http://{address}"))
        .unwrap()
        .with_backoff(Duration::from_millis(1));

    let failure = provider
        .reply(&key(), &prompt(), &history())
        .await
        .unwrap_err();

    assert!(
        matches!(failure.error, AiError::Network(_)),
        "{:?}",
        failure.error
    );
    assert_eq!(failure.usage.input_tokens, 10);
    assert_eq!(failure.usage.output_tokens, 2);
}
