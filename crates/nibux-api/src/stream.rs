//! Reads the server-sent events of a chat completion into deltas and one `Completion`.
use crate::{ApiError, Completion, Delta, Finish, ToolCall, Usage};
use serde_json::Value;

/// What the events read so far amount to.
#[derive(Default)]
pub(crate) struct Assembly {
    content: String,
    calls: Vec<ToolCall>,
    announced: usize,
    finish: Option<Finish>,
    usage: Option<Usage>,
    done: bool,
    pending: String,
}

impl Assembly {
    /// Whether the answer's end marker (`data: [DONE]`) came: the answer is whole, nothing after it is read.
    pub(crate) fn ended(&self) -> bool {
        self.done
    }

    /// Take bytes of the body as they arrive; whole lines are read, the rest waits.
    pub(crate) fn feed(&mut self, bytes: &[u8], on_delta: &mut dyn FnMut(&Delta)) -> Result<(), ApiError> {
        self.pending.push_str(&String::from_utf8_lossy(bytes));
        while let Some(end) = self.pending.find('\n') {
            let line: String = self.pending.drain(..=end).collect();
            self.line(line.trim_end_matches(['\n', '\r']), on_delta)?;
        }
        Ok(())
    }

    fn line(&mut self, line: &str, on_delta: &mut dyn FnMut(&Delta)) -> Result<(), ApiError> {
        let Some(data) = line.strip_prefix("data:") else {
            return Ok(());                          // a blank line between events, a comment, another field
        };
        let data = data.trim();
        if data == "[DONE]" {
            self.done = true;
            return Ok(());
        }
        let event: Value = serde_json::from_str(data).map_err(|e| ApiError::Protocol(format!("an event is not JSON ({e}): {data}")))?;
        if let Some(error) = event.get("error") {
            let message = error.get("message").and_then(Value::as_str).unwrap_or(data).to_string();
            return Err(ApiError::Refused { status: 200, message, param: None, code: None });
        }
        if let Some(usage) = event.get("usage").filter(|u| u.is_object()) {
            let count = |k: &str| usage.get(k).and_then(Value::as_u64).unwrap_or(0);
            self.usage = Some(Usage { prompt_tokens: count("prompt_tokens"), completion_tokens: count("completion_tokens") });
        }
        if let Some(choice) = event.get("choices").and_then(|c| c.get(0)) {
            self.choice(choice, on_delta);
        }
        Ok(())
    }

    fn choice(&mut self, choice: &Value, on_delta: &mut dyn FnMut(&Delta)) {
        let delta = &choice["delta"];
        if let Some(text) = delta.get("content").and_then(Value::as_str).filter(|t| !t.is_empty()) {
            self.content.push_str(text);
            on_delta(&Delta::Text(text.to_string()));
        }
        for part in delta.get("tool_calls").and_then(Value::as_array).into_iter().flatten() {
            self.call_part(part);
        }
        if let Some(reason) = choice.get("finish_reason").and_then(Value::as_str) {
            self.finish = Some(match reason {
                "stop" => Finish::Stop,
                "tool_calls" => Finish::ToolCalls,
                "length" => Finish::Length,
                other => Finish::Other(other.to_string()),
            });
            self.announce(self.calls.len(), on_delta);   // the turn is over: every call is whole
        }
    }

    /// One piece of a tool call: by its index, the id and the name set once, the arguments appended.
    fn call_part(&mut self, part: &Value) {
        let index = part.get("index").and_then(Value::as_u64).unwrap_or(self.calls.len() as u64) as usize;
        while self.calls.len() <= index {
            self.calls.push(ToolCall { id: String::new(), name: String::new(), arguments: String::new() });
        }
        let call = &mut self.calls[index];
        if let Some(id) = part.get("id").and_then(Value::as_str) {
            call.id = id.to_string();
        }
        let function = &part["function"];
        if let Some(name) = function.get("name").and_then(Value::as_str) {
            call.name = name.to_string();
        }
        if let Some(arguments) = function.get("arguments").and_then(Value::as_str) {
            call.arguments.push_str(arguments);
        }
    }

    /// Hand the calls below `upto` to the callback, each once.
    fn announce(&mut self, upto: usize, on_delta: &mut dyn FnMut(&Delta)) {
        while self.announced < upto {
            on_delta(&Delta::ToolCall(self.calls[self.announced].clone()));
            self.announced += 1;
        }
    }

    /// The completion, when the stream said how the turn ended; a cut stream is refused.
    pub(crate) fn finish(mut self, on_delta: &mut dyn FnMut(&Delta)) -> Result<Completion, ApiError> {
        let Some(finish) = self.finish.take() else {
            let seen = if self.done { "its end marker but no stop reason" } else { "neither a stop reason nor its end marker" };
            return Err(ApiError::Protocol(format!("the stream ended with {seen}: the answer is cut")));
        };
        self.announce(self.calls.len(), on_delta);
        Ok(Completion { content: self.content, tool_calls: self.calls, finish, usage: self.usage })
    }
}
