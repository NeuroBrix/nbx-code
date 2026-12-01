//! JSON-RPC 2.0 as MCP uses it: the messages we send, what a message from a server is, the channel's seam.
use crate::McpError;
use serde_json::{json, Value};
use std::time::Duration;

/// The protocol version this client offers; the server's answer is recorded.
pub(crate) const PROTOCOL: &str = "2025-06-18";

/// What carries messages to one server and back (stdio or HTTP).
pub(crate) trait Channel {
    /// Send a request and wait at most `wait` for the answer with its id: its `result`, or the error.
    fn request(&mut self, method: &str, params: Value, wait: Duration) -> Result<Value, McpError>;
    /// Send a notification (no answer).
    fn notify(&mut self, method: &str, params: Value) -> Result<(), McpError>;
    /// The protocol version the server chose (HTTP sends it with every later message).
    fn negotiated(&mut self, _protocol: &str) {}
    /// The connections to a host not on this machine since the last call (HTTP), each with its verdict.
    fn take_contacts(&mut self) -> Vec<crate::Contact> {
        Vec::new()
    }
    /// What stops the server's process from another thread (stdio); an HTTP server is not ours to stop.
    fn stopper(&self) -> Option<nibux_sandbox::Stopper> {
        None
    }
}

pub(crate) fn request(id: u64, method: &str, params: Value) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params})
}

pub(crate) fn notification(method: &str, params: Value) -> Value {
    json!({"jsonrpc": "2.0", "method": method, "params": params})
}

/// What a message from the server is, for a client waiting on the request `ours`.
pub(crate) enum Incoming {
    /// The answer to our request.
    Answer(Result<Value, McpError>),
    /// A request of the server's own (it waits for our reply).
    Request { id: Value, method: String },
    /// A notification, or an answer to an earlier request whose wait ran out: set aside.
    Other,
}

pub(crate) fn classify(message: &Value, ours: u64) -> Incoming {
    if let Some(method) = message.get("method").and_then(Value::as_str) {
        return match message.get("id") {
            Some(id) if !id.is_null() => Incoming::Request { id: id.clone(), method: method.to_string() },
            _ => Incoming::Other,
        };
    }
    if message.get("id").and_then(Value::as_u64) != Some(ours) {
        return Incoming::Other;
    }
    if let Some(result) = message.get("result") {
        return Incoming::Answer(Ok(result.clone()));
    }
    match message.get("error") {
        Some(error) => Incoming::Answer(Err(McpError::Rpc {
            code: error.get("code").and_then(Value::as_i64).unwrap_or(0),
            message: error.get("message").and_then(Value::as_str).unwrap_or("(no message)").to_string() })),
        None => Incoming::Answer(Err(McpError::Protocol(format!("an answer with neither `result` nor `error`: {message}")))),
    }
}

/// Our reply to a server's request: `ping` is answered; anything else is a method this client does not have.
pub(crate) fn reply(id: &Value, method: &str) -> Value {
    if method == "ping" {
        json!({"jsonrpc": "2.0", "id": id, "result": {}})
    } else {
        json!({"jsonrpc": "2.0", "id": id, "error": {"code": -32601, "message": format!("this client has no method {method}")}})
    }
}
