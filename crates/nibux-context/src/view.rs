//! The conversation as the model is shown it: the journal's events, from the last compaction on.
use crate::{events, repeat, stop, ContextError};
use nibux_journal::{Event, Kind};
use serde_json::{json, Value};

/// The messages after the system message, and what is known of their size.
pub(crate) struct View {
    pub(crate) messages: Vec<Value>,
    /// Whether the view starts at a compaction.
    pub(crate) compacted: bool,
    /// The answers of the model in the view.
    pub(crate) answers: usize,
    /// What the server counted as the prompt of the FIRST answer in the view: the size of the view's base.
    pub(crate) base: Option<u64>,
    /// What the server counted for the LAST answer in the view: its prompt and its completion.
    pub(crate) counted: u64,
    /// The bytes of the messages added since that answer.
    pub(crate) added: u64,
    /// What the server counted as the prompt of the session's very first answer: the instructions, the tool
    /// declarations and the task - what every later request carries whatever is compacted.
    pub(crate) first_prompt: Option<u64>,
    /// The last event the view covers.
    pub(crate) last_seq: u64,
}

pub(crate) fn of(all: &[Event], rule: repeat::RepeatRule) -> Result<View, ContextError> {
    let mut view = View { messages: Vec::new(), compacted: false, answers: 0, base: None, counted: 0, added: 0,
                          first_prompt: all.iter().find(|e| e.kind == Kind::Response).and_then(|e| e.data["usage"]["prompt"].as_u64()),
                          last_seq: all.last().map_or(0, |e| e.seq) };
    let mut shown = all;
    if let Some(at) = all.iter().rposition(|e| e.kind == Kind::Compaction) {
        view.compacted = true;
        view.messages.push(json!({"role": "user", "content": compacted_start(all, &all[at])}));
        shown = &all[at + 1..];
    }
    let told = repeat::told(all, rule);
    let held = stop::told(all, rule);
    let mut open_calls: Vec<String> = Vec::new();
    for event in shown {
        let message = match event.kind {
            Kind::User => {
                no_open_call(&open_calls, "a message of the human")?;
                json!({"role": "user", "content": event.data["text"]})
            }
            Kind::Response => {
                no_open_call(&open_calls, "an answer of the model")?;
                open_calls = events::call_ids(&event.data);
                view.messages.push(events::assistant_message(&event.data));
                answered(&mut view, &event.data["usage"]);
                if held.contains(&event.seq) {
                    json!({"role": "user", "content": stop::PLAN_NOTE})
                } else if events::is_empty_answer(&event.data) {
                    json!({"role": "user", "content": events::EMPTY_NOTE})
                } else {
                    continue;
                }
            }
            Kind::ToolResult => {
                let id = event.data["call"].as_str().unwrap_or("").to_string();
                let Some(position) = open_calls.iter().position(|open| *open == id) else {
                    return Err(ContextError::Inconsistent(format!("event {}: a tool result for {id:?}, which no answer asked for", event.seq)));
                };
                open_calls.remove(position);
                let mut output = event.data["output"].as_str().unwrap_or("").to_string();
                if let Some(note) = told.get(&event.seq) {
                    output.push_str(note);
                }
                if held.contains(&event.seq) {
                    output = stop::PLAN_NOTE.to_string();        // the `answer` call: not taken, this is its result
                }
                json!({"role": "tool", "tool_call_id": id, "content": output})
            }
            _ => continue,                           // what the journal records for the human, not for the model
        };
        view.added += message.to_string().len() as u64;
        view.messages.push(message);
    }
    no_open_call(&open_calls, "the next request")?;
    Ok(view)
}

/// An answer came: the server's count replaces everything estimated before it.
fn answered(view: &mut View, usage: &Value) {
    let prompt = usage["prompt"].as_u64().unwrap_or(0);
    view.answers += 1;
    view.base.get_or_insert(prompt);
    view.counted = prompt + usage["completion"].as_u64().unwrap_or(0);
    view.added = 0;
}

/// The one user message a compacted conversation starts with: everything the human asked, verbatim, then the summary.
fn compacted_start(all: &[Event], compaction: &Event) -> String {
    let covers = compaction.data["upto_seq"].as_u64().unwrap_or(0);
    let asked: Vec<&str> = all.iter().filter(|e| e.kind == Kind::User && e.seq <= covers).filter_map(|e| e.data["text"].as_str()).collect();
    format!("{}\n\n[The conversation up to here was compacted. Your own summary of the work so far:]\n{}",
            asked.join("\n\n"), compaction.data["summary"].as_str().unwrap_or(""))
}

fn no_open_call(open: &[String], what: &str) -> Result<(), ContextError> {
    if open.is_empty() {
        Ok(())
    } else {
        Err(ContextError::Inconsistent(format!("{what} comes while the calls {open:?} have no result")))
    }
}
