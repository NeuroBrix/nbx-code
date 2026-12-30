//! The end of a task against its plan: a model that says it is about to do the next step, and calls nothing, has not
//! finished. Its first stop with an unfinished plan is told to it and the task goes on; the second ends the task as
//! stuck, never as done.
use crate::{events, repeat, RepeatRule};
use nibux_journal::{Event, Kind};
use serde_json::Value;
use std::collections::HashMap;

/// What follows an answer that ends the task while its plan is unfinished (derived from the journal, like the repeat
/// note, so a replay rebuilds it).
pub(crate) const PLAN_NOTE: &str = "You ended your turn without a tool call, but your plan still has unfinished steps. If work \
remains, make the next tool call now; if it is finished, update the plan with every step done; if something blocks you, say what.";

/// Where the last answer that would end the task leaves it.
#[derive(Debug, Clone, PartialEq)]
pub enum Stop {
    /// The task may end: no plan, a finished one, or one never begun (a task can be to write a plan) told once already.
    Ends,
    /// The plan is unfinished: the model is being told, once a task.
    Told,
    /// It was told and stopped again with work begun and not finished; the words say on which step.
    Stuck(String),
}

struct Stops {
    /// The events (an answer, or the result of the `answer` call) the model reads with the note after them.
    told: Vec<(usize, u64)>,
    last: Stop,
}

fn stops(all: &[Event], rule: RepeatRule) -> Stops {
    let mut stops = Stops { told: Vec::new(), last: Stop::Ends };
    if !rule.plan_held {
        return stops;
    }
    let (mut plan, mut told, mut empties) = (Value::Null, false, 0);
    let mut answers: HashMap<String, String> = HashMap::new();      // the `answer` calls (calls required): id, arguments
    for (at, event) in all.iter().enumerate() {
        let words = match event.kind {
            Kind::User => {                                         // the plan of another task says nothing of this one
                (plan, told, empties) = (Value::Null, false, 0);
                continue;
            }
            Kind::Plan => {
                plan = event.data.clone();
                continue;
            }
            Kind::Response if !events::call_ids(&event.data).is_empty() => {
                for call in event.data["calls"].as_array().into_iter().flatten().filter(|c| c["name"] == "answer") {
                    answers.insert(text(&call["id"]), text(&call["arguments"]));
                }
                continue;
            }
            Kind::Response if event.data["finish"] == "length" => continue,      // cut: another end, said by its name
            Kind::Response if events::is_empty_answer(&event.data) => {
                empties += 1;
                if empties == 1 {
                    continue;                                       // told by the empty answer's own note
                }
                String::new()
            }
            Kind::Response => text(&event.data["content"]),
            Kind::ToolResult if event.data["is_error"] == false => match answers.get(&text(&event.data["call"])) {
                Some(arguments) => serde_json::from_str::<Value>(arguments).map(|a| text(&a["text"])).unwrap_or_default(),
                None => continue,
            },
            _ => continue,
        };
        stops.last = match unfinished(&plan) {
            None => Stop::Ends,
            Some(_) if !told => {
                told = true;
                stops.told.push((at, event.seq));
                Stop::Told
            }
            Some(_) if !begun(&plan) => Stop::Ends,
            Some(step) => Stop::Stuck(stuck_words(step, &words)),
        };
    }
    stops
}

/// The step the plan is at: the one `doing`, else the first not done; `None` for no plan or a finished one.
fn unfinished(plan: &Value) -> Option<&Value> {
    let items = plan["items"].as_array()?;
    items.iter().find(|i| i["status"] == "doing").or_else(|| items.iter().find(|i| i["status"] != "done"))
}

fn begun(plan: &Value) -> bool {
    plan["items"].as_array().into_iter().flatten().any(|i| i["status"] != "pending")
}

fn stuck_words(step: &Value, words: &str) -> String {
    let said = match words.trim() {
        "" => String::new(),
        words => format!("; its last words: {}", repeat::cut(words)),
    };
    format!("the model stopped twice with its plan unfinished ([{}] {}): the task is not done{said}",
            text(&step["status"]), repeat::cut(&text(&step["text"])))
}

fn text(value: &Value) -> String {
    value.as_str().unwrap_or("").to_string()
}

/// Whether the answer that just came ends the task, from the journal's events.
pub fn standing_stop(all: &[Event], rule: RepeatRule) -> Stop {
    stops(all, rule).last
}

/// The events followed by the note. One right before a failure or a new message of the human was never told: the task
/// had ended there (a required call that did not come, the turn limit).
pub(crate) fn told(all: &[Event], rule: RepeatRule) -> Vec<u64> {
    let ended = |at: usize| all.get(at + 1).is_some_and(|next| matches!(next.kind, Kind::User | Kind::Error));
    stops(all, rule).told.into_iter().filter(|(at, _)| !ended(*at)).map(|(_, seq)| seq).collect()
}
