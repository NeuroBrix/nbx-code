//! One journal line. The journal stores `data` and does not interpret it: each brick owns the shape of its events.
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Event {
    /// Counts up from 0 within a journal.
    pub seq: u64,
    /// Milliseconds since the Unix epoch when the event was written.
    pub t_ms: u64,
    pub kind: Kind,
    pub data: Value,
}

/// What an event records. A new kind is added here by the brick that writes it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    SessionStart,
    /// What the human asked: the task, or a later message.
    User,
    /// A request as it was sent to the model.
    Request,
    /// A whole response of the model.
    Response,
    ToolCall,
    /// The decision on a tool call and the rule that made it.
    Permission,
    ToolResult,
    /// The plan the model keeps, when it changes.
    Plan,
    /// The context was compacted: what was summarised, by what.
    Compaction,
    Error,
    /// A torn last line was cut away.
    Repair,
    /// This journal continues another from one of its events.
    Fork,
    /// The person's answer when the server asked consent for a very slow plan.
    Consent,
}

pub(crate) fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}
