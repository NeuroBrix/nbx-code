//! Hooks: shell commands a person or a plugin attaches to the loop's moments (design page §28).
//!
//! CONTRACT (brick 17 of NBX Code; it EXECUTES hook commands through the sandbox and reports what they said — the
//! decision is the hook's own exit code, read here as data; it decides nothing else).
//! - Takes: hook files of the shape `{"hooks": {"PreToolUse": [{"matcher", "command", "timeout"}], "PostToolUse": […],
//!   "UserPromptSubmit": […], "SessionStart": […], "Stop": […]}}` (`parse`, with the plugin's folder when a plugin brought the file), the session's
//!   sandbox policy and environment (`Hooks::new`).
//! - Every hook runs through brick 3 under the SESSION's policy: a hook can do nothing the agent could not. It reads one
//!   JSON object on its standard input and has `NIBUX_PROJECT_DIR` (and `NIBUX_PLUGIN_ROOT` for a plugin's hook, also
//!   replaced in its command line as `${NIBUX_PLUGIN_ROOT}`) in its environment.
//! - `matcher`: a glob over the tool's name (`*` any characters); absent: every tool. `UserPromptSubmit` has none.
//! - Gives: `pre_tool` -> `Answer::Block(why)` at the first hook that exits 2 (the call does not run; the model reads
//!   why), else `Go` with what failed; `post_tool` -> the lines to append to the call's result (each exit-0 output,
//!   each failure); `prompt` -> `Block(why)` or `Go(lines to append to the task)`; `session_start` -> `Block(why)` or
//!   `Go(lines for the system message)`; `stop(answer)` -> `Block(why: the task is not finished)` or `Go(failures)`
//!   (design page §31).
//! - Exit 0: its output used (post, prompt) or not (pre). Exit 2: block. Any other exit, the time limit (default 60 s,
//!   `timeout` in seconds): FAILED, said in a line, never in silence; nothing is blocked.
//! - A hook that CANNOT START (no driver, bubblewrap needed, the spawn refused) FAILS CLOSED where a guard stands
//!   (`Moment::fails_closed`: PreToolUse, UserPromptSubmit, Stop): it blocks, said by name ("could not start"); at
//!   PostToolUse and SessionStart it is said as failed, nothing else (decided 2026-11-30).
//! - Refuses by name (`parse`): a file not of that shape, an unknown moment, a hook without its command.
//! - The sandbox gives a command's two outputs as one stream: both are what the hook says.

mod read;
mod run;

use nibux_sandbox::Policy;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// The moments a hook can be attached to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Moment {
    PreToolUse,
    PostToolUse,
    UserPromptSubmit,
    /// Once, when a session opens (design page §31).
    SessionStart,
    /// When a task ends done (design page §31).
    Stop,
}

/// One hook, as declared.
#[derive(Debug, Clone, PartialEq)]
pub struct Hook {
    pub moment: Moment,
    pub matcher: String,
    pub command: String,
    pub timeout: Duration,
    /// The file it was read from.
    pub source: String,
    /// The plugin's folder, when a plugin brought it.
    pub plugin_root: Option<PathBuf>,
}

/// What the hooks of a moment said.
#[derive(Debug, Clone, PartialEq)]
pub enum Answer {
    /// Go on; the lines to add (outputs used, failures said).
    Go(Vec<String>),
    /// A hook exited 2: what it said.
    Block(String),
}

/// The hooks of a file's text, or the refusal by name.
pub fn parse(text: &str, source: &str, plugin_root: Option<&Path>) -> Result<Vec<Hook>, String> {
    read::parse(text, source, plugin_root)
}

impl Moment {
    pub fn name(self) -> &'static str {
        match self {
            Moment::PreToolUse => "PreToolUse",
            Moment::PostToolUse => "PostToolUse",
            Moment::UserPromptSubmit => "UserPromptSubmit",
            Moment::SessionStart => "SessionStart",
            Moment::Stop => "Stop",
        }
    }

    /// Whether a hook of this moment that cannot start blocks (it stands as a guard: an unconfined path, such as an HTTP
    /// MCP tool, must not pass because its guard could not run) or is only said as failed.
    pub fn fails_closed(self) -> bool {
        match self {
            Moment::PreToolUse | Moment::UserPromptSubmit | Moment::Stop => true,
            Moment::PostToolUse | Moment::SessionStart => false,
        }
    }
}

/// The session's hooks, with the policy and the environment they run under.
#[derive(Debug, Clone)]
pub struct Hooks {
    hooks: Vec<Hook>,
    policy: Option<Policy>,
    env: Vec<(String, String)>,
}

impl Hooks {
    pub fn none() -> Hooks {
        Hooks { hooks: Vec::new(), policy: None, env: Vec::new() }
    }

    pub fn new(hooks: Vec<Hook>, policy: Policy, env: Vec<(String, String)>) -> Hooks {
        Hooks { hooks, policy: Some(policy), env }
    }

    /// Before an allowed call runs.
    pub fn pre_tool(&self, tool: &str, arguments: &Value) -> Answer {
        let input = json!({"event": Moment::PreToolUse.name(), "tool": tool, "arguments": arguments});
        run::moment(self, Moment::PreToolUse, Some(tool), &input, false)
    }

    /// After a call ran: the lines to append to its result.
    pub fn post_tool(&self, tool: &str, arguments: &Value, output: &str) -> Vec<String> {
        let input = json!({"event": Moment::PostToolUse.name(), "tool": tool, "arguments": arguments, "output": output});
        match run::moment(self, Moment::PostToolUse, Some(tool), &input, true) {
            Answer::Go(lines) => lines,
            Answer::Block(why) => vec![run::said(Moment::PostToolUse, "a hook", &why)],    // after the call: nothing left to block
        }
    }

    /// When the person's task arrives.
    pub fn prompt(&self, prompt: &str) -> Answer {
        let input = json!({"event": Moment::UserPromptSubmit.name(), "prompt": prompt});
        run::moment(self, Moment::UserPromptSubmit, None, &input, true)
    }

    /// When the session opens: `Block` refuses it; `Go` carries the lines for the system message (outputs and failures).
    pub fn session_start(&self) -> Answer {
        let input = json!({"event": Moment::SessionStart.name()});
        run::moment(self, Moment::SessionStart, None, &input, true)
    }

    /// When a task ends done: `Block(why)` sends the model back with `why`; `Go` carries only failures.
    pub fn stop(&self, answer: &str) -> Answer {
        let input = json!({"event": Moment::Stop.name(), "outcome": "done", "answer": answer});
        run::moment(self, Moment::Stop, None, &input, false)
    }

    /// What the header records: each hook's moment, matcher, source and command.
    pub fn record(&self) -> Value {
        self.hooks.iter().map(|h| json!({"moment": h.moment.name(), "matcher": h.matcher, "command": h.command, "source": h.source}))
            .collect()
    }

    pub fn is_empty(&self) -> bool {
        self.hooks.is_empty()
    }
}
