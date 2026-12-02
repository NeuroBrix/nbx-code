//! One child run: its journal, its loop, its one result back to the parent.
use crate::bound::cut;
use crate::{Filtered, Order, Place};
use nibux_api::{Cancel, Transport};
use nibux_context::Setup;
use nibux_journal::{Journal, Redactor};
use nibux_loop::{Asker, Calls, Limits, Outcome, Parts, ToolRunner};
use nibux_memory::Isolation;
use nibux_permissions::{Mode, Rules};
use serde_json::{json, Value};
use std::path::Path;

/// What a child runs with: the parent's pieces.
pub struct Child<'a> {
    /// The parent's project: the child's journal goes to its `.nibux/sessions/`.
    pub project: &'a Path,
    /// The parent session's name and the id of the `agent` call (both recorded in the child's header).
    pub parent: String,
    pub call: String,
    /// The child journal's name (`journal_name`).
    pub name: String,
    /// The parent's header: the child's is it, with its own model, rules and `subagent`.
    pub header: Value,
    pub redactor: Redactor,
    pub transport: &'a dyn Transport,
    pub asker: &'a mut dyn Asker,
    /// The parent's setup: the child keeps its memory, budget and plan; its instructions are the definition's prompt.
    pub setup: Setup,
    pub mode: Mode,
    pub rules: Rules,
    pub limits: Limits,
    pub calls: Calls,
    pub cancel: Cancel,
    /// The parent's consent to a very slow plan (given before, or a yes in its journal for the child's model): the
    /// child does not ask again, and its header records it so its journal replays alone.
    pub accept_slow: bool,
}

/// `<parent>-a<N>-<agent>`, a plugin's `:` (and anything but letters, digits, `-`, `_`) made `-`.
pub fn journal_name(parent: &str, number: u32, agent: &str) -> String {
    let plain: String = agent.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '-' }).collect();
    format!("{parent}-a{number}-{plain}")
}

/// Run the ordered child to its end; its outcome, the journal and the place's fate as ONE tool result.
pub fn dispatch(order: &Order, place: Place, child: Child, tools: &mut dyn ToolRunner) -> (String, bool) {
    let Child { project, parent, call, name, mut header, redactor, transport, asker, mut setup, mode, rules, limits, calls, cancel, accept_slow } = child;
    header["model"] = json!(order.model);
    header["rules"] = rules.to_json();
    header["subagent"] = record(order, &parent, &call, &place);
    if accept_slow {
        header["accept_slow"] = json!(true);
    }
    let shown = format!(".nibux/sessions/{name}.jsonl");
    let mut journal = match Journal::create(project, &name, header, redactor) {
        Ok(journal) => journal,
        Err(e) => return (format!("error: the subagent {}'s journal could not be made: {e}", order.agent.name), true),
    };
    setup.instructions = order.agent.prompt.clone();
    let mut filtered = Filtered::new(tools, order.tools.clone());
    let mut parts = Parts { journal: &mut journal, transport, tools: &mut filtered, asker, setup, mode, rules, model: order.model.clone(),
                            limits, calls, cancel, accept_slow };
    let outcome = nibux_loop::run(&order.task, &mut parts, &mut |_| {});
    let (mut text, is_error) = result_of(&order.agent.name, &outcome, &shown);
    text.push('\n');
    text.push_str(&place.close());
    (text.trim_end().to_string(), is_error)
}

/// What the child's header records of its order.
fn record(order: &Order, parent: &str, call: &str, place: &Place) -> Value {
    let a = &order.agent;
    json!({"name": a.name, "file": a.file.display().to_string(), "prompt": a.prompt, "tools": order.tools, "model": order.model,
           "parent": parent, "call": call,
           "isolation": if a.isolation == Isolation::Worktree { "worktree" } else { "none" },
           "worktree": place.worktree().map(|p| p.display().to_string())})
}

/// A child's outcome as the parent's tool result: the answer (cut at the tools' bound), or an error with the outcome
/// by name; the journal named.
pub fn result_of(agent: &str, outcome: &Outcome, journal: &str) -> (String, bool) {
    let (name, words) = match outcome {
        Outcome::Done(answer) => return (format!("{}\n[subagent {agent}: done, journal {journal}]", cut(answer.clone())), false),
        Outcome::Cut(why) => ("cut", why.clone()),
        Outcome::TurnLimit(n) => ("turn_limit", format!("the task did not end in {n} turns")),
        Outcome::Stuck(why) => ("stuck", why.clone()),
        Outcome::Failed(why) => ("failed", why.clone()),
        Outcome::Cancelled => ("cancelled", "the task was cancelled".to_string()),
        Outcome::NeedsConsent(why) => ("needs_consent", why.clone()),
    };
    (format!("error: the subagent {agent} ended {name}: {}\n[subagent {agent}: {name}, journal {journal}]", cut(words)), true)
}
