//! What the chat's built-in commands ask of a session (design page §14): to compact now, to run a task of
//! nibux's own with the read tools only (`/init`), to start a new journal (`/clear`), to switch the model or the
//! effort; and what they read of it.
use super::{session_name, switch, Current, Prepared, Session};
use crate::args::Options;
use nibux_api::{Cancel, Effort, Thinking};
use nibux_journal::Journal;
use nibux_loop::{Asker, LoopEvent, Outcome, ToolRunner};
use nibux_memory::Catalogue;
use nibux_permissions::{Effect, Rule, Rules, Verdict};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

/// Nobody is asked during a compaction: it calls no tool.
struct NoOne;

impl Asker for NoOne {
    fn ask(&mut self, _tool: &str, _arguments: &str, _rule: &str) -> bool {
        false
    }
    fn slow_plan(&mut self, _plan: &nibux_api::SlowPlan) -> bool {
        false
    }
}

impl Session {
    /// The header this session's journal began with.
    pub(crate) fn header(&self) -> &Value {
        &self.header
    }

    /// The project's directory.
    pub(crate) fn project(&self) -> &Path {
        &self.project
    }

    /// The instruction files, commands and skills read at the start.
    pub(crate) fn catalogue(&self) -> Option<&Catalogue> {
        self.tools.catalogue.as_ref()
    }

    /// The model and effort the header records (`current` is what the next tasks run with).
    pub(crate) fn recorded(&self) -> &Current {
        &self.recorded
    }

    /// Compact the conversation now (`/compact`): the loop's compaction, recorded as a compaction event; a switch in
    /// force is recorded with it, as with a task.
    pub(crate) fn compact(&mut self, options: &Options, cancel: Cancel, on_event: &mut dyn FnMut(&LoopEvent)) -> Outcome {
        let task = self.own_task(String::new(), self.rules.clone(), Value::Null);
        self.with_parts(&task, options, cancel, &mut NoOne, |parts| nibux_loop::compact_now(&task.invoked, parts, on_event))
    }

    /// A task of nibux's own (`/init`) run with the read tools only: every tool that writes or runs a process is denied
    /// by a rule for this task, whatever the mode; its event records the rules and its `name`, so a replay runs it so.
    pub(crate) fn run_reading(&mut self, text: &str, name: &str, options: &Options, cancel: Cancel, asker: &mut dyn Asker,
                              on_event: &mut dyn FnMut(&LoopEvent)) -> Outcome {
        let denied = self.reads_only(name);
        let invoked = json!({"name": name, "rules": denied.to_json(), "model": self.current.model});
        let task = self.own_task(text.to_string(), self.rules.clone().then(denied), invoked);
        self.run_prepared(&task, options, cancel, asker, on_event)
    }

    /// A task with the model and thinking in force, its switch recorded.
    fn own_task(&self, text: String, rules: Rules, invoked: Value) -> Prepared {
        Prepared { text, rules, model: self.current.model.clone(), invoked: switch::invoked(invoked, &self.recorded, &self.current),
                   thinking: self.current.thinking }
    }

    /// A deny rule for each tool of the session that does more than read (the `agent` tool included).
    fn reads_only(&self, name: &str) -> Rules {
        let agents = nibux_agents::spec(self.tools.agents());
        let source = format!("built-in {name} (reads only)");
        Rules(self.tools.specs().into_iter().chain(agents).filter(|s| s.effect != Effect::ReadsOnly).enumerate()
            .map(|(index, s)| Rule { tool: s.name, pattern: "*".to_string(), verdict: Verdict::Deny, source: source.clone(), index })
            .collect())
    }

    /// Start a new journal (`/clear`): the same header with the model and effort in force, naming the journal it
    /// follows; a new conversation, the nested instruction files given again. The old journal's path is given back.
    pub(crate) fn clear(&mut self) -> Result<PathBuf, String> {
        let mut header = switch::in_force(&self.header, &self.recorded, &self.current);
        header["follows"] = json!(self.name);
        let name = session_name(&self.project);
        let journal = Journal::create(&self.project, &name, header.clone(), self.redactor.clone()).map_err(|e| e.to_string())?;
        let old = std::mem::replace(&mut self.journal, journal).path().to_path_buf();
        (self.name, self.header, self.children, self.recorded) = (name, header, 0, self.current.clone());
        self.setup.sampling.thinking = self.current.thinking;
        self.tools.catalogue = self.tools.catalogue.as_ref().map(Catalogue::unseen);
        Ok(old)
    }

    /// Switch the effort of the next tasks (`/effort`): `None` is the server's own (nothing sent). The way it is sent
    /// is the session's when it has one, else resolved as at a start (`effort.rs`); what that says is given back.
    pub(crate) fn switch_effort(&mut self, options: &Options, effort: Option<Effort>) -> Option<String> {
        let Some(effort) = effort else {
            self.current.thinking = None;
            return None;
        };
        if let Some(param) = self.current.thinking.or(self.recorded.thinking).map(|t| t.param) {
            self.current.thinking = Some(Thinking { effort, param });
            return None;
        }
        let asked = Options { effort: Some(effort), model: Some(self.current.model.clone()), ..options.clone() };
        let entry = asked.effort_param.is_none().then(|| crate::listed::entry(&self.transport, &self.current.model));
        let resolved = crate::effort::resolve(&asked, entry.as_ref());
        self.current.thinking = resolved.thinking;
        resolved.note
    }
}
