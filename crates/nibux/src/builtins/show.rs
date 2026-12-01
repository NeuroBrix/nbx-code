//! The built-ins that only say something: `/help`, `/config`, `/status`, `/memory`, `/tokens`. They read the session
//! (its options, its header, its journal) and change nothing.
use super::{no_argument, Act, Here, BUILTINS};
use crate::session::Session;
use crate::usage::Usage;
use serde_json::Value;

/// The built-ins, then the project's commands and skills (name and description).
pub(super) fn help(here: &mut Here, _argument: &str) -> Result<Act, String> {
    let mut text = String::from("Built-in commands:\n");
    for b in BUILTINS {
        text.push_str(&format!("  {:<22}{}\n", b.usage, b.about));
    }
    let catalogue = here.session.catalogue();
    let commands: Vec<(String, String)> = catalogue.map(|c| c.commands.iter()
        .map(|x| (format!("/{}", x.name), x.description.clone().unwrap_or_default())).collect()).unwrap_or_default();
    let skills: Vec<(String, String)> = catalogue.map(|c| c.skills.iter()
        .map(|s| (format!("/{}", s.name), s.description.clone())).collect()).unwrap_or_default();
    for (title, list) in [("This project's commands", commands), ("Skills", skills)] {
        text.push_str(&format!("{title}:\n"));
        if list.is_empty() {
            text.push_str("  none\n");
        }
        for (name, about) in list {
            text.push_str(&format!("  {name:<22}{about}\n"));
        }
    }
    Ok(Act::Say(text.trim_end().to_string()))
}

/// Every setting in force, one per line: its value, and where it came from (a settings file, a variable, a flag,
/// the header of a continued session, or the default); a switch of model or effort in this session said as one.
pub(super) fn config(here: &mut Here, argument: &str) -> Result<Act, String> {
    no_argument("config", argument)?;
    let options = here.options;
    let mut text = String::new();
    for (key, _) in crate::settings::KEYS {
        let origin = options.origins.get(key).map_or("default", String::as_str);
        let value = switched(here.session, key).unwrap_or_else(|| crate::args::shown(options, key));
        text.push_str(&format!("  {key:<16}{value}  ({origin})\n"));
    }
    Ok(Act::Say(text.trim_end().to_string()))
}

/// The model or effort in force when this session switched it, with the header's.
fn switched(session: &Session, key: &str) -> Option<String> {
    let (current, recorded) = (&session.current, session.recorded());
    match key {
        "model" if current.model != recorded.model => Some(format!("{} (switched in this session; the header's: {})", current.model, recorded.model)),
        "effort" if current.thinking != recorded.thinking => Some(format!("{} (switched in this session; the header's: {})",
                                                                          current.effort_name(), recorded.effort_name())),
        _ => None,
    }
}

/// The model, the server, the level, the approval mode, the effort; the tokens used; the context left.
pub(super) fn status(here: &mut Here, argument: &str) -> Result<Act, String> {
    no_argument("status", argument)?;
    let (session, options) = (&*here.session, here.options);
    let usage = Usage::of(session.journal.path());
    let server = crate::args::server_place(options.base_url.as_deref().unwrap_or(""));
    let budget = options.context_tokens;
    Ok(Act::Say(format!(
        "model {} · server {server} · sandbox {} · approve {} · effort {}\n\
         used: {} tokens in this session (prompt {}, completion {}, {} requests)\n\
         context: about {} of {budget} tokens left, as the server last counted\nsession: {}",
        session.current.model, session.level, options.mode.name(), session.current.effort_name(),
        usage.prompt + usage.completion, usage.prompt, usage.completion, usage.requests, budget.saturating_sub(usage.last),
        session.journal.path().display())))
}

/// The prompt and completion tokens the server counted in this session.
pub(super) fn tokens(here: &mut Here, argument: &str) -> Result<Act, String> {
    no_argument("tokens", argument)?;
    let usage = Usage::of(here.session.journal.path());
    Ok(Act::Say(format!("prompt {}, completion {}, total {}, over {} requests (as the server counted them)",
                        usage.prompt, usage.completion, usage.prompt + usage.completion, usage.requests)))
}

/// The instruction files read at the start, from the header's record (design page §25).
pub(super) fn memory(here: &mut Here, argument: &str) -> Result<Act, String> {
    no_argument("memory", argument)?;
    let record = &here.session.header()["instructions"];
    let items = |key: &str| record[key].as_array().cloned().unwrap_or_default();
    let mut text = String::from("Instruction files read at the start (the session's header):\n");
    let memory = items("memory");
    if memory.is_empty() {
        text.push_str("  no nibux.md\n");
    }
    for m in &memory {
        text.push_str(&format!("  {:<9}{}  ({} bytes)\n", word(&m["scope"]), word(&m["path"]), m["bytes"]));
    }
    for r in items("rules") {
        let scoped = if r["paths"].as_array().is_some_and(|p| !p.is_empty()) { format!("for {}", r["paths"]) } else { "from the start".to_string() };
        text.push_str(&format!("  rule     {}  ({scoped})\n", word(&r["path"])));
    }
    for refused in items("refusals") {
        text.push_str(&format!("  refused  {}\n", word(&refused)));
    }
    text.push_str("A folder's own nibux.md and the scoped rules are given when a tool first reaches them.");
    Ok(Act::Say(text))
}

fn word(value: &Value) -> String {
    value.as_str().map_or_else(|| value.to_string(), str::to_string)
}
