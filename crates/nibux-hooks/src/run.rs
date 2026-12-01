//! A moment's hooks run, in their order, each confined by the session's policy (brick 3).
use crate::{Answer, Hook, Hooks, Moment};
use nibux_permissions::glob;
use serde_json::Value;

/// What one hook did.
enum Did {
    Said(String),
    Blocked(String),
    Failed(String),
    /// The sandbox could not start it (no driver, bubblewrap needed, the spawn refused): never ran at all.
    NotStarted(String),
}

/// The hooks of `moment` (matching `tool`, when there is one); `keep`: whether an exit-0 output is used.
pub(crate) fn moment(hooks: &Hooks, moment: Moment, tool: Option<&str>, input: &Value, keep: bool) -> Answer {
    let mut lines = Vec::new();
    for hook in hooks.hooks.iter().filter(|h| h.moment == moment && tool.is_none_or(|t| glob(&h.matcher, t))) {
        match one(hooks, hook, input) {
            Did::Blocked(why) => return Answer::Block(why),
            Did::Said(text) if keep && !text.trim().is_empty() => lines.push(said(moment, &hook.source, text.trim_end())),
            Did::Said(_) => {}
            Did::Failed(why) => lines.push(format!("[hook {} ({}) failed: {why}]", hook.source, moment.name())),
            Did::NotStarted(why) if moment.fails_closed() => {
                return Answer::Block(format!("hook {} ({}) could not start, so it blocks: {why}", hook.source, moment.name()))
            }
            Did::NotStarted(why) => lines.push(format!("[hook {} ({}) failed: could not start: {why}]", hook.source, moment.name())),
        }
    }
    Answer::Go(lines)
}

/// A hook's output as a line of what it adds.
pub(crate) fn said(moment: Moment, source: &str, text: &str) -> String {
    format!("[hook {source} ({})]: {text}", moment.name())
}

/// One hook run through the sandbox, its exit read.
fn one(hooks: &Hooks, hook: &Hook, input: &Value) -> Did {
    let Some(policy) = &hooks.policy else { return Did::NotStarted("no sandbox policy was given".to_string()) };
    let mut env = hooks.env.clone();
    env.push(("NIBUX_PROJECT_DIR".to_string(), nibux_sandbox::command_path(&policy.project).display().to_string()));
    let mut command = hook.command.clone();
    if let Some(root) = &hook.plugin_root {
        let root = nibux_sandbox::command_path(root).display().to_string();
        command = command.replace("${NIBUX_PLUGIN_ROOT}", &root);
        env.push(("NIBUX_PLUGIN_ROOT".to_string(), root));
    }
    match nibux_sandbox::run_with_input(&command, input.to_string().as_bytes(), policy, &env, hook.timeout) {
        Err(e) => Did::NotStarted(e.to_string()),
        Ok(out) if out.timed_out => Did::Failed(format!("time limit of {} s", hook.timeout.as_secs())),
        Ok(out) if out.exit == 0 => Did::Said(bounded(out.output)),
        Ok(out) if out.exit == 2 => Did::Blocked(bounded(out.output.trim().to_string())),
        Ok(out) => Did::Failed(format!("exit {}: {}", out.exit, bounded(out.output.trim().to_string()))),
    }
}

/// The most bytes of what one hook says that reach the model: the tools' own bound (review finding M11-4: hook lines were
/// appended after the tools' cut, unbounded). What it printed was already kept within nibux-sandbox's `MOST_KEPT`.
const MOST: usize = 30_000;

/// `text` within `MOST` bytes, cut at a character boundary, saying how much was cut.
fn bounded(text: String) -> String {
    if text.len() <= MOST {
        return text;
    }
    let mut end = MOST;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}… [cut: {} more bytes]", &text[..end], text.len() - end)
}

