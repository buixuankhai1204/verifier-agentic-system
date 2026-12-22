use serde_json::{Value, json};

use crate::domain::budget::Usage;
use crate::platform::port::ai_provider::{
    AiError, AssistantTurn, Message, Prompt, Reply, StopReason, ToolCall,
};

const NO_OUTPUT: &str = "(no output)";
const FINAL_REQUEST: &str =
    "Give your final answer now as JSON that matches the required schema, with no other text.";

pub(super) fn model_path(model: &str) -> Result<String, AiError> {
    let valid = !model.is_empty()
        && model
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'));
    if valid {
        Ok(format!("/v1beta/models/{model}:generateContent"))
    } else {
        Err(AiError::InvalidRequest(
            "the model name has characters a Gemini model cannot have".to_owned(),
        ))
    }
}

pub(super) fn wants_final_call(prompt: &Prompt) -> bool {
    prompt.output_schema.is_some() && !prompt.tools.is_empty()
}

pub(super) fn request(prompt: &Prompt, history: &[Message]) -> Value {
    let mut body = base(prompt, contents(history));
    if !prompt.tools.is_empty() {
        body["tools"] = json!([{
            "functionDeclarations": prompt.tools.iter().map(|tool| json!({
                "name": tool.name,
                "description": tool.description,
                "parametersJsonSchema": tool.input_schema,
            })).collect::<Vec<_>>(),
        }]);
    }
    if let (Some(schema), false) = (&prompt.output_schema, wants_final_call(prompt)) {
        body["generationConfig"] = structured(schema);
    }
    body
}

pub(super) fn final_request(prompt: &Prompt, history: &[Message], turn: &AssistantTurn) -> Value {
    let mut contents = contents(history);
    contents.push(turn.0.clone());
    contents.push(json!({ "role": "user", "parts": [{ "text": FINAL_REQUEST }] }));
    let mut body = base(prompt, contents);
    if let Some(schema) = &prompt.output_schema {
        body["generationConfig"] = structured(schema);
    }
    body
}

fn base(prompt: &Prompt, contents: Vec<Value>) -> Value {
    json!({
        "systemInstruction": { "parts": [{ "text": prompt.system }] },
        "contents": contents,
    })
}

fn structured(schema: &Value) -> Value {
    json!({ "responseMimeType": "application/json", "responseJsonSchema": schema })
}

fn contents(history: &[Message]) -> Vec<Value> {
    let mut contents: Vec<Value> = Vec::new();
    for message in history {
        match message {
            Message::User(text) => {
                contents.push(json!({ "role": "user", "parts": [{ "text": text }] }))
            }
            Message::Assistant(AssistantTurn(turn)) => contents.push(turn.clone()),
            Message::ToolResults(results) => {
                let calls = contents.last().map(called).unwrap_or_default();
                let parts: Vec<Value> = results
                    .iter()
                    .map(|result| {
                        let call = calls.iter().find(|call| call.id == result.call_id).cloned();
                        let name = call
                            .as_ref()
                            .map(|call| call.name.clone())
                            .unwrap_or_else(|| result.call_id.clone());
                        let supplied = call.and_then(|call| call.supplied_id);
                        let key = if result.is_error { "error" } else { "output" };
                        let text = if result.content.is_empty() {
                            NO_OUTPUT
                        } else {
                            &result.content
                        };
                        let mut response = json!({ "name": name, "response": { key: text } });
                        if let Some(id) = supplied {
                            response["id"] = json!(id);
                        }
                        json!({ "functionResponse": response })
                    })
                    .collect();
                contents.push(json!({ "role": "user", "parts": parts }));
            }
        }
    }
    contents
}

#[derive(Clone)]
struct FunctionCall {
    id: String,
    supplied_id: Option<String>,
    name: String,
    args: Value,
}

fn called(turn: &Value) -> Vec<FunctionCall> {
    function_calls(turn)
}

fn function_calls(turn: &Value) -> Vec<FunctionCall> {
    let Some(parts) = turn["parts"].as_array() else {
        return Vec::new();
    };
    parts
        .iter()
        .filter(|part| part["functionCall"].is_object())
        .enumerate()
        .map(|(index, part)| {
            let call = &part["functionCall"];
            let supplied_id = call["id"].as_str().map(str::to_owned);
            let args = if call["args"].is_object() {
                call["args"].clone()
            } else {
                json!({})
            };
            FunctionCall {
                id: supplied_id.clone().unwrap_or_else(|| index.to_string()),
                supplied_id,
                name: call["name"].as_str().unwrap_or_default().to_owned(),
                args,
            }
        })
        .collect()
}

pub(super) fn reply(response: &Value) -> Result<Reply, AiError> {
    let usage = usage(&response["usageMetadata"]);
    let model = response["modelVersion"]
        .as_str()
        .unwrap_or_default()
        .to_owned();
    let Some(candidate) = response["candidates"].get(0) else {
        let reason = response["promptFeedback"]["blockReason"]
            .as_str()
            .ok_or_else(|| AiError::UnexpectedResponse("no candidate in the reply".to_owned()))?;
        return Ok(Reply {
            turn: AssistantTurn(json!({ "role": "model", "parts": [] })),
            text: String::new(),
            tool_calls: Vec::new(),
            stop: StopReason::Refusal(Some(format!("the prompt was blocked: {reason}"))),
            usage,
            model,
            fell_back: false,
        });
    };
    let content = &candidate["content"];
    let parts = content["parts"].as_array().cloned().unwrap_or_default();
    let text: String = parts
        .iter()
        .filter(|part| part["thought"] != json!(true))
        .filter_map(|part| part["text"].as_str())
        .collect();
    let tool_calls: Vec<ToolCall> = function_calls(content)
        .into_iter()
        .map(|call| ToolCall {
            id: call.id,
            name: call.name,
            input: call.args,
        })
        .collect();
    let turn = json!({ "role": "model", "parts": parts });
    let stop = stop(
        candidate["finishReason"].as_str(),
        !tool_calls.is_empty(),
        &text,
    );
    Ok(Reply {
        turn: AssistantTurn(turn),
        text,
        tool_calls,
        stop,
        usage,
        model,
        fell_back: false,
    })
}

fn stop(finish_reason: Option<&str>, has_calls: bool, text: &str) -> StopReason {
    let detail = (!text.is_empty()).then(|| text.to_owned());
    match finish_reason {
        Some("STOP") | None if has_calls => StopReason::ToolUse,
        Some("STOP") => StopReason::EndTurn,
        Some("MAX_TOKENS") | None => StopReason::CutOff,
        Some(
            "SAFETY" | "RECITATION" | "BLOCKLIST" | "PROHIBITED_CONTENT" | "SPII" | "IMAGE_SAFETY"
            | "LANGUAGE",
        ) => StopReason::Refusal(detail.or(finish_reason.map(str::to_owned))),
        Some(other) => StopReason::Other(other.to_owned()),
    }
}

fn usage(usage: &Value) -> Usage {
    let count = |value: &Value| value.as_u64().unwrap_or_default();
    let prompt = count(&usage["promptTokenCount"]);
    let cached = count(&usage["cachedContentTokenCount"]).min(prompt);
    Usage {
        input_tokens: prompt - cached,
        output_tokens: count(&usage["candidatesTokenCount"]) + count(&usage["thoughtsTokenCount"]),
        cache_write_tokens: 0,
        cache_read_tokens: cached,
    }
}
