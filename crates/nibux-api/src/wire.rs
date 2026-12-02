//! The request as JSON, and the server's error body.
use crate::{ApiError, Request, SlowPlan};
use serde_json::{json, Value};

pub(crate) fn body(request: &Request) -> Vec<u8> {
    let mut body = json!({"model": request.model, "messages": request.messages, "stream": true,
                          "stream_options": {"include_usage": true}});
    if !request.tools.is_empty() {
        body["tools"] = Value::Array(request.tools.clone());
    }
    if let Some(choice) = &request.tool_choice {
        body["tool_choice"] = json!(choice);
    }
    if request.one_call_a_turn {
        body["parallel_tool_calls"] = json!(false);
    }
    if let Some(n) = request.max_tokens {
        body["max_tokens"] = json!(n);
    }
    body["temperature"] = json!(request.sampling.temperature);
    for (key, value) in request.sampling.extra_fields() {
        body[key] = value;
    }
    body.to_string().into_bytes()
}

/// An error answer of the server, as it said it (the OpenAI error body when it is one, the raw text otherwise); a
/// NeuroBrix server's 409 for a very slow plan by name.
pub(crate) fn refusal(status: u16, body: &[u8]) -> ApiError {
    if let Some(plan) = slow_plan(status, body) {
        return ApiError::SlowPlan(Box::new(plan));
    }
    let text = String::from_utf8_lossy(body).trim().to_string();
    let error = serde_json::from_slice::<Value>(body).ok().and_then(|v| v.get("error").cloned());
    let field = |name: &str| error.as_ref().and_then(|e| e.get(name)).and_then(Value::as_str).map(str::to_string);
    ApiError::Refused { status, message: field("message").unwrap_or(text), param: field("param"), code: field("code") }
}

/// The 409 whose flat body says `"error": "slow_plan_consent_required"`.
fn slow_plan(status: u16, body: &[u8]) -> Option<SlowPlan> {
    (status == 409).then(|| serde_json::from_slice::<Value>(body).ok()).flatten().and_then(SlowPlan::from_body)
}
