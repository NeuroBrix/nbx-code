//! The repeat rule: the same call, or the same cycle of calls, giving the same results, several times in a row.
use nibux_journal::{Event, Kind};
use nibux_permissions::is_refusal;
use std::collections::{HashMap, HashSet};

/// The rule itself: the second lap (the same call, or the same cycle of calls, again) is told to the model, the third
/// ends the task.
const TOLD_AT: usize = 2;
const STUCK_AT: usize = 3;

/// The turns in a row whose calls were refused, nothing new learned between them, that end the task.
const REFUSED_AT: usize = 3;

/// What follows a repeated result in the message the model reads (the journal keeps the result as it was).
pub(crate) const NOTE: &str = "\n[The same call gave the same result just before: repeating it will give nothing new. \
Do something else, or end the task.]";

/// The same, after the second lap of a cycle of several calls.
pub(crate) const CYCLE_NOTE: &str = "\n[These last calls repeat the ones before them with the same results: going round \
again will give nothing new. Do something else, or end the task.]";

/// How the rule tells two calls' arguments apart. A session records it in its header; a header without it is
/// `AsWritten` (the sessions written before 2026-11-30), so a recorded session replays as it ran.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RepeatBy {
    /// The arguments' text as the server gave it: other spacing, another call.
    AsWritten,
    /// The arguments' JSON value: spacing and key order do not count (arguments that are not JSON: as written).
    Value,
}

/// The rule's settings, one value. A session records them in its header (`repeat_by`, `repeat_cycle`); a header
/// without them is the rule as it ran before: `AsWritten`, only the same call in a row (a cycle of 1), refusals not
/// counted (`refusals_stop`), a plan left unfinished taken for a finished task (`plan_held`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RepeatRule {
    pub by: RepeatBy,
    /// The longest cycle of calls the rule catches (1: only the same call in a row).
    pub longest_cycle: usize,
    /// Whether turns of refused calls end the task (`standing_refusals`).
    pub refusals_stop: bool,
    /// Whether a task may end while its plan is unfinished (`standing_stop`): `true`, it may not.
    pub plan_held: bool,
}

impl RepeatRule {
    /// The rule a new session runs with.
    pub const NEW: RepeatRule = RepeatRule { by: RepeatBy::Value, longest_cycle: 3, refusals_stop: true, plan_held: true };
}

/// Where the task stands with respect to the rule.
#[derive(Debug, Clone, PartialEq)]
pub enum Repeat {
    No,
    /// The last call (or cycle of calls) repeated the one before: the model is being told.
    Told,
    /// The task is stuck; the words say on which call (or calls).
    Stuck(String),
}

/// A completed call: tool, arguments (as `compared` gives them), result, error or not.
type Done = (String, String, String, bool);

/// A cycle the last calls go round: how many calls in it, how many laps in a row.
#[derive(Clone, Copy)]
struct Cycle {
    calls: usize,
    laps: usize,
}

struct Runs {
    /// The tool results (by event sequence) that end a second lap or more, with the note the model reads after them.
    told: HashMap<u64, &'static str>,
    /// The completed calls since the last message of the human, in order.
    done: Vec<Done>,
}

fn runs(events: &[Event], rule: RepeatRule) -> Runs {
    let mut asked: HashMap<String, (String, String)> = HashMap::new();
    let mut runs = Runs { told: HashMap::new(), done: Vec::new() };
    for event in events {
        match event.kind {
            Kind::User => runs.done.clear(),
            Kind::Response => for call in event.data["calls"].as_array().into_iter().flatten() {
                asked.insert(text(&call["id"]), (text(&call["name"]), compared(&text(&call["arguments"]), rule.by)));
            },
            Kind::ToolResult => {
                let Some((name, arguments)) = asked.get(&text(&event.data["call"])).cloned() else { continue };
                runs.done.push((name, arguments, text(&event.data["output"]), event.data["is_error"].as_bool().unwrap_or(false)));
                if let Some(cycle) = cycle(&runs.done, rule.longest_cycle) {
                    runs.told.insert(event.seq, if cycle.calls == 1 { NOTE } else { CYCLE_NOTE });
                }
            }
            _ => {}
        }
    }
    runs
}

/// The shortest cycle (1 call: the same call in a row) the last calls have gone round at least twice. A cycle longer than
/// the calls made divided by `TOLD_AT` cannot have gone round twice: the search stops there, whatever `longest` says
/// (on replay it comes from a journal's header).
fn cycle(done: &[Done], longest: usize) -> Option<Cycle> {
    (1..=longest.min(done.len() / TOLD_AT)).map(|calls| Cycle { calls, laps: laps(done, calls) }).find(|c| c.laps >= TOLD_AT)
}

/// How many times in a row the last `calls` completed calls came, each lap equal to the one after it.
fn laps(done: &[Done], calls: usize) -> usize {
    let n = done.len();
    if n < calls {
        return 0;
    }
    let last = &done[n - calls..];
    let mut laps = 1;
    while n >= (laps + 1) * calls && done[n - (laps + 1) * calls..n - laps * calls] == *last {
        laps += 1;
    }
    laps
}

/// What a stuck task says: the call (or the cycle's calls, in order) and how many times.
fn stuck_words(done: &[Done], cycle: Cycle) -> String {
    let named: Vec<String> = done[done.len() - cycle.calls..].iter().map(|d| format!("{} {}", d.0, d.1)).collect();
    if cycle.calls == 1 {
        return format!("the model made the same call {} times in a row with the same result ({}): the task is stuck", cycle.laps, named[0]);
    }
    format!("the model went round the same {} calls {} times with the same results ({}): the task is stuck",
            cycle.calls, cycle.laps, named.join(", "))
}

/// The arguments as the rule compares them. `Value`: JSON re-written in one form (no spacing, keys in order: the map
/// of serde_json without `preserve_order` is sorted), so a server passing on the model's own spacing changes nothing;
/// arguments that are not JSON compare as written. The journal keeps them as written either way.
fn compared(written: &str, by: RepeatBy) -> String {
    match by {
        RepeatBy::AsWritten => written.to_string(),
        RepeatBy::Value => serde_json::from_str::<serde_json::Value>(written).map(|v| v.to_string()).unwrap_or_else(|_| written.to_string()),
    }
}

fn text(value: &serde_json::Value) -> String {
    value.as_str().unwrap_or("").to_string()
}

/// Where the task stands, from the journal's events.
pub fn standing_repeat(events: &[Event], rule: RepeatRule) -> Repeat {
    let done = runs(events, rule).done;
    match cycle(&done, rule.longest_cycle) {
        Some(cycle) if cycle.laps >= STUCK_AT => Repeat::Stuck(stuck_words(&done, cycle)),
        Some(_) => Repeat::Told,
        None => Repeat::No,
    }
}

/// Why the task ends on its refusals, if it does: `REFUSED_AT` turns in a row asked for calls that were refused (by the
/// permissions, or by the read-only level) and nothing new was learned meanwhile. A call that succeeds with a result
/// not seen in the task starts the count again; reading the same thing again, updating the plan, or another error
/// does not. Turns are counted, not calls: refusals of one turn are read by the model together.
pub fn standing_refusals(events: &[Event], rule: RepeatRule) -> Option<String> {
    if !rule.refusals_stop {
        return None;
    }
    let mut asked: HashMap<String, (String, String)> = HashMap::new();
    let mut seen: HashSet<(String, String, String)> = HashSet::new();
    let (mut turns, mut counted, mut last) = (0, false, String::new());
    for event in events {
        match event.kind {
            Kind::User => {
                seen.clear();
                turns = 0;
            }
            Kind::Response => {
                counted = false;
                for call in event.data["calls"].as_array().into_iter().flatten() {
                    asked.insert(text(&call["id"]), (text(&call["name"]), compared(&text(&call["arguments"]), rule.by)));
                }
            }
            Kind::ToolResult => {
                let Some((name, arguments)) = asked.get(&text(&event.data["call"])).cloned() else { continue };
                let output = text(&event.data["output"]);
                if event.data["is_error"].as_bool().unwrap_or(false) {
                    if is_refusal(&name, &output) {
                        turns += usize::from(!counted);
                        counted = true;
                        last = format!("{name} {arguments}: {}", output.trim());
                    }
                } else if name != "plan" && seen.insert((name, arguments, output)) {
                    turns = 0;
                    counted = false;
                }
            }
            _ => {}
        }
    }
    (turns >= REFUSED_AT).then(|| format!("the model asked {turns} turns in a row for calls this session refuses, the last one {}: \
                                           the task needs what this session does not allow", cut(&last)))
}

/// The start of a text, for a line a person reads.
pub(crate) fn cut(text: &str) -> String {
    const MOST: usize = 400;
    match text.char_indices().nth(MOST) {
        Some((at, _)) => format!("{}...", &text[..at]),
        None => text.to_string(),
    }
}

/// The tool results the model reads with a note, and the note.
pub(crate) fn told(events: &[Event], rule: RepeatRule) -> HashMap<u64, &'static str> {
    runs(events, rule).told
}
