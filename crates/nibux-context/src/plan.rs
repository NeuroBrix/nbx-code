//! The plan the model keeps: its tool, the check of what the model writes, and how it reads in the system message.
use serde_json::{json, Value};

const STATUSES: [&str; 3] = ["pending", "doing", "done"];

/// The tool through which the model writes its plan (the whole plan each time).
pub fn plan_tool() -> Value {
    json!({"type": "function", "function": {
        "name": "plan",
        "description": "Write or update your plan for the task: the whole list each time, each item pending, doing or \
                        done, at most one item doing.",
        "parameters": {"type": "object", "required": ["items"], "additionalProperties": false, "properties": {
            "items": {"type": "array", "minItems": 1, "items": {"type": "object", "required": ["text", "status"],
                "properties": {"text": {"type": "string"}, "status": {"type": "string", "enum": STATUSES}}}}}}}})
}

/// The plan event for what the model wrote, or the refusal it reads.
pub fn read_plan(arguments: &Value) -> Result<Value, String> {
    let items = arguments.get("items").and_then(Value::as_array)
        .ok_or_else(|| "plan: the argument `items` (a list of {text, status}) is required".to_string())?;
    if items.is_empty() {
        return Err("plan: a plan has at least one item".to_string());
    }
    let mut read = Vec::new();
    for item in items {
        let text = item.get("text").and_then(Value::as_str).filter(|t| !t.trim().is_empty())
            .ok_or_else(|| "plan: every item has a `text`".to_string())?;
        let status = item.get("status").and_then(Value::as_str).unwrap_or("");
        if !STATUSES.contains(&status) {
            return Err(format!("plan: no status {status:?}; the statuses are: {}", STATUSES.join(", ")));
        }
        read.push((text, status));
    }
    if read.iter().filter(|(_, status)| *status == "doing").count() > 1 {
        return Err("plan: at most one item is `doing` at a time".to_string());
    }
    Ok(crate::events::plan(&read))
}

/// The plan as lines of the system message.
pub fn rendered(plan: &Value) -> String {
    plan["items"].as_array().into_iter().flatten()
        .map(|item| format!("[{}] {}\n", item["status"].as_str().unwrap_or("?"), item["text"].as_str().unwrap_or("")))
        .collect()
}
