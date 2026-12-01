//! The shapes of the events the context reads back. The loop writes its events with these functions.
use serde_json::{json, Value};

/// What the human asked.
pub fn user(text: &str) -> Value {
    json!({"text": text})
}

/// What the human asked through a command or a skill (design page §27): the task, and what the invocation added for it
/// (`{"name", "rules", "model"}`) — a replay reads them back. `null` is an ordinary task.
pub fn user_invoked(text: &str, invoked: &Value) -> Value {
    let mut event = user(text);
    if !invoked.is_null() {
        event["invoked"] = invoked.clone();
    }
    event
}

/// A whole answer of the model: its text, its tool calls as (id, name, arguments as JSON text), and what the server
/// counted (prompt tokens, completion tokens) when it said.
pub fn response(content: &str, calls: &[(&str, &str, &str)], usage: Option<(u64, u64)>) -> Value {
    let calls: Vec<Value> = calls.iter().map(|(id, name, arguments)| json!({"id": id, "name": name, "arguments": arguments})).collect();
    let mut data = json!({"content": content, "calls": calls});
    if let Some((prompt, completion)) = usage {
        data["usage"] = json!({"prompt": prompt, "completion": completion});
    }
    data
}

/// What a tool call gave back (or the refusal that stood in for it).
pub fn tool_result(call: &str, output: &str, is_error: bool) -> Value {
    json!({"call": call, "output": output, "is_error": is_error})
}

/// The plan: its items as (text, status).
pub fn plan(items: &[(&str, &str)]) -> Value {
    json!({"items": items.iter().map(|(text, status)| json!({"text": text, "status": status})).collect::<Vec<_>>()})
}

/// A compaction: the model's summary, the last event it stands for, and what the server counted when it wrote it.
pub fn compaction(summary: &str, covers: u64, usage: Option<(u64, u64)>) -> Value {
    let mut data = json!({"summary": summary, "upto_seq": covers});
    if let Some((prompt, completion)) = usage {
        data["usage"] = json!({"prompt": prompt, "completion": completion});
    }
    data
}

/// The ids of the calls an answer asked for.
/// The plain message that follows an answer with neither a word nor a call (design page §17).
pub const EMPTY_NOTE: &str = "You ended your turn without a word and without a call: say in plain text what you did and \
found, or go on with the task.";

/// An answer with neither text nor a call: the task is not ended by the first one (design page §17).
pub fn is_empty_answer(response: &Value) -> bool {
    response["content"].as_str().is_none_or(|t| t.trim().is_empty()) && call_ids(response).is_empty()
}

pub(crate) fn call_ids(response: &Value) -> Vec<String> {
    response["calls"].as_array().into_iter().flatten().filter_map(|c| c["id"].as_str().map(str::to_string)).collect()
}

/// An answer as the OpenAI assistant message it was.
pub(crate) fn assistant_message(response: &Value) -> Value {
    let mut message = json!({"role": "assistant", "content": response["content"]});
    let calls: Vec<Value> = response["calls"].as_array().into_iter().flatten()
        .map(|c| json!({"id": c["id"], "type": "function", "function": {"name": c["name"], "arguments": c["arguments"]}})).collect();
    if !calls.is_empty() {
        message["tool_calls"] = Value::Array(calls);
    }
    message
}
