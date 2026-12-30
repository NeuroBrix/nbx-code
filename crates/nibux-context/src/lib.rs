//! The context: DECIDES what the next request contains, from the journal's events alone.
//!
//! CONTRACT (brick 6 of NBX Code; it decides - pure: it reads events and returns data, it touches nothing).
//! - `next_request(events, setup)` -> the messages and the tools of the next request: one system message (the
//!   instructions; the instruction files' text when there is one; the plan the model keeps, when it has one), then the
//!   conversation in the journal's order - what the human asked, each answer of the model with its tool calls, each
//!   tool result under its call.
//! - `events::*` are the shapes of the events this brick reads back; the loop writes its events with them, so the
//!   writer and the reader cannot drift apart.
//! - The plan is the model's, kept through one tool (`plan_tool`): `read_plan` checks what the model wrote (known
//!   statuses, at most one item being done at a time) and returns the plan event, or the refusal the model reads.
//! - The repeat rule (`standing_repeat`): the same call with the same result twice in a row is TOLD to the model (a
//!   line after the result, added here, never in the journal); a third time the task is stuck, and says on what.
//!   The same for a cycle of 2 or 3 calls with the same results (`RepeatRule.longest_cycle`): told at its second
//!   lap, stuck at its third.
//! - Compaction: when `counted + added + reply > budget` (what the SERVER counted for the last answer; the bytes of
//!   the messages added since, which cannot undercount tokens; the bound of one answer) the next request is
//!   `Next::Compact`, asking the model for its own summary, within what the budget leaves beside the session's
//!   fixed start and one answer (`summary_tokens`, said to the model and given as the request's bound). With
//!   `Setup.compact_at` the bound compared is that share of the budget, not the budget; a compacted start
//!   already above the share waits for the budget itself (compacting again would not get under it). After a compaction event the conversation shown is one
//!   user message (everything the human asked, verbatim, then the summary) and the events after it. Nothing is cut
//!   in silence, and the journal keeps every event. `compaction_now` is the same request asked by the person
//!   (`/compact`), refused by name when nothing since the start or the last compaction was answered.
//! - Refuses by name: a conversation whose compacted start alone does not leave room for an answer (`OverBudget`);
//!   a tool result without its call, or a call left without its result (the journal is then not a conversation).
//! - The instruction files' text is cut at a bound, and says so in the text the model reads.
//! - `Setup.sampling` is the session's data for the loop to send with each request; the context does not read it.

mod compact;
pub mod events;
mod plan;
mod repeat;
mod stop;
mod view;

pub use plan::{plan_tool, read_plan, rendered as rendered_plan};
pub use repeat::{standing_refusals, standing_repeat, Repeat, RepeatBy, RepeatRule};
pub use stop::{standing_stop, Stop};

pub use nibux_api::Sampling;

use nibux_journal::{Event, Kind};
use serde_json::{json, Value};
use std::fmt;

/// The most bytes of the instruction files' text handed to the model.
const MEMORY_MOST: usize = 32_000;

/// What a session is set up with: fixed for its whole length.
#[derive(Debug, Clone)]
pub struct Setup {
    pub instructions: String,
    /// The instruction files' text (memory files, rules, skills: brick 16, design page §25), read at the start.
    pub memory: Option<String>,
    /// OpenAI tool declarations.
    pub tools: Vec<Value>,
    /// The most tokens a request and its answer may take, as the server counts them.
    pub budget_tokens: u64,
    /// The token bound of one answer (the room a request must leave).
    pub reply_tokens: u64,
    /// Whether the model keeps a plan: the plan tool declared, the plan shown where `plan_shown` says.
    pub keeps_plan: bool,
    /// Where the model sees its plan. A session records it in its header; a header without it is `InSystem`.
    pub plan_shown: PlanShown,
    /// The repeat rule's settings. A session records them in its header; a header without them is the rule as it ran
    /// before (`RepeatRule` says how).
    pub repeat: RepeatRule,
    /// How the server samples: sent with every request; a header without it is `Sampling::REPRODUCIBLE`.
    pub sampling: Sampling,
    /// Compact when the conversation reaches this share of the budget, in percent; `None`: when it would
    /// overflow the budget (the rule before `compact_at` existed, and a header without it).
    pub compact_at: Option<u8>,
}

/// Where the plan is shown to the model.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlanShown {
    /// Each update rewritten into the system message (the sessions written before 2026-11-12): the request's start
    /// changes at every update, and a server that keeps the conversation computes it all again.
    InSystem,
    /// In the plan tool's result where it was updated; the system message carries only the plan in force at the
    /// last compaction (which rewrites the conversation anyway), so a request's start stays the same.
    InResult,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RequestParts {
    pub messages: Vec<Value>,
    pub tools: Vec<Value>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ContextError {
    OverBudget { used: u64, budget: u64 },
    Inconsistent(String),
    /// A compaction asked when the conversation since the last one holds no answer of the model.
    NothingToCompact,
}

impl fmt::Display for ContextError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ContextError::OverBudget { used, budget } => write!(
                f, "even compacted, the conversation takes {used} tokens (what the server counted for its start, plus \
                    the bound of one answer), over its budget of {budget}: give a larger --context-tokens if the \
                    model has the room, or start a new session"),
            ContextError::Inconsistent(why) => write!(f, "the journal is not a conversation: {why}"),
            ContextError::NothingToCompact => write!(f, "nothing to compact yet: the conversation since its start or its last \
                                                         compaction holds no answer of the model"),
        }
    }
}

impl std::error::Error for ContextError {}

/// What the loop must send next.
#[derive(Debug, Clone, PartialEq)]
pub enum Next {
    /// The task's next request.
    Ask(RequestParts),
    /// The request for the model's summary of its work; `covers` is the last event the summary stands for.
    /// `summary_tokens` is the summary's own token bound.
    Compact { request: RequestParts, covers: u64, summary_tokens: u64 },
}

/// The next request, from everything the journal holds.
pub fn next_request(events: &[Event], setup: &Setup) -> Result<Next, ContextError> {
    let view = view::of(events, setup.repeat)?;
    if compact::due(&view, setup)? {
        let summary_tokens = compact::summary_room(&view, setup)?;
        return Ok(compaction(events, setup, view, summary_tokens, compact::ASK));
    }
    let mut messages = vec![json!({"role": "system", "content": system_text(events, setup)})];
    messages.extend(view.messages);
    Ok(Next::Ask(RequestParts { messages, tools: setup.tools.clone() }))
}

/// The compaction the person asks for now (`/compact`): the same request as a compaction that is due, saying
/// it was asked; refused by name when there is nothing to summarise.
pub fn compaction_now(events: &[Event], setup: &Setup) -> Result<Next, ContextError> {
    let view = view::of(events, setup.repeat)?;
    if view.answers == 0 {
        return Err(ContextError::NothingToCompact);
    }
    let summary_tokens = compact::summary_room(&view, setup)?;
    Ok(compaction(events, setup, view, summary_tokens, compact::ASKED))
}

/// The request for the model's summary: the conversation, then why and what to write, within `summary_tokens`.
fn compaction(events: &[Event], setup: &Setup, view: view::View, summary_tokens: u64, why: &str) -> Next {
    let mut messages = vec![json!({"role": "system", "content": system_text(events, setup)})];
    let covers = view.last_seq;
    messages.extend(view.messages);
    messages.push(json!({"role": "user", "content": format!("{why} {} Keep it within about {summary_tokens} tokens.", compact::WRITE)}));
    Next::Compact { request: RequestParts { messages, tools: Vec::new() }, covers, summary_tokens }
}

fn system_text(events: &[Event], setup: &Setup) -> String {
    let mut text = setup.instructions.clone();
    if let Some(memory) = &setup.memory {
        text.push_str("\n\nThe instruction files (nibux.md, rules, skills), each under a heading naming its file:\n");
        text.push_str(&bounded_memory(memory));
    }
    let since = match setup.plan_shown {          // InResult: only the plan the last compaction found, or none
        PlanShown::InSystem => events.len(),
        PlanShown::InResult => events.iter().rposition(|e| e.kind == Kind::Compaction).unwrap_or(0),
    };
    let plan = events[..since].iter().rev().find(|e| e.kind == Kind::Plan).filter(|_| setup.keeps_plan);
    if let Some(plan) = plan {
        text.push_str("\n\nYour current plan (update it with the plan tool):\n");
        text.push_str(&plan::rendered(&plan.data));
    }
    text
}

fn bounded_memory(memory: &str) -> String {
    if memory.len() <= MEMORY_MOST {
        return memory.to_string();
    }
    let mut cut = MEMORY_MOST;
    while !memory.is_char_boundary(cut) {
        cut -= 1;
    }
    format!("{}\n[the instruction files are cut here: {} of their {} bytes are shown]", &memory[..cut], cut, memory.len())
}
