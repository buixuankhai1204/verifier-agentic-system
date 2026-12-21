use anthropic::types::beta::AnthropicBeta;
use anthropic::types::beta::messages::{
    BetaMessage, BetaMessageParam, BetaStopReason, MessageCreateParams,
};
use serde_json::{Value, json};

use crate::domain::budget::Usage;
use crate::platform::port::ai_provider::{
    AiError, AssistantTurn, Message, Prompt, Reply, StopReason, ToolCall, ToolResult,
};

const MAX_OUTPUT_TOKENS: i64 = 64_000;

pub(super) fn params(prompt: &Prompt, history: &[Message]) -> Result<MessageCreateParams, AiError> {
    let tools: Vec<Value> = prompt
        .tools
        .iter()
        .map(|tool| {
            json!({
                "name": tool.name,
                "description": tool.description,
                "input_schema": tool.input_schema,
            })
        })
        .collect();
    let mut output = json!({ "effort": "high" });
    if let Some(schema) = &prompt.output_schema {
        output["format"] = json!({ "type": "json_schema", "schema": schema });
    }
    let mut body = json!({
        "system": [{
            "type": "text",
            "text": prompt.system,
            "cache_control": { "type": "ephemeral" },
        }],
        "thinking": { "type": "adaptive" },
        "output_config": output,
        "fallbacks": "default",
    });
    if !tools.is_empty() {
        body["tools"] = Value::Array(tools);
    }
    let messages = history.iter().map(message).collect::<Result<Vec<_>, _>>()?;
    let mut params = MessageCreateParams::new(prompt.model.as_str(), messages, MAX_OUTPUT_TOKENS)
        .add_beta(AnthropicBeta::ServerSideFallback2026_07_01);
    params.system = Some(part(&body, "system")?);
    params.thinking = Some(part(&body, "thinking")?);
    params.output_config = Some(part(&body, "output_config")?);
    params.fallbacks = part::<Value>(&body, "fallbacks")
        .and_then(|value| serde_json::from_value(value).map_err(invalid))?;
    if body.get("tools").is_some() {
        params.tools = Some(part(&body, "tools")?);
    }
    Ok(params)
}

fn part<T: serde::de::DeserializeOwned>(body: &Value, field: &str) -> Result<T, AiError> {
    serde_json::from_value(body[field].clone()).map_err(invalid)
}

fn invalid(error: impl std::fmt::Display) -> AiError {
    AiError::InvalidRequest(error.to_string())
}

fn message(message: &Message) -> Result<BetaMessageParam, AiError> {
    let value = match message {
        Message::User(text) => json!({ "role": "user", "content": text }),
        Message::Assistant(AssistantTurn(content)) => {
            json!({ "role": "assistant", "content": content })
        }
        Message::ToolResults(results) => {
            json!({ "role": "user", "content": results.iter().map(tool_result).collect::<Vec<_>>() })
        }
    };
    BetaMessageParam::try_from(value).map_err(invalid)
}

fn tool_result(result: &ToolResult) -> Value {
    let content = if result.content.is_empty() {
        "(no output)"
    } else {
        &result.content
    };
    json!({
        "type": "tool_result",
        "tool_use_id": result.call_id,
        "content": content,
        "is_error": result.is_error,
    })
}

pub(super) fn reply(message: &BetaMessage) -> Result<Reply, AiError> {
    let unreadable = |error: serde_json::Error| AiError::UnexpectedResponse(error.to_string());
    let content = serde_json::to_value(&message.content).map_err(unreadable)?;
    let blocks = content.as_array().cloned().unwrap_or_default();
    let fallback = blocks.iter().rposition(|block| block["type"] == "fallback");
    let replayable: Vec<Value> = blocks
        .into_iter()
        .enumerate()
        .filter(|(index, block)| {
            let abandoned = fallback.is_some_and(|boundary| *index < boundary)
                && matches!(
                    block["type"].as_str(),
                    Some("thinking" | "redacted_thinking" | "tool_use")
                );
            let empty_text = block["type"] == "text" && block["text"] == "";
            !abandoned && !empty_text
        })
        .map(|(_, block)| block)
        .collect();
    let text = replayable
        .iter()
        .filter(|block| block["type"] == "text")
        .filter_map(|block| block["text"].as_str())
        .collect();
    let tool_calls = replayable
        .iter()
        .filter(|block| block["type"] == "tool_use")
        .map(|block| ToolCall {
            id: block["id"].as_str().unwrap_or_default().to_owned(),
            name: block["name"].as_str().unwrap_or_default().to_owned(),
            input: block["input"].clone(),
        })
        .collect();
    Ok(Reply {
        turn: AssistantTurn(Value::Array(replayable)),
        text,
        tool_calls,
        stop: stop(message)?,
        usage: usage(message),
        model: message.model.to_string(),
        fell_back: fallback.is_some(),
    })
}

fn stop(message: &BetaMessage) -> Result<StopReason, AiError> {
    Ok(match &message.stop_reason {
        Some(BetaStopReason::EndTurn | BetaStopReason::StopSequence) => StopReason::EndTurn,
        Some(BetaStopReason::ToolUse) => StopReason::ToolUse,
        Some(BetaStopReason::MaxTokens | BetaStopReason::ModelContextWindowExceeded) | None => {
            StopReason::CutOff
        }
        Some(BetaStopReason::Refusal) => {
            let details = serde_json::to_value(&message.stop_details)
                .map_err(|error| AiError::UnexpectedResponse(error.to_string()))?;
            StopReason::Refusal(details["category"].as_str().map(str::to_owned))
        }
        Some(other) => StopReason::Other(format!("{other:?}")),
    })
}

pub(super) fn usage(message: &BetaMessage) -> Usage {
    let usage = serde_json::to_value(&message.usage).unwrap_or_default();
    match usage["iterations"].as_array() {
        Some(iterations) if !iterations.is_empty() => {
            iterations
                .iter()
                .map(one_usage)
                .fold(Usage::default(), |mut total, next| {
                    total += next;
                    total
                })
        }
        _ => one_usage(&usage),
    }
}

fn one_usage(usage: &Value) -> Usage {
    let count = |field: &str| usage[field].as_u64().unwrap_or_default();
    Usage {
        input_tokens: count("input_tokens"),
        output_tokens: count("output_tokens"),
        cache_write_tokens: count("cache_creation_input_tokens"),
        cache_read_tokens: count("cache_read_input_tokens"),
    }
}
