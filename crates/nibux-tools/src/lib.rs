//! The tool set: what each tool is, and how it runs.
//!
//! CONTRACT (brick 5 of NBX Code; it EXECUTES a call that was already allowed — it decides nothing).
//! - Gives: `specs()` — each tool's name, description, JSON schema of its arguments and its EFFECT (reads only /
//!   writes / runs a process): the loop reads the effect to know which calls are independent, it never guesses.
//!   `run(name, arguments)` -> `ToolResult`: the text handed back to the model, whether it is an error, and the
//!   variables the sandbox stripped (their values go to the journal's redactor).
//! - Every effect goes through the sandbox (brick 3): the editor reads with a confined `cat` and writes by feeding a
//!   confined writer its standard input, so ONE mechanism — the operating system's profile — judges the shell and
//!   the editor alike; this crate checks no path itself.
//! - A tool's schema uses only the keywords the server's grammar engine accepts (a test holds the list): otherwise
//!   the server cannot FORCE a call to it and refuses the whole request. What a schema cannot say (a lower bound) the
//!   tool checks itself and says in its result.
//! - Refuses by name, as an error result the model can read: an unknown tool; missing or ill-typed arguments; a
//!   replacement that is not exactly one place; creating over an existing file.
//! - The minimal set: `shell` (its working directory persists between calls; its exported variables do not — said in
//!   its description) and `edit` (view, create, replace, insert; paths relative to the project).
//! - The full set (design page §16, `ToolSet::full`): `shell` and one tool per action — read, create, replace, insert,
//!   find, search — every argument a tool reads REQUIRED in its schema, so a forced call cannot leave one out.

mod bound;
mod edit;
mod full;
mod hunk;
mod scripts;
mod shell;

use nibux_sandbox::Policy;
use serde_json::Value;
use std::path::PathBuf;
use std::time::Duration;

/// What running a tool does to the world (defined by the permissions brick, which decides on it): the data the
/// loop reads to run independent calls together.
pub use nibux_permissions::{Effect, SubjectKind};

#[derive(Debug, Clone)]
pub struct ToolSpec {
    pub name: &'static str,
    pub description: &'static str,
    /// JSON schema of the arguments.
    pub parameters: Value,
    pub effect: Effect,
    /// The argument a permission rule is matched on, and its kind (design page §15); None: the name alone.
    pub subject: Option<(&'static str, SubjectKind)>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ToolResult {
    pub output: String,
    pub is_error: bool,
    pub stripped: Vec<(String, String)>,
}

impl ToolResult {
    pub(crate) fn error(message: impl Into<String>) -> ToolResult {
        ToolResult { output: message.into(), is_error: true, stripped: Vec::new() }
    }
}

/// What every tool of a set runs with.
pub(crate) struct Context {
    pub(crate) policy: Policy,
    pub(crate) env: Vec<(String, String)>,
    pub(crate) limit: Duration,
    /// The shell's working directory, kept from one call to the next.
    pub(crate) cwd: PathBuf,
}

pub struct ToolSet {
    context: Context,
    full: bool,
}

impl ToolSet {
    /// The minimal set: a shell and an editor.
    pub fn minimal(policy: Policy, env: Vec<(String, String)>, limit: Duration) -> ToolSet {
        let cwd = policy.project.clone();
        ToolSet { context: Context { policy, env, limit, cwd }, full: false }
    }

    /// The full set (design page §16): the shell and one tool per action, every argument required.
    pub fn full(policy: Policy, env: Vec<(String, String)>, limit: Duration) -> ToolSet {
        ToolSet { full: true, ..ToolSet::minimal(policy, env, limit) }
    }

    pub fn specs(&self) -> Vec<ToolSpec> {
        if self.full {
            std::iter::once(shell::spec()).chain(full::specs()).collect()
        } else {
            vec![shell::spec(), edit::spec()]
        }
    }

    /// Run one call. Every failure is an error RESULT (the model reads it), never a panic.
    pub fn run(&mut self, name: &str, arguments: &Value) -> ToolResult {
        if name == "shell" {
            return shell::run(&mut self.context, arguments);
        }
        let ran = if self.full { full::run(&self.context, name, arguments) } else { (name == "edit").then(|| edit::run(&self.context, arguments)) };
        ran.unwrap_or_else(|| {
            let names: Vec<&str> = self.specs().iter().map(|s| s.name).collect();
            ToolResult::error(format!("no tool named {name}; the tools are: {}", names.join(", ")))
        })
    }
}

/// A required string argument, or the refusal that names it.
pub(crate) fn text<'a>(arguments: &'a Value, key: &str, tool: &str) -> Result<&'a str, ToolResult> {
    arguments.get(key).and_then(Value::as_str)
        .ok_or_else(|| ToolResult::error(format!("{tool}: the argument `{key}` (a string) is required")))
}
