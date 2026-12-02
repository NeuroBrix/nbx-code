//! The `agent` tool in a session (design page §30): the session's tools with one more, whose call brick 12 runs as a
//! child on its own journal. What the child needs of the parent — transport, asker, setup, mode, rules, limits, header —
//! is the session's; this module only hands it over.
use crate::session::Tools;
use nibux_agents::{dispatch, journal_name, order, Child, Place, TOOL};
use nibux_api::{Cancel, Transport};
use nibux_context::Setup;
use nibux_journal::{Event, Journal, Kind, Redactor};
use nibux_loop::{Asker, Calls, Limits, ToolRunner, ToolSpecView};
use nibux_permissions::{Mode, Rules};
use serde_json::Value;
use std::cell::RefCell;
use std::path::{Path, PathBuf};

/// One asker for the parent and its children: a question of a child still goes to the person.
pub(crate) struct SharedAsker<'c, 'a>(pub(crate) &'c RefCell<&'a mut dyn Asker>);

impl Asker for SharedAsker<'_, '_> {
    fn ask(&mut self, tool: &str, arguments: &str, rule: &str) -> bool {
        self.0.borrow_mut().ask(tool, arguments, rule)
    }
    fn slow_plan(&mut self, plan: &nibux_api::SlowPlan) -> bool {
        self.0.borrow_mut().slow_plan(plan)
    }
}

/// What a child takes from the parent session and its task.
pub(crate) struct Parent<'c, 'a> {
    pub(crate) project: &'c Path,
    pub(crate) session: &'c str,
    /// The parent's journal: the `agent` call's id is in the permission event just written for it.
    pub(crate) journal: PathBuf,
    pub(crate) header: &'c Value,
    pub(crate) redactor: &'c Redactor,
    pub(crate) transport: &'c dyn Transport,
    pub(crate) asker: &'c RefCell<&'a mut dyn Asker>,
    pub(crate) setup: Setup,
    pub(crate) mode: Mode,
    pub(crate) rules: Rules,
    pub(crate) model: String,
    pub(crate) limits: Limits,
    pub(crate) calls: Calls,
    pub(crate) cancel: Cancel,
    /// How many children this session has started (the next one is numbered after it).
    pub(crate) children: &'c mut u32,
}

/// The session's tools and the `agent` tool, when the session has subagents.
pub(crate) struct WithAgents<'c, 'a> {
    pub(crate) tools: &'c mut Tools,
    pub(crate) parent: Parent<'c, 'a>,
}

impl ToolRunner for WithAgents<'_, '_> {
    fn specs(&self) -> Vec<ToolSpecView> {
        self.tools.specs().into_iter().chain(nibux_agents::spec(self.tools.agents())).collect()
    }
    fn run(&mut self, name: &str, arguments: &Value) -> (String, bool) {
        if name != TOOL || self.tools.agents().is_empty() {
            return self.tools.run(name, arguments);
        }
        let parent = &mut self.parent;
        self.tools.hooked(name, arguments, |tools| agent_call(tools, parent, arguments))
    }
}

/// One `agent` call: the order read, its place made, the child run with the session's tools seen as a child's.
fn agent_call(tools: &mut Tools, parent: &mut Parent, arguments: &Value) -> (String, bool) {
    let ordered = match order(arguments, tools.agents(), &tools.specs(), &parent.model) {
        Ok(ordered) => ordered,
        Err(why) => return (format!("error: {why}"), true),
    };
    *parent.children += 1;
    let number = *parent.children;
    let place = match Place::make(ordered.agent.isolation, parent.project, &format!("{}-a{number}", parent.session)) {
        Ok(place) => place,
        Err(why) => return (format!("error: the subagent {}: {why}", ordered.agent.name), true),
    };
    let root = place.root().to_path_buf();
    let mut asker = SharedAsker(parent.asker);
    let child = Child { project: parent.project, parent: parent.session.to_string(), call: call_id(&parent.journal),
                        name: journal_name(parent.session, number, &ordered.agent.name), header: parent.header.clone(),
                        redactor: parent.redactor.clone(), transport: parent.transport, asker: &mut asker, setup: parent.setup.clone(),
                        mode: parent.mode, rules: parent.rules.clone(), limits: parent.limits, calls: parent.calls,
                        cancel: parent.cancel.clone(), accept_slow: parent_consented(parent, &ordered.model) };
    tools.as_child(&root, |tools| dispatch(&ordered, place, child, tools))
}

/// Whether the parent consented to a very slow plan of the child's model: before the session (its header in force, for
/// every model), or a yes in its journal for that model. A child on another model is asked itself.
fn parent_consented(parent: &Parent, model: &str) -> bool {
    consented_before_or_for(parent.header, Journal::read(&parent.journal).unwrap_or_default().as_slice(), model)
}

fn consented_before_or_for(header: &Value, events: &[Event], model: &str) -> bool {
    header["accept_slow"] == true || nibux_loop::slow_plan_consented(events, model)
}

/// The id of the `agent` call being run: the last permission event of the parent's journal names it.
fn call_id(journal: &Path) -> String {
    Journal::read(journal).ok().and_then(|events| events.iter().rev().find(|e| e.kind == Kind::Permission && e.data["tool"] == TOOL)
        .and_then(|e| e.data["call"].as_str().map(str::to_string))).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::consented_before_or_for;
    use nibux_journal::{Event, Kind};
    use serde_json::{json, Value};

    fn consent(model: &str, answer: bool) -> Event {
        Event { seq: 3, t_ms: 0, kind: Kind::Consent, data: json!({"answer": answer, "model": model}) }
    }

    #[test]
    fn a_child_takes_the_parents_yes_for_its_own_model_only_and_a_consent_given_before_for_every_model() {
        let events = [consent("acme/big-32b", true), consent("acme/no-8b", false)];
        assert!(consented_before_or_for(&Value::Null, &events, "acme/big-32b"));
        assert!(!consented_before_or_for(&Value::Null, &events, "acme/other-70b"), "another model is asked itself");
        assert!(!consented_before_or_for(&Value::Null, &events, "acme/no-8b"), "a no is not a consent");
        assert!(consented_before_or_for(&json!({"accept_slow": true}), &[], "acme/other-70b"));
    }
}
