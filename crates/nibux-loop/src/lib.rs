//! The loop: one task, turn by turn - completion, tool calls, reinjection - until the model stops.
//!
//! CONTRACT (brick 7 of NBX Code; it ORDERS the other bricks and holds no format and no policy of its own).
//! - `run(task, parts)`: writes the task to the journal, then each turn asks the context (brick 6) for the request,
//!   the transport (brick 2) for the completion, and for each tool call the permissions (brick 4) for a decision and
//!   the tools (brick 5) to run it; every step is a journal event (brick 1) BEFORE the next step starts.
//! - The plan tool is the model's own: it writes a plan event, runs nothing, asks nobody. It exists only in a
//!   session that keeps a plan (`Setup.keeps_plan`).
//! - What the context decides, the loop does: a compaction it asks for is one more request (no tool, no forced
//!   call) whose answer is recorded as the compaction event - not a turn of the task; a summary cut or empty ends
//!   the task by name. After each call the repeat rule is asked: a task that is stuck ends as `Stuck`.
//! - `Calls::Required`: every request forces one call and declares an `answer` tool; the task ends when the model
//!   calls it. A turn that is not a call is then a failure, never taken for the answer.
//! - A call whose arguments are not JSON, a call that is refused: an error RESULT the model reads; nothing runs.
//! - A turn cut by the token bound executes NOTHING - a call cut short is not a call - and ends the task by name.
//! - It stops by name: the model's answer (`Done`), a cut turn (`Cut`), the turn limit (`TurnLimit`), a refusal of
//!   the server or a journal that cannot be continued (`Failed`), a cancel (`Cancelled`), the same call with the
//!   same result three times in a row, three turns in a row of refused calls, or two stops with the task's plan
//!   unfinished (`Stuck`; the first such stop is told to the model and the task goes on).
//! - Every request carries the setup's sampling; its event records it only when it is not the reproducible one, so a
//!   journal from an older version replays unchanged.
//! - Calls of one turn run in the order the model wrote them. (Each tool states its effect as data; running the
//!   independent ones together is for the set that has some - the minimal set has none.)
//! - `verify` (in `replay`): the recorded answers fed back, the decisions compared with the journal's, nothing run; a
//!   task a command made (`run_invoked`) is replayed with the rules and model its event records. Every result the
//!   runner gave is fed back in its place: an allowed call's, and a call to a name no spec declares (§30). A task's
//!   event may record a switch of model or effort (`invoked`): the task replays with it.
//! - `compact_now`: a compaction the person asked for, outside any task; its request event says `asked`, and
//!   `verify` replays it in its place between the tasks.
//! - A very slow plan (`ApiError::SlowPlan`): the `Asker` is asked once per model (`slow_plan`, no by default) and the
//!   answer is a `Consent` event naming the model; a yes sends the same request again with the consent, and every later
//!   request of the session to that model carries it (another model is asked again); a no ends the task as
//!   `NeedsConsent`. A consent given before (`Parts.accept_slow`, the header's `accept_slow`, or a task's `invoked`
//!   when it was given on a continued session) is carried from the first request; the server asking again despite it is
//!   a `Failed`.

mod consent;
mod replay;
mod turn;

pub use consent::{consented as slow_plan_consented, refused as slow_plan_refused};
pub use replay::{verify, Report};

use nibux_api::{Cancel, Transport};
use nibux_context::Setup;
use nibux_journal::Journal;
use nibux_permissions::{Effect, Mode, Rules, SubjectKind};
use serde_json::Value;

/// A tool as the loop needs to see it: what to declare to the model, and its effect for the decision.
#[derive(Debug, Clone)]
pub struct ToolSpecView {
    pub name: String,
    pub description: String,
    pub parameters: Value,
    pub effect: Effect,
    /// The argument a permission rule is matched on, and its kind (the tools brick's data).
    pub subject: Option<(String, SubjectKind)>,
}

/// What runs an allowed call. (The real tool set; in `verify`, the journal's recorded results.)
pub trait ToolRunner {
    fn specs(&self) -> Vec<ToolSpecView>;
    /// (the text handed back to the model, whether it is an error).
    fn run(&mut self, name: &str, arguments: &Value) -> (String, bool);
}

/// Who answers when a decision is "ask". A session without a human answers no, and says how to allow.
pub trait Asker {
    /// `tool` and its `arguments` as the model wrote them; `rule`: the rule that asks.
    fn ask(&mut self, tool: &str, arguments: &str, rule: &str) -> bool;
    /// The server will run only a very slow plan (`plan` says which and how long): may it? Without a human: no.
    /// No default: an asker that wraps another must pass the question on.
    fn slow_plan(&mut self, plan: &nibux_api::SlowPlan) -> bool;
}

/// Whether a turn MUST be a tool call.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Calls {
    /// The model chooses between answering and calling.
    Auto,
    /// The server forces every turn to be one valid call (its grammar engine); the model ends the task through the
    /// `answer` tool. For a model that does not hold its tool dialect on its own.
    Required,
}

#[derive(Debug, Clone, Copy)]
pub struct Limits {
    /// The token bound of one answer.
    pub max_tokens: u32,
    /// The most turns of one task.
    pub max_turns: u32,
}

/// Everything a task runs with.
pub struct Parts<'a> {
    pub journal: &'a mut Journal,
    pub transport: &'a dyn Transport,
    pub tools: &'a mut dyn ToolRunner,
    pub asker: &'a mut dyn Asker,
    pub setup: Setup,
    pub mode: Mode,
    /// The fine rules in force (the session's first event records them; a replay reads them from there).
    pub rules: Rules,
    pub model: String,
    pub limits: Limits,
    pub calls: Calls,
    pub cancel: Cancel,
    /// The person consented to a very slow plan before the session ran (`--accept-slow`, setting `accept_slow`).
    pub accept_slow: bool,
}

/// What the front door shows while a task runs.
#[derive(Debug, Clone, PartialEq)]
pub enum LoopEvent {
    Text(String),
    Calling { tool: String, arguments: String },
    Decided { tool: String, verdict: &'static str, rule: String },
    Result { tool: String, is_error: bool, output: String },
    /// A turn ended: its number in the task, how long it took, how long the model was WRITING its answer (from the
    /// first streamed byte to the end: the speed is measured on this, not on the wait before it), the tokens it
    /// generated, and whether the server's grammar shaped its call (calls required) - design page §19.
    Turn { number: u32, seconds: f64, writing: f64, generated: u64, shaped: bool },
    /// The conversation was compacted; the summary's size as the server counted it (0 when it said nothing).
    Compacted { summary_tokens: u64 },
}

#[derive(Debug, Clone, PartialEq)]
pub enum Outcome {
    /// The model's last answer.
    Done(String),
    /// The turn was cut by the token bound; nothing of it was executed.
    Cut(String),
    TurnLimit(u32),
    /// The task does not advance: one call repeated with one result, calls refused turn after turn, or the model
    /// stopping again with its plan unfinished; the words say which.
    Stuck(String),
    Failed(String),
    Cancelled,
    /// The server will run only a very slow plan and the person did not consent; the words say the estimate and how
    /// to consent.
    NeedsConsent(String),
}

/// Run one task to its end.
pub fn run(task: &str, parts: &mut Parts, on_event: &mut dyn FnMut(&LoopEvent)) -> Outcome {
    turn::run(task, &serde_json::Value::Null, parts, on_event)
}

/// Run one task that a command or a skill made (design page §27): `invoked` (`{"name", "rules", "model"}`) is written
/// with the task's event, so a replay runs it with the same rules and model. `parts` already carry them.
pub fn run_invoked(task: &str, invoked: &serde_json::Value, parts: &mut Parts, on_event: &mut dyn FnMut(&LoopEvent)) -> Outcome {
    turn::run(task, invoked, parts, on_event)
}

/// Compact the conversation now, outside any task (`/compact`): the compaction the context would ask for,
/// its request event marked `asked` with `invoked` (a switch in force); `Done` when the summary is recorded, `Failed`
/// by name when there is nothing to compact (nothing is written then).
pub fn compact_now(invoked: &serde_json::Value, parts: &mut Parts, on_event: &mut dyn FnMut(&LoopEvent)) -> Outcome {
    turn::compact_now(invoked, parts, on_event)
}
