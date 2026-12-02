//! Verify a recorded session: its answers are fed back to the loop, the loop's decisions are compared with the
//! journal's, and NOTHING is executed (the tools' results and the human's answers come from the record).
use crate::{Asker, Calls, Limits, Outcome, Parts, ToolRunner, ToolSpecView};
use nibux_api::{ApiError, Cancel, Completion, Delta, Effort, EffortParam, Finish, Request, SlowPlan, Thinking, ToolCall, Transport, Usage};
use nibux_context::Setup;
use nibux_journal::{Event, Journal, Kind, Redactor};
use nibux_permissions::{Mode, Rules};
use serde_json::{json, Value};
use std::cell::RefCell;
use std::collections::VecDeque;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

/// Each replay's own scratch journal: two replays of one process (threads of a test run) never share one.
static REPLAYS: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Clone, PartialEq)]
pub struct Report {
    /// How many recorded events were compared.
    pub events: usize,
    /// The first event where the replay departs from the record, in words; None when they agree to the end.
    pub first_difference: Option<String>,
}

/// Replay `journal` under the given setup and say whether the loop takes the same steps.
pub fn verify(journal: &Path, specs: &[ToolSpecView], setup: &Setup, mode: Mode, calls: Calls, model: &str, limits: Limits)
              -> Result<Report, String> {
    let recorded = Journal::read(journal).map_err(|e| e.to_string())?;
    let steps: Vec<Step> = recorded.iter().filter_map(step_of).collect();
    if !steps.iter().any(|s| matches!(s, Step::Task(..))) {
        return Err("the journal holds no task".to_string());
    }
    let scratch = std::env::temp_dir().join(format!("nibux-verify-{}-{}", std::process::id(), REPLAYS.fetch_add(1, Ordering::SeqCst)));
    let _ = std::fs::remove_dir_all(&scratch);
    let mut replayed = Journal::create(&scratch, "verify", recorded[0].data["header"].clone(), Redactor::none()).map_err(|e| e.to_string())?;
    let answers = Recorded { answers: RefCell::new(recorded.iter().filter_map(answer_of).collect()) };
    let mut tools = RecordedTools { specs: specs.to_vec(), results: results_of(&recorded, specs, setup.keeps_plan, calls) };
    let answers_of = |kind: Kind| recorded.iter().filter(|e| e.kind == kind).filter_map(|e| e.data["answer"].as_bool()).collect();
    let mut asker = RecordedAnswers { permissions: answers_of(Kind::Permission), consents: answers_of(Kind::Consent) };
    let consented_before = recorded[0].data["header"]["accept_slow"] == true;
    let rules = Rules::from_json(&recorded[0].data["header"]["rules"])?;
    let mut outcome = Outcome::Cancelled;
    for step in &steps {
        let invoked = step.invoked();
        let (rules, model) = invoked_parts(invoked, &rules, model)?;
        let mut setup = setup.clone();
        setup.sampling.thinking = invoked_thinking(invoked, setup.sampling.thinking);
        let accept_slow = consented_before || invoked["accept_slow"] == true;
        let mut parts = Parts { journal: &mut replayed, transport: &answers, tools: &mut tools, asker: &mut asker, setup,
                                mode, rules, model, limits, calls, cancel: Cancel::new(), accept_slow };
        outcome = match step {
            Step::Task(task, invoked) => crate::run_invoked(task, invoked, &mut parts, &mut |_| {}),
            Step::Compact(invoked) => crate::compact_now(invoked, &mut parts, &mut |_| {}),
        };
    }
    let again = Journal::read(replayed.path()).map_err(|e| e.to_string())?;
    let _ = std::fs::remove_dir_all(&scratch);
    Ok(Report { events: recorded.len(), first_difference: first_difference(&recorded, &again, &outcome) })
}

/// What the replay runs, in the journal's order: each task of the human, and each compaction the person asked for.
enum Step {
    Task(String, Value),
    Compact(Value),
}

impl Step {
    fn invoked(&self) -> &Value {
        match self {
            Step::Task(_, invoked) | Step::Compact(invoked) => invoked,
        }
    }
}

fn step_of(event: &Event) -> Option<Step> {
    match event.kind {
        Kind::User => event.data["text"].as_str().map(|t| Step::Task(t.to_string(), event.data["invoked"].clone())),
        Kind::Request if event.data["asked"] == "/compact" => Some(Step::Compact(event.data["invoked"].clone())),
        _ => None,
    }
}

/// The rules and model of one task: the session's, with what a command added for it (its task's event records it).
fn invoked_parts(invoked: &Value, rules: &Rules, model: &str) -> Result<(Rules, String), String> {
    if invoked.is_null() {
        return Ok((rules.clone(), model.to_string()));
    }
    let added = Rules::from_json(&invoked["rules"])?;
    Ok((rules.clone().then(added), invoked["model"].as_str().unwrap_or(model).to_string()))
}

/// The thinking of one task: the session's, unless its event records a switch (`effort`, and `effort_param` unless
/// it is `server`: nothing asked).
fn invoked_thinking(invoked: &Value, session: Option<Thinking>) -> Option<Thinking> {
    let Some(effort) = invoked.get("effort").and_then(Value::as_str) else { return session };
    let effort = Effort::from_name(effort).ok().flatten()?;
    let param = EffortParam::from_name(invoked["effort_param"].as_str()?).ok()?;
    Some(Thinking { effort, param })
}

/// The first event (after the session's start) that differs between the record and the replay.
fn first_difference(recorded: &[Event], again: &[Event], outcome: &Outcome) -> Option<String> {
    for (a, b) in recorded.iter().zip(again.iter()).skip(1) {
        if a.kind != b.kind || a.data != b.data {
            return Some(format!("event {}: recorded {:?} {}, replayed {:?} {}", a.seq, a.kind, a.data, b.kind, b.data));
        }
    }
    (recorded.len() != again.len()).then(|| format!(
        "the record holds {} events, the replay {} (it ended: {outcome:?})", recorded.len(), again.len()))
}

/// What the transport gave for a recorded turn: its answer, or the failure that ended the task (in its own words).
/// An error the loop itself decided (a stuck task, a turn that is not a call) is not an answer and is not fed back.
fn answer_of(event: &Event) -> Option<Result<Completion, ApiError>> {
    match event.kind {
        Kind::Response => Some(completion_of(event)),
        Kind::Compaction => Some(Ok(Completion { content: text(&event.data["summary"]), tool_calls: Vec::new(), finish: Finish::Stop,
                                                 usage: usage_of(&event.data) })),
        Kind::Error if event.data["what"] == "cancelled" => Some(Err(ApiError::Cancelled)),
        Kind::Error if event.data["from"] == "server" && event.data["slow_plan"].is_object() =>
            SlowPlan::from_body(event.data["slow_plan"].clone()).map(|plan| Err(ApiError::SlowPlan(Box::new(plan)))),
        Kind::Error if event.data["from"] == "server" => Some(Err(ApiError::Said(text(&event.data["what"])))),
        _ => None,
    }
}

fn completion_of(event: &Event) -> Result<Completion, ApiError> {
    let d = &event.data;
    let tool_calls: Vec<ToolCall> = d["calls"].as_array().into_iter().flatten().map(|c| ToolCall {
        id: text(&c["id"]), name: text(&c["name"]), arguments: text(&c["arguments"]) }).collect();
    let finish = match d["finish"].as_str() {
        Some("stop") => Finish::Stop,
        Some("tool_calls") => Finish::ToolCalls,
        Some("length") => Finish::Length,
        Some(other) => Finish::Other(other.to_string()),
        None => if tool_calls.is_empty() { Finish::Stop } else { Finish::ToolCalls },
    };
    Ok(Completion { content: text(&d["content"]), tool_calls, finish, usage: usage_of(d) })
}

fn usage_of(data: &Value) -> Option<Usage> {
    data.get("usage").map(|u| Usage { prompt_tokens: u["prompt"].as_u64().unwrap_or(0), completion_tokens: u["completion"].as_u64().unwrap_or(0) })
}

fn text(v: &Value) -> String {
    v.as_str().unwrap_or("").to_string()
}

/// The recorded results of the calls the RUNNER answered, in order: a call a permission allowed, and a call to a name
/// no spec declares (the loop hands it to the runner without a decision, design page §30) — unless the loop answered
/// it itself (arguments that are not JSON, the plan tool, the answer tool).
fn results_of(recorded: &[Event], specs: &[ToolSpecView], keeps_plan: bool, calls: Calls) -> VecDeque<(String, bool)> {
    let decided: Vec<&Value> = recorded.iter().filter(|e| e.kind == Kind::Permission).map(|e| &e.data["call"]).collect();
    let ran: Vec<&Value> = recorded.iter().filter(|e| e.kind == Kind::Permission)
        .filter(|e| e.data["verdict"] == "allow" || e.data["answer"] == json!(true)).map(|e| &e.data["call"]).collect();
    let undeclared: Vec<&Value> = recorded.iter().filter(|e| e.kind == Kind::Response).flat_map(|e| e.data["calls"].as_array().into_iter().flatten())
        .filter(|c| !decided.contains(&&c["id"]) && runner_answers(c, specs, keeps_plan, calls)).map(|c| &c["id"]).collect();
    recorded.iter().filter(|e| e.kind == Kind::ToolResult && (ran.contains(&&e.data["call"]) || undeclared.contains(&&e.data["call"])))
        .map(|e| (text(&e.data["output"]), e.data["is_error"].as_bool().unwrap_or(false))).collect()
}

/// Whether a recorded call without a decision went to the runner: a name no spec declares, not one the loop answers.
fn runner_answers(call: &Value, specs: &[ToolSpecView], keeps_plan: bool, calls: Calls) -> bool {
    let name = call["name"].as_str().unwrap_or("");
    serde_json::from_str::<Value>(call["arguments"].as_str().unwrap_or("")).is_ok()
        && !specs.iter().any(|s| s.name == name)
        && !(name == "plan" && keeps_plan)
        && !(name == "answer" && calls == Calls::Required)
}

struct Recorded {
    answers: RefCell<VecDeque<Result<Completion, ApiError>>>,
}

impl Transport for Recorded {
    fn complete(&self, _request: &Request, _on_delta: &mut dyn FnMut(&Delta), _cancel: &Cancel) -> Result<Completion, ApiError> {
        self.answers.borrow_mut().pop_front()
            .unwrap_or_else(|| Err(ApiError::Protocol("the replay asked for an answer the record does not hold".to_string())))
    }
}

struct RecordedTools {
    specs: Vec<ToolSpecView>,
    results: VecDeque<(String, bool)>,
}

impl ToolRunner for RecordedTools {
    fn specs(&self) -> Vec<ToolSpecView> {
        self.specs.clone()
    }
    fn run(&mut self, name: &str, _arguments: &Value) -> (String, bool) {
        self.results.pop_front().unwrap_or_else(|| (format!("{name}: the record holds no result for this call"), true))
    }
}

/// The person's recorded answers: to the tool calls, and to a very slow plan.
struct RecordedAnswers {
    permissions: VecDeque<bool>,
    consents: VecDeque<bool>,
}

impl Asker for RecordedAnswers {
    fn ask(&mut self, _tool: &str, _arguments: &str, _rule: &str) -> bool {
        self.permissions.pop_front().unwrap_or(false)
    }
    fn slow_plan(&mut self, _plan: &SlowPlan) -> bool {
        self.consents.pop_front().unwrap_or(false)
    }
}
