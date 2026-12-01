//! What the server counted over a session, read from its journal: `exec --output-format json`, `/tokens`, `/status`.
use nibux_journal::{Journal, Kind};
use serde_json::{json, Value};
use std::path::Path;

/// The prompts' and the completions' tokens summed over every answer the server counted (a compaction's summary
/// included), how many it counted, and what it counted for the last one: the conversation's size as last seen.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(crate) struct Usage {
    pub(crate) prompt: u64,
    pub(crate) completion: u64,
    pub(crate) requests: usize,
    pub(crate) last: u64,
}

impl Usage {
    pub(crate) fn of(journal: &Path) -> Usage {
        let events = Journal::read(journal).unwrap_or_default();
        let counted: Vec<&Value> = events.iter().filter(|e| matches!(e.kind, Kind::Response | Kind::Compaction))
            .filter_map(|e| e.data.get("usage")).collect();
        let number = |u: &Value, key: &str| u[key].as_u64().unwrap_or(0);
        Usage { prompt: counted.iter().map(|u| number(u, "prompt")).sum(), completion: counted.iter().map(|u| number(u, "completion")).sum(),
                requests: counted.len(), last: counted.last().map_or(0, |u| number(u, "prompt") + number(u, "completion")) }
    }

    /// As `exec --output-format json` writes it.
    pub(crate) fn json(&self) -> Value {
        json!({"prompt_tokens": self.prompt, "completion_tokens": self.completion, "requests": self.requests})
    }
}
