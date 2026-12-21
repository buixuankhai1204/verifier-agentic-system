use anthropic::ErrorType;
use anthropic::transport::TransportError;
use anthropic::transport::mock::MockHttpClient;
use anthropic::types::beta::messages::BetaMessage;
use async_trait::async_trait;
use pr_reviewer_core::adapter::anthropic::AnthropicProvider;
use pr_reviewer_core::domain::budget::TokenBudget;
use pr_reviewer_core::domain::budget::Usage;
use pr_reviewer_core::platform::port::ai_provider::{
    AiError, AiProvider, AssistantTurn, KeyCheck, Message, Prompt, Reply, StopReason, ToolCall,
    ToolResult, ToolSpec,
};
use pr_reviewer_core::usecase::agent_loop::{AgentLoop, Pass, RunReport, ToolOutput, Tools};
use secrecy::SecretString;
use serde_json::{Value, json};
use std::sync::Arc;

const FAKE_KEY: &str = "not-a-real-key";

fn provider(mock: &MockHttpClient) -> AnthropicProvider {
    AnthropicProvider::with_http_client(mock.clone())
}

fn key() -> SecretString {
    SecretString::from(FAKE_KEY)
}

fn prompt() -> Prompt {
    Prompt {
        model: "claude-sonnet-5-5".to_owned(),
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

fn message(content: Value, stop_reason: &str) -> Value {
    json!({
        "id": "msg_1",
        "type": "message",
        "role": "assistant",
        "model": "claude-sonnet-5-5",
        "content": content,
        "stop_reason": stop_reason,
        "stop_sequence": null,
        "usage": { "input_tokens": 1, "output_tokens": 2 },
    })
}

fn push(mock: &MockHttpClient, message: Value) {
    let message: BetaMessage = serde_json::from_value(message).unwrap();
    mock.push_message_stream(message);
}

fn push_answer(mock: &MockHttpClient) {
    push(
        mock,
        message(json!([{ "type": "text", "text": "fine" }]), "end_turn"),
    );
}

async fn reply(mock: &MockHttpClient) -> Result<Reply, AiError> {
    provider(mock)
        .reply(&key(), &prompt(), &history())
        .await
        .map_err(|failure| failure.error)
}

fn start_event() -> (&'static str, Value) {
    let mut start = message(json!([]), "end_turn");
    start["stop_reason"] = Value::Null;
    (
        "message_start",
        json!({ "type": "message_start", "message": start }),
    )
}

fn error_event(kind: &str) -> (&'static str, Value) {
    (
        "error",
        json!({ "type": "error", "error": { "type": kind, "message": "broken" } }),
    )
}

#[tokio::test]
async fn the_request_caches_the_system_prefix_and_offers_the_tools() {
    let mock = MockHttpClient::new();
    push_answer(&mock);

    reply(&mock).await.unwrap();

    let request = mock.last_request();
    assert_eq!(request.uri.host(), Some("api.anthropic.com"));
    assert_eq!(
        request.header("authorization"),
        Some(format!("Bearer {FAKE_KEY}").as_str())
    );
    assert_eq!(
        request.header("anthropic-beta"),
        Some("server-side-fallback-2026-07-01")
    );
    let body = request.json();
    assert_eq!(body["model"], "claude-sonnet-5-5");
    assert_eq!(body["stream"], true);
    assert_eq!(body["system"][0]["text"], "review rules");
    assert_eq!(body["system"][0]["cache_control"]["type"], "ephemeral");
    assert_eq!(body["thinking"]["type"], "adaptive");
    assert_eq!(body["output_config"]["effort"], "high");
    assert_eq!(body["output_config"]["format"]["type"], "json_schema");
    assert_eq!(body["fallbacks"], "default");
    assert_eq!(body["tools"][0]["name"], "read_file");
    assert_eq!(body["tools"][0]["input_schema"]["required"][0], "path");
}

#[tokio::test]
async fn a_tool_turn_is_replayed_unchanged_with_all_results_in_one_message() {
    let mock = MockHttpClient::new();
    let content = json!([
        { "type": "thinking", "thinking": "look", "signature": "sig" },
        { "type": "tool_use", "id": "a", "name": "read_file", "input": { "path": "one.rs" } },
        { "type": "tool_use", "id": "b", "name": "read_file", "input": { "path": "two.rs" } },
    ]);
    push(&mock, message(content.clone(), "tool_use"));
    push_answer(&mock);

    let first = reply(&mock).await.unwrap();
    assert_eq!(first.stop, StopReason::ToolUse);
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
    provider(&mock)
        .reply(&key(), &prompt(), &history)
        .await
        .unwrap();

    let body = mock.last_request().json();
    assert_eq!(body["messages"].as_array().unwrap().len(), 3);
    assert_eq!(body["messages"][1]["content"], content);
    let results = body["messages"][2]["content"].as_array().unwrap();
    assert_eq!(results.len(), 2);
    assert_eq!(results[0]["tool_use_id"], "a");
    assert_eq!(results[1]["content"], "(no output)");
    assert_eq!(results[1]["is_error"], true);
}

#[tokio::test]
async fn refusals_and_cut_off_replies_are_told_apart() {
    let mock = MockHttpClient::new();
    let mut refusal = message(json!([]), "refusal");
    refusal["stop_details"] =
        json!({ "type": "refusal", "category": "cyber", "explanation": null });
    push(&mock, refusal);
    push(&mock, message(json!([]), "max_tokens"));
    push(&mock, message(json!([]), "model_context_window_exceeded"));
    push(&mock, message(json!([]), "pause_turn"));

    assert_eq!(
        reply(&mock).await.unwrap().stop,
        StopReason::Refusal(Some("cyber".to_owned()))
    );
    assert_eq!(reply(&mock).await.unwrap().stop, StopReason::CutOff);
    assert_eq!(reply(&mock).await.unwrap().stop, StopReason::CutOff);
    assert!(matches!(
        reply(&mock).await.unwrap().stop,
        StopReason::Other(_)
    ));
}

#[tokio::test]
async fn a_fallback_reply_names_the_serving_model_and_counts_every_attempt() {
    let mock = MockHttpClient::new();
    let mut served = message(
        json!([
            { "type": "thinking", "thinking": "no", "signature": "sig" },
            { "type": "text", "text": "" },
            { "type": "tool_use", "id": "a", "name": "read_file", "input": {} },
            {
                "type": "fallback",
                "from": { "model": "claude-sonnet-5-5" },
                "to": { "model": "claude-opus-4-8" },
                "trigger": { "type": "refusal", "category": "cyber" },
            },
            { "type": "tool_use", "id": "b", "name": "read_file", "input": {} },
        ]),
        "tool_use",
    );
    served["model"] = json!("claude-opus-4-8");
    served["usage"] = json!({
        "input_tokens": 1,
        "output_tokens": 2,
        "iterations": [
            {
                "type": "message",
                "input_tokens": 10,
                "output_tokens": 20,
                "cache_creation_input_tokens": 30,
                "cache_read_input_tokens": 40,
            },
            {
                "type": "fallback_message",
                "model": "claude-opus-4-8",
                "input_tokens": 1,
                "output_tokens": 2,
                "cache_creation_input_tokens": 3,
                "cache_read_input_tokens": 4,
            },
        ],
    });
    push(&mock, served);

    let reply = reply(&mock).await.unwrap();

    assert_eq!(reply.model, "claude-opus-4-8");
    assert!(reply.fell_back);
    assert_eq!(reply.usage.total(), 110);
    assert_eq!(reply.tool_calls.len(), 1);
    assert_eq!(reply.tool_calls[0].id, "b");
    let AssistantTurn(replayed) = reply.turn;
    let kinds: Vec<_> = replayed
        .as_array()
        .unwrap()
        .iter()
        .map(|block| block["type"].clone())
        .collect();
    assert_eq!(kinds, ["fallback", "tool_use"]);
}

#[tokio::test]
async fn cache_tokens_are_counted() {
    let mock = MockHttpClient::new();
    let mut cached = message(json!([{ "type": "text", "text": "fine" }]), "end_turn");
    cached["usage"] = json!({
        "input_tokens": 1,
        "output_tokens": 2,
        "cache_creation_input_tokens": 3,
        "cache_read_input_tokens": 4,
    });
    push(&mock, cached);

    let reply = reply(&mock).await.unwrap();

    assert_eq!(
        reply.usage,
        Usage {
            input_tokens: 1,
            output_tokens: 2,
            cache_write_tokens: 3,
            cache_read_tokens: 4,
        }
    );
    assert_eq!(reply.text, "fine");
    assert!(!reply.fell_back);
}

#[tokio::test(start_paused = true)]
async fn rate_limits_server_errors_and_network_errors_are_retried_a_capped_number_of_times() {
    for status in [429, 500, 529] {
        let mock = MockHttpClient::new();
        for _ in 0..5 {
            mock.push_api_error(status, ErrorType::Api, "busy");
        }

        let error = reply(&mock).await.unwrap_err();

        assert!(error.is_transient(), "{status}: {error:?}");
        assert_eq!(mock.requests().len(), 3, "{status}");
    }

    let mock = MockHttpClient::new();
    for _ in 0..5 {
        mock.push_error(TransportError::connect("refused"));
    }

    let error = reply(&mock).await.unwrap_err();

    assert!(matches!(error, AiError::Network(_)), "{error:?}");
    assert_eq!(mock.requests().len(), 3);
}

#[tokio::test(start_paused = true)]
async fn a_retry_that_succeeds_returns_the_reply() {
    let mock = MockHttpClient::new();
    mock.push_api_error(429, ErrorType::RateLimit, "slow down");
    push_answer(&mock);

    assert_eq!(reply(&mock).await.unwrap().text, "fine");
    assert_eq!(mock.requests().len(), 2);
}

#[tokio::test(start_paused = true)]
async fn a_rejected_key_or_bad_request_is_not_retried() {
    for (status, rejected) in [(401, true), (403, true), (400, false), (404, false)] {
        let mock = MockHttpClient::new();
        mock.push_api_error(status, ErrorType::InvalidRequest, "no");

        let error = reply(&mock).await.unwrap_err();

        assert_eq!(error == AiError::Rejected, rejected, "{status}: {error:?}");
        assert!(!error.is_transient());
        assert_eq!(mock.requests().len(), 1, "{status}");
    }
}

#[tokio::test(start_paused = true)]
async fn a_dropped_stream_is_sent_again_a_capped_number_of_times() {
    let mock = MockHttpClient::new();
    mock.push_events_then_error([start_event()], TransportError::io("reset"));
    mock.push_events([start_event(), error_event("overloaded_error")]);
    push_answer(&mock);

    assert_eq!(reply(&mock).await.unwrap().text, "fine");
    assert_eq!(mock.requests().len(), 3);

    let mock = MockHttpClient::new();
    for _ in 0..5 {
        mock.push_events([start_event()]);
    }

    let error = reply(&mock).await.unwrap_err();

    assert!(error.is_transient(), "{error:?}");
    assert_eq!(mock.requests().len(), 3);
}

#[tokio::test(start_paused = true)]
async fn an_error_inside_the_stream_that_cannot_succeed_is_not_retried() {
    let mock = MockHttpClient::new();
    mock.push_events([start_event(), error_event("invalid_request_error")]);

    let error = reply(&mock).await.unwrap_err();

    assert!(matches!(error, AiError::InvalidRequest(_)), "{error:?}");
    assert_eq!(mock.requests().len(), 1);
}

#[tokio::test(start_paused = true)]
async fn a_key_check_reports_accepted_or_rejected() {
    let mock = MockHttpClient::new();
    mock.push_json(
        200,
        json!({ "data": [], "has_more": false, "first_id": null, "last_id": null }).to_string(),
    );
    mock.push_api_error(401, ErrorType::Authentication, "bad key");
    let provider = provider(&mock);

    assert_eq!(provider.check_key(&key()).await, Ok(KeyCheck::Accepted));
    assert!(matches!(
        provider.check_key(&key()).await,
        Ok(KeyCheck::Rejected(_))
    ));
    assert_eq!(mock.requests().len(), 2);
}

#[tokio::test(start_paused = true)]
async fn a_key_check_that_cannot_reach_the_provider_is_an_error_not_a_rejection() {
    let mock = MockHttpClient::new();
    for _ in 0..3 {
        mock.push_api_error(500, ErrorType::Api, "down");
    }

    let checked = provider(&mock).check_key(&key()).await;

    assert!(
        matches!(checked, Err(AiError::Unavailable(_))),
        "{checked:?}"
    );
}

#[tokio::test]
async fn a_blank_key_is_rejected_without_a_request() {
    let mock = MockHttpClient::new();
    let blank = SecretString::from("  ");

    let checked = provider(&mock).check_key(&blank).await;
    let replied = provider(&mock).reply(&blank, &prompt(), &history()).await;

    assert!(matches!(checked, Ok(KeyCheck::Rejected(_))));
    assert_eq!(replied, Err(AiError::Rejected.into()));
    assert!(mock.requests().is_empty());
}

struct NoTools;

#[async_trait]
impl Tools for NoTools {
    fn specs(&self) -> Vec<ToolSpec> {
        Vec::new()
    }

    async fn run(&self, _call: &ToolCall) -> ToolOutput {
        unreachable!("no tool is offered")
    }
}

async fn spent_by_one_pass(mock: &MockHttpClient) -> u64 {
    let mut budget = TokenBudget::new(1_000);
    let pass = Pass {
        model: "claude-sonnet-5-5".to_owned(),
        system: "review rules".to_owned(),
        instructions: "hunt".to_owned(),
        output_schema: None,
    };
    let _ = AgentLoop::new(Arc::new(provider(mock)), 1)
        .run(
            &key(),
            pass,
            &NoTools,
            &mut budget,
            &mut RunReport::default(),
        )
        .await;
    budget.used().total()
}

fn output_event(tokens: u64) -> (&'static str, Value) {
    (
        "message_delta",
        json!({
            "type": "message_delta",
            "delta": { "stop_reason": null, "stop_sequence": null },
            "usage": { "output_tokens": tokens },
        }),
    )
}

#[tokio::test(start_paused = true)]
async fn a_dropped_attempt_reaches_the_budget_along_with_the_reply() {
    let mock = MockHttpClient::new();
    mock.push_events_then_error(
        [start_event(), output_event(7)],
        TransportError::io("reset"),
    );
    mock.push_api_error(529, ErrorType::Api, "busy");
    push_answer(&mock);

    assert_eq!(spent_by_one_pass(&mock).await, 8 + 3);
}

#[tokio::test(start_paused = true)]
async fn every_failed_attempt_reaches_the_budget_when_none_succeeds() {
    let mock = MockHttpClient::new();
    for _ in 0..3 {
        mock.push_events([start_event()]);
    }

    assert_eq!(spent_by_one_pass(&mock).await, 3 * 3);
}

#[tokio::test(start_paused = true)]
async fn an_attempt_that_cannot_be_retried_still_reaches_the_budget() {
    let mock = MockHttpClient::new();
    mock.push_events([start_event(), error_event("invalid_request_error")]);

    assert_eq!(spent_by_one_pass(&mock).await, 3);
}

#[tokio::test(start_paused = true)]
async fn a_resend_that_is_refused_keeps_what_the_dropped_attempt_spent() {
    let mock = MockHttpClient::new();
    mock.push_events([start_event()]);
    mock.push_api_error(401, ErrorType::Authentication, "revoked");

    assert_eq!(spent_by_one_pass(&mock).await, 3);
    assert_eq!(mock.requests().len(), 2);
}
