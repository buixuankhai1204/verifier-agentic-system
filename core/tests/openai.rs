use std::time::Duration;

use pr_reviewer_core::adapter::openai::OpenAiProvider;
use pr_reviewer_core::domain::budget::Usage;
use pr_reviewer_core::platform::port::ai_provider::{
    AiError, AiProvider, KeyCheck, Message, Prompt, Reply, StopReason, ToolCall, ToolResult,
    ToolSpec,
};
use secrecy::SecretString;
use serde_json::{Value, json};
use wiremock::matchers::{header, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const FAKE_KEY: &str = "not-a-real-key";

fn key() -> SecretString {
    SecretString::from(FAKE_KEY)
}

fn provider(server: &MockServer) -> OpenAiProvider {
    OpenAiProvider::with_base_url(&server.uri())
        .unwrap()
        .with_backoff(Duration::from_millis(1))
}

fn prompt() -> Prompt {
    Prompt {
        model: "gpt-5".to_owned(),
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

fn completion(message: Value, finish_reason: &str) -> Value {
    json!({
        "id": "chatcmpl-1",
        "model": "gpt-5-2026",
        "choices": [{ "index": 0, "message": message, "finish_reason": finish_reason }],
        "usage": { "prompt_tokens": 10, "completion_tokens": 2 },
    })
}

fn answer(text: &str) -> Value {
    completion(json!({ "role": "assistant", "content": text }), "stop")
}

fn tool_call_message() -> Value {
    json!({
        "role": "assistant",
        "content": null,
        "tool_calls": [
            { "id": "a", "type": "function",
              "function": { "name": "read_file", "arguments": "{\"path\":\"one.rs\"}" } },
            { "id": "b", "type": "function",
              "function": { "name": "read_file", "arguments": "{\"path\":\"two.rs\"}" } },
        ],
    })
}

async fn serve(server: &MockServer, status: u16, body: Value) {
    Mock::given(method("POST"))
        .and(path("/v1/chat/completions"))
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
async fn the_request_carries_the_key_in_the_authorization_header_and_offers_the_tools() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/v1/chat/completions"))
        .and(header(
            "authorization",
            format!("Bearer {FAKE_KEY}").as_str(),
        ))
        .respond_with(ResponseTemplate::new(200).set_body_json(answer("fine")))
        .mount(&server)
        .await;

    reply(&server).await.unwrap();

    let requests = server.received_requests().await.unwrap();
    assert_eq!(requests.len(), 1);
    assert!(
        !String::from_utf8_lossy(&requests[0].body).contains(FAKE_KEY),
        "the key must not travel in the body"
    );
    let body = &bodies(&server).await[0];
    assert_eq!(body["model"], "gpt-5");
    assert_eq!(body["messages"][0]["role"], "system");
    assert_eq!(body["messages"][0]["content"], "review rules");
    assert_eq!(body["messages"][1]["content"], "hunt");
    assert_eq!(body["tools"][0]["type"], "function");
    assert_eq!(body["tools"][0]["function"]["name"], "read_file");
    assert_eq!(
        body["tools"][0]["function"]["parameters"]["required"][0],
        "path"
    );
    assert_eq!(body["response_format"]["type"], "json_schema");
}

#[tokio::test]
async fn a_scripted_tool_loop_round_trips_calls_results_and_the_structured_output() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(completion(tool_call_message(), "tool_calls")),
        )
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
            id: "b".to_owned(),
            name: "read_file".to_owned(),
            input: json!({ "path": "two.rs" }),
        }
    );

    let mut history = history();
    history.push(Message::Assistant(first.turn));
    history.push(Message::ToolResults(vec![
        ToolResult {
            call_id: "a".to_owned(),
            content: "code".to_owned(),
            is_error: false,
        },
        ToolResult {
            call_id: "b".to_owned(),
            content: String::new(),
            is_error: true,
        },
    ]));
    let last = provider.reply(&key(), &prompt(), &history).await.unwrap();

    let body = bodies(&server).await.pop().unwrap();
    let messages = body["messages"].as_array().unwrap();
    assert_eq!(messages.len(), 5);
    assert_eq!(messages[2]["role"], "assistant");
    assert_eq!(messages[2]["tool_calls"][1]["id"], "b");
    assert_eq!(messages[3]["role"], "tool");
    assert_eq!(messages[3]["tool_call_id"], "a");
    assert_eq!(messages[3]["content"], "code");
    assert_eq!(messages[4]["tool_call_id"], "b");
    assert_eq!(messages[4]["content"], "(no output)");
    assert_eq!(last.stop, StopReason::EndTurn);
    let output: Value = serde_json::from_str(&last.text).unwrap();
    assert_eq!(output["summary"], "ok");
}

#[tokio::test]
async fn finish_reasons_map_to_stop_reasons() {
    let cases = [
        ("stop", StopReason::EndTurn),
        ("tool_calls", StopReason::ToolUse),
        ("length", StopReason::CutOff),
        ("content_filter", StopReason::Refusal(None)),
        (
            "function_call",
            StopReason::Other("function_call".to_owned()),
        ),
    ];
    for (finish_reason, expected) in cases {
        let server = MockServer::start().await;
        serve(
            &server,
            200,
            completion(
                json!({ "role": "assistant", "content": "x" }),
                finish_reason,
            ),
        )
        .await;

        assert_eq!(
            reply(&server).await.unwrap().stop,
            expected,
            "{finish_reason}"
        );
    }
}

#[tokio::test]
async fn a_model_refusal_carries_its_text() {
    let server = MockServer::start().await;
    serve(
        &server,
        200,
        completion(
            json!({ "role": "assistant", "content": null, "refusal": "cannot help" }),
            "stop",
        ),
    )
    .await;

    assert_eq!(
        reply(&server).await.unwrap().stop,
        StopReason::Refusal(Some("cannot help".to_owned()))
    );
}

#[tokio::test]
async fn cached_prompt_tokens_are_counted_as_cache_reads() {
    let server = MockServer::start().await;
    let mut body = answer("fine");
    body["usage"] = json!({
        "prompt_tokens": 100,
        "completion_tokens": 7,
        "prompt_tokens_details": { "cached_tokens": 40 },
    });
    serve(&server, 200, body).await;

    let reply = reply(&server).await.unwrap();

    assert_eq!(
        reply.usage,
        Usage {
            input_tokens: 60,
            output_tokens: 7,
            cache_write_tokens: 0,
            cache_read_tokens: 40,
        }
    );
    assert_eq!(reply.model, "gpt-5-2026");
    assert!(!reply.fell_back);
}

#[tokio::test]
async fn a_rejected_key_or_bad_request_is_not_retried() {
    for (status, rejected) in [(401, true), (403, true), (400, false), (404, false)] {
        let server = MockServer::start().await;
        serve(&server, status, json!({ "error": { "message": "no" } })).await;

        let error = reply(&server).await.unwrap_err();

        assert_eq!(error == AiError::Rejected, rejected, "{status}: {error:?}");
        if !rejected {
            assert!(matches!(error, AiError::InvalidRequest(_)), "{status}");
        }
        assert_eq!(
            server.received_requests().await.unwrap().len(),
            1,
            "{status}"
        );
    }
}

#[tokio::test]
async fn rate_limits_and_server_errors_are_retried_a_capped_number_of_times() {
    for status in [429, 500, 503] {
        let server = MockServer::start().await;
        serve(&server, status, json!({ "error": { "message": "busy" } })).await;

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
async fn a_rate_limit_reports_the_retry_after_header() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(
            ResponseTemplate::new(429)
                .insert_header("retry-after", "7")
                .set_body_json(json!({ "error": { "message": "slow" } })),
        )
        .mount(&server)
        .await;

    let error = reply(&server).await.unwrap_err();

    assert_eq!(
        error,
        AiError::RateLimited {
            retry_after: Some(Duration::from_secs(7))
        }
    );
}

#[tokio::test]
async fn a_retry_that_succeeds_returns_the_reply() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(429))
        .up_to_n_times(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(200).set_body_json(answer("fine")))
        .mount(&server)
        .await;

    assert_eq!(reply(&server).await.unwrap().text, "fine");
    assert_eq!(server.received_requests().await.unwrap().len(), 2);
}

#[tokio::test]
async fn an_unreachable_host_is_a_network_error() {
    let provider = OpenAiProvider::with_base_url("http://127.0.0.1:1")
        .unwrap()
        .with_backoff(Duration::from_millis(1));

    let error = provider
        .reply(&key(), &prompt(), &history())
        .await
        .unwrap_err()
        .error;

    assert!(matches!(error, AiError::Network(_)), "{error:?}");
}

#[tokio::test]
async fn a_reply_that_is_not_a_completion_is_an_unexpected_response() {
    let server = MockServer::start().await;
    serve(&server, 200, json!({ "choices": [] })).await;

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
            format!("{}/v1/chat/completions", elsewhere.uri()).as_str(),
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
        json!({ "error": { "message": format!("bad key {FAKE_KEY} given") } }),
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
        .and(path("/v1/models"))
        .and(header(
            "authorization",
            format!("Bearer {FAKE_KEY}").as_str(),
        ))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "data": [] })))
        .mount(&server)
        .await;
    assert_eq!(
        provider(&server).check_key(&key()).await.unwrap(),
        KeyCheck::Accepted
    );

    let rejecting = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(401))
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

#[test]
fn the_production_provider_targets_the_fixed_openai_host() {
    let provider = OpenAiProvider::new().unwrap();

    assert_eq!(provider.base_url(), "https://api.openai.com/");
}

#[tokio::test]
async fn a_base_url_with_a_path_prefix_keeps_the_prefix() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/proxy/v1/chat/completions"))
        .respond_with(ResponseTemplate::new(200).set_body_json(answer("fine")))
        .mount(&server)
        .await;
    let provider = OpenAiProvider::with_base_url(&format!("{}/proxy", server.uri())).unwrap();

    let reply = provider.reply(&key(), &prompt(), &history()).await.unwrap();

    assert_eq!(reply.text, "fine");
}
