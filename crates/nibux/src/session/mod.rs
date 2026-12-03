//! One session: the bricks assembled for `exec` and `chat` (shown by `headless` and `chat`), and for `verify`.
use crate::args::{Options, Resume};
use crate::subagents::{Parent, SharedAsker, WithAgents};
use std::cell::RefCell;
use nibux_api::{Cancel, HttpTransport, Thinking};
use crate::recorded::Fixed;
use nibux_context::Setup;
use nibux_journal::{Journal, Redactor};
use nibux_memory::{Catalogue, Invocation};
use nibux_loop::{Asker, Limits, LoopEvent, Outcome, Parts};
use nibux_hooks::{Answer, Hooks};
use nibux_permissions::{Rule, Rules, Verdict};
use nibux_sandbox::Level;
use serde_json::{json, Value};
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

mod asked;
mod begin;
mod config;
mod switch;
mod tools;
mod verify;

pub(crate) use config::config_text;
pub(crate) use tools::Tools;
pub(crate) use verify::verify;
pub(crate) use switch::Current;


const INSTRUCTIONS: &str = "You are NBX Code, a coding agent working in the user's project directory. Use the tools to \
read, change and run things; keep a plan with the plan tool for a task of several steps; when the task is done, answer \
in plain text what you did. A tool result that starts with an error tells you what to change.";


/// The allow rules a command's `allowed-tools` (`tool` or `tool(pattern)`) adds for its task (design page §27).
fn command_rules(invocation: &Invocation) -> Rules {
    let source = format!("command /{} allowed-tools", invocation.name);
    Rules(invocation.allowed_tools.iter().enumerate().map(|(index, item)| {
        let (tool, pattern) = match item.split_once('(') {
            Some((tool, rest)) => (tool.trim(), rest.trim_end_matches(')').trim()),
            None => (item.trim(), "*"),
        };
        Rule { tool: tool.to_string(), pattern: pattern.to_string(), verdict: Verdict::Allow, source: source.clone(), index }
    }).collect())
}

/// How many times a Stop hook may send the model back for one task (design page §31).
const STOP_ROUNDS: u32 = 3;

/// A task ready for the loop: its text, its rules and model, and what its event records of how it was made (§27, §31).
struct Prepared {
    text: String,
    rules: Rules,
    model: String,
    invoked: Value,
    thinking: Option<Thinking>,
}

impl Prepared {
    /// The task a Stop hook sends back (§31): the hook's words, the same rules and model; recorded with `stop_round`.
    fn continued(&self, why: &str, round: u32) -> Prepared {
        let mut invoked = if self.invoked.is_null() { json!({"name": "stop hook", "rules": [], "model": self.model}) } else { self.invoked.clone() };
        invoked["stop_round"] = json!(round);
        Prepared { text: format!("A Stop hook says the task is not finished:\n{why}"), rules: self.rules.clone(), model: self.model.clone(), invoked,
                   thinking: self.thinking }
    }
}

/// The SessionStart hooks, run once (§31): the lines they said, or the session refused by name.
pub(super) fn session_started(hooks: &Hooks) -> Result<Vec<String>, String> {
    match hooks.session_start() {
        Answer::Block(why) => Err(format!("a SessionStart hook refused the session: {why}")),
        Answer::Go(lines) => Ok(lines),
    }
}

/// The setup with what the SessionStart hooks said (from them at the start; from the header in `verify`).
pub(super) fn with_started(mut setup: Setup, lines: &[String]) -> Setup {
    if !lines.is_empty() {
        let said = format!("SessionStart hooks said:\n{}", lines.join("\n"));
        setup.memory = Some(match setup.memory.take() {
            Some(memory) => format!("{memory}\n\n{said}"),
            None => said,
        });
    }
    setup
}

pub(super) fn level_name(level: Level) -> &'static str {
    match level {
        Level::ReadOnly => "read-only",
        Level::Project => "project",
    }
}

/// The setup of a session; what its header fixes (`Fixed`) comes from its options when new, from its header in `verify`.
pub(super) fn setup(options: &Options, catalogue: &Catalogue, fixed: Fixed) -> Setup {
    Setup { instructions: INSTRUCTIONS.to_string(), memory: catalogue.system_text(),
            tools: Vec::new(), budget_tokens: options.context_tokens, reply_tokens: u64::from(options.max_tokens), keeps_plan: options.plan,
            plan_shown: fixed.plan_shown, repeat: fixed.repeat, sampling: fixed.sampling, compact_at: fixed.compact_at }
}

pub(super) fn limits(options: &Options) -> Limits {
    Limits { max_tokens: options.max_tokens, max_turns: options.max_turns }
}


/// Everything a session runs with, assembled once: the sandboxed tools, the transport, the new journal.
pub(crate) struct Session {
    pub(crate) transport: HttpTransport,
    tools: Tools,
    pub(crate) journal: Journal,
    setup: Setup,
    rules: Rules,
    pub(crate) level: &'static str,
    /// What was refused of the MCP servers at start: (server, why) — said by the front door, kept in the header.
    pub(crate) mcp_refused: Vec<(String, String)>,
    /// The hosts not on this machine the MCP servers reached at start, one line each on the screen.
    pub(crate) mcp_remote: Vec<nibux_mcp::Contact>,
    /// A trusted project's servers in force in place of the person's of the same name: said at start.
    pub(crate) mcp_overridden: Vec<nibux_mcp::Override>,
    /// What would travel in clear (`in_clear`): one warning line each, said at start.
    pub(crate) in_clear: Vec<String>,
    /// What a subagent's child takes of the session (design page §30): its project, name, header and redactor, and
    /// how many children it has started.
    project: PathBuf,
    name: String,
    header: Value,
    redactor: Redactor,
    children: u32,
    /// The model and the thinking the header records, and those the next tasks run with (`/model`, `/effort`, a flag
    /// on resume): when they differ, each task's event records the switch (`switch::invoked`).
    recorded: Current,
    pub(crate) current: Current,
    /// The calls mode the session runs with: the setting, else what the server holds (`calls::resolve`), recorded in
    /// the header; a continued session's is its header's.
    pub(crate) calls: nibux_loop::Calls,
}

impl Session {
    /// A new session, or the one `options.resume` names continued on its journal (`resume::resumed` made the options
    /// from its header). `consent`: asks the person whether to trust the project's `.nibux/` (design page §29) —
    /// asked again on a continued session, the content may have changed; `exec` has nobody to ask.
    pub(crate) fn open(options: &Options, consent: &mut dyn FnMut(&str) -> bool) -> Result<Session, String> {
        let base = begin::Base::start(options, consent)?;
        match &options.resume {
            Some(Resume::Journal(journal)) => begin::resumed(base, options, journal),
            _ => begin::new(base, options),
        }
    }

    /// What stops the session's stdio MCP servers from another thread (a second Ctrl-C in chat).
    pub(crate) fn mcp_stopper(&self) -> nibux_mcp::Stopper {
        self.tools.mcp.stopper()
    }

    /// One message of the human, run to its end on this session's journal.
    /// `cancel`: a handle the front door may use to stop the task (Ctrl-C in chat).
    /// When it ends done, the Stop hooks (§31) may send the model back, at most `STOP_ROUNDS` times.
    pub(crate) fn run(&mut self, task: &str, options: &Options, cancel: Cancel, asker: &mut dyn Asker, on_event: &mut dyn FnMut(&LoopEvent)) -> Outcome {
        let first = match self.prepare(task) {
            Ok(prepared) => prepared,
            Err(why) => return Outcome::Failed(why),
        };
        let mut outcome = self.run_prepared(&first, options, cancel.clone(), &mut *asker, &mut *on_event);
        for round in 1..=STOP_ROUNDS + 1 {
            let Outcome::Done(answer) = &outcome else { return outcome };
            let why = match self.tools.hooks.stop(answer) {
                Answer::Go(lines) => {
                    lines.iter().for_each(|line| eprintln!("nibux: {line}"));
                    return outcome;
                }
                Answer::Block(why) => why,
            };
            if round > STOP_ROUNDS {
                return Outcome::Failed(format!("a Stop hook sent the model back {STOP_ROUNDS} times and still says the task is not \
                                                finished ({why}): the task ends here"));
            }
            outcome = self.run_prepared(&first.continued(&why, round), options, cancel.clone(), &mut *asker, &mut *on_event);
        }
        outcome
    }

    /// A task as the loop will run it: the prompt hooks' additions, and what a `/<name>` stands for (§27).
    fn prepare(&self, task: &str) -> Result<Prepared, String> {
        let added = match self.tools.hooks.prompt(task) {
            Answer::Block(why) => return Err(format!("a hook refused the task: {why}")),
            Answer::Go(lines) => lines,
        };
        let model = self.current.model.clone();
        let (text, rules, model, invoked) = match self.tools.catalogue.as_ref().and_then(|c| c.invoke(task)) {
            None => (task.to_string(), self.rules.clone(), model, Value::Null),
            Some(Err(why)) => return Err(why),
            Some(Ok(invocation)) => {
                let added = command_rules(&invocation);
                let model = invocation.model.clone().unwrap_or(model);
                let invoked = json!({"name": invocation.name, "rules": added.to_json(), "model": model});
                (invocation.text, self.rules.clone().then(added), model, invoked)
            }
        };
        let text = if added.is_empty() { text } else { format!("{text}\n\n{}", added.join("\n")) };
        let invoked = switch::invoked(invoked, &self.recorded, &self.current);
        Ok(Prepared { text, rules, model, invoked, thinking: self.current.thinking })
    }

    /// One prepared task run on this session's journal, with the `agent` tool beside the session's tools (§30).
    fn run_prepared(&mut self, task: &Prepared, options: &Options, cancel: Cancel, asker: &mut dyn Asker,
                    on_event: &mut dyn FnMut(&LoopEvent)) -> Outcome {
        self.with_parts(task, options, cancel, asker, |parts| nibux_loop::run_invoked(&task.text, &task.invoked, parts, on_event))
    }

    /// The loop's parts for one task: the session's tools with the `agent` tool, the task's rules, model and thinking.
    fn with_parts<T>(&mut self, task: &Prepared, options: &Options, cancel: Cancel, asker: &mut dyn Asker,
                     inner: impl FnOnce(&mut Parts) -> T) -> T {
        let asker = RefCell::new(asker);
        let mut setup = self.setup.clone();
        setup.sampling.thinking = task.thinking;
        let header = switch::in_force(&self.header, &self.recorded, &self.current);
        let parent = Parent { project: &self.project, session: &self.name, journal: self.journal.path().to_path_buf(), header: &header,
                              redactor: &self.redactor, transport: &self.transport, asker: &asker, setup: setup.clone(), mode: options.mode,
                              rules: task.rules.clone(), model: task.model.clone(), limits: limits(options), calls: self.calls, cancel: cancel.clone(),
                              children: &mut self.children };
        let mut tools = WithAgents { tools: &mut self.tools, parent };
        let mut shared = SharedAsker(&asker);
        let mut parts = Parts { journal: &mut self.journal, transport: &self.transport, tools: &mut tools, asker: &mut shared, setup,
                                mode: options.mode, rules: task.rules.clone(), model: task.model.clone(), limits: limits(options), calls: self.calls,
                                cancel, accept_slow: self.current.accept_slow };
        inner(&mut parts)
    }
}

/// A host not on this machine an MCP server reached at start, as the screen says it.
pub(crate) fn remote_line(contact: &nibux_mcp::Contact) -> String {
    format!("mcp server {}: reached {}:{}, a host not on this machine (allowed by the network's allow-list)",
            contact.server, contact.host, contact.port)
}

/// A trusted project's server in force in place of the person's of the same name, as the screen says it.
pub(crate) fn overridden_line(o: &nibux_mcp::Override) -> String {
    format!("mcp server {}: from {} (this project's, trusted), in place of yours from {}", o.name, o.by, o.over)
}

/// A new session's name: when it started and which process, as one plain file name; a second session of the same
/// second and process (`/clear`) is numbered after it.
pub(super) fn session_name(project: &std::path::Path) -> String {
    let seconds = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let first = format!("s{seconds}-{}", std::process::id());
    let taken = |name: &str| project.join(".nibux").join("sessions").join(format!("{name}.jsonl")).exists();
    (1..).map(|n| if n == 1 { first.clone() } else { format!("{first}-c{n}") }).find(|name| !taken(name)).unwrap_or(first)
}

