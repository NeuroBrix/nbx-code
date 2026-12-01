//! A hook file read: `{"hooks": {"<moment>": [{"matcher", "command", "timeout"}]}}`; anything else refused by name.
use crate::{Hook, Moment};
use serde_json::Value;
use std::path::Path;
use std::time::Duration;

/// A hook's time limit when its file names none.
const DEFAULT_SECONDS: u64 = 60;

pub(crate) fn parse(text: &str, source: &str, plugin_root: Option<&Path>) -> Result<Vec<Hook>, String> {
    let doc: Value = serde_json::from_str(text).map_err(|e| format!("{source}: not JSON ({e})"))?;
    let moments = doc.get("hooks").and_then(Value::as_object).ok_or_else(|| format!(
        "{source}: not of the shape {{\"hooks\": {{\"PreToolUse\" | \"PostToolUse\" | \"UserPromptSubmit\": [{{\"matcher\", \"command\", \"timeout\"}}]}}}}"))?;
    let mut hooks = Vec::new();
    for (name, list) in moments {
        let moment = moment(name).ok_or_else(|| format!("{source}: unknown moment {name:?} (PreToolUse, PostToolUse, UserPromptSubmit, SessionStart, Stop)"))?;
        let list = list.as_array().ok_or_else(|| format!("{source}: {name} is not a list"))?;
        for (i, item) in list.iter().enumerate() {
            hooks.push(one(item, moment, source, plugin_root).map_err(|why| format!("{source}: {name} hook {i}: {why}"))?);
        }
    }
    Ok(hooks)
}

fn moment(name: &str) -> Option<Moment> {
    [Moment::PreToolUse, Moment::PostToolUse, Moment::UserPromptSubmit, Moment::SessionStart, Moment::Stop].into_iter().find(|m| m.name() == name)
}

fn one(item: &Value, moment: Moment, source: &str, plugin_root: Option<&Path>) -> Result<Hook, String> {
    let command = item.get("command").and_then(Value::as_str).filter(|c| !c.trim().is_empty())
        .ok_or("no `command` (a shell line)")?;
    let matcher = match item.get("matcher") {
        None => "*".to_string(),
        Some(Value::String(m)) if !m.is_empty() => m.clone(),
        Some(_) => return Err("`matcher` is not a tool name or a glob".to_string()),
    };
    let seconds = match item.get("timeout") {
        None => DEFAULT_SECONDS,
        Some(t) => t.as_u64().filter(|s| *s > 0).ok_or("`timeout` is not a whole number of seconds")?,
    };
    Ok(Hook { moment, matcher, command: command.to_string(), timeout: Duration::from_secs(seconds), source: source.to_string(),
              plugin_root: plugin_root.map(Path::to_path_buf) })
}
