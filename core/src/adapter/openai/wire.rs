use serde_json::{Value, json};

use crate::domain::budget::Usage;
use crate::platform::port::ai_provider::{
    AiError, AssistantTurn, Message, Prompt, Reply, StopReason, ToolCall,
};

const NO_OUTPUT: &str = "(no output)";
const OUTPUT_NAME: &str = "review";

pub(super) fn request(prompt: &Prompt, history: &[Message]) -> Result<Value, AiError> {
    let mut messages = vec![json!({ "role": "system", "content": prompt.system })];
    for message in history {
        match message {
            Message::User(text) => messages.push(json!({ "role": "user", "content": text })),
            Message::Assistant(AssistantTurn(turn)) => messages.push(turn.clone()),
            Message::ToolResults(results) => {
                for result in results {
                    let content = if result.content.is_empty() {
                        NO_OUTPUT.to_owned()
                    } else if result.is_error {
                        format!("error: {}", result.content)
                    } else {
                        result.content.clone()
                    };
                    messages.push(json!({
                        "role": "tool",
                        "tool_call_id": result.call_id,
                        "content": content,
                    }));
                }
            }
        }
    }
    let mut body = json!({ "model": prompt.model, "messages": messages });
    if !prompt.tools.is_empty() {
        body["tools"] = prompt
            .tools
            .iter()
            .map(|tool| {
                json!({
                    "type": "function",
                    "function": {
                        "name": tool.name,
                        "description": tool.description,
                        "parameters": tool.input_schema,
                    },
                })
            })
            .collect();
    }
    if let Some(schema) = &prompt.output_schema {
        body["response_format"] = json!({
            "type": "json_schema",
            "json_schema": { "name": OUTPUT_NAME, "strict": true, "schema": schema },
        });
    }
    Ok(body)
}

pub(super) fn reply(response: &Value) -> Result<Reply, AiError> {
    let unexpected = |what: &str| AiError::UnexpectedResponse(what.to_owned());
    let choice = response["choices"]
        .get(0)
        .ok_or_else(|| unexpected("no choice in the reply"))?;
    let message = &choice["message"];
    if !message.is_object() {
        return Err(unexpected("no message in the reply"));
    }
    let text = message["content"].as_str().unwrap_or_default().to_owned();
    let tool_calls = tool_calls(message)?;
    let refusal = message["refusal"]
        .as_str()
        .filter(|text| !text.is_empty())
        .map(str::to_owned);

    let mut turn = json!({ "role": "assistant", "content": message["content"] });
    if let Some(calls) = message["tool_calls"].as_array().filter(|c| !c.is_empty()) {
        turn["tool_calls"] = Value::Array(calls.clone());
    }

    Ok(Reply {
        turn: AssistantTurn(turn),
        text,
        tool_calls,
        stop: stop(&choice["finish_reason"], refusal),
        usage: usage(&response["usage"]),
        model: response["model"].as_str().unwrap_or_default().to_owned(),
        fell_back: false,
    })
}

fn tool_calls(message: &Value) -> Result<Vec<ToolCall>, AiError> {
    let Some(calls) = message["tool_calls"].as_array() else {
        return Ok(Vec::new());
    };
    calls
        .iter()
        .map(|call| {
            let arguments = call["function"]["arguments"].as_str().unwrap_or("{}");
            let input = if arguments.trim().is_empty() {
                json!({})
            } else {
                serde_json::from_str(arguments).map_err(|_| {
                    AiError::UnexpectedResponse(
                        "a tool call carried arguments that are not JSON".to_owned(),
                    )
                })?
            };
            Ok(ToolCall {
                id: call["id"].as_str().unwrap_or_default().to_owned(),
                name: call["function"]["name"]
                    .as_str()
                    .unwrap_or_default()
                    .to_owned(),
                input,
            })
        })
        .collect()
}

fn stop(finish_reason: &Value, refusal: Option<String>) -> StopReason {
    match finish_reason.as_str() {
        Some("stop") if refusal.is_some() => StopReason::Refusal(refusal),
        Some("stop") => StopReason::EndTurn,
        Some("tool_calls") => StopReason::ToolUse,
        Some("length") | None => StopReason::CutOff,
        Some("content_filter") => StopReason::Refusal(refusal),
        Some(other) => StopReason::Other(other.to_owned()),
    }
}

fn usage(usage: &Value) -> Usage {
    let count = |value: &Value| value.as_u64().unwrap_or_default();
    let prompt = count(&usage["prompt_tokens"]);
    let cached = count(&usage["prompt_tokens_details"]["cached_tokens"]).min(prompt);
    Usage {
        input_tokens: prompt - cached,
        output_tokens: count(&usage["completion_tokens"]),
        cache_write_tokens: 0,
        cache_read_tokens: cached,
    }
}
