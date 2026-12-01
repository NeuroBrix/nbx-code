//! A recorded session continued (lot L14, design page §14): `--continue` takes the project's most recent session,
//! `--resume <journal>` the one named, `/resume` in chat lists them. The session goes on ON THE SAME journal with the
//! settings its header recorded: a recorded setting given again on the command line is refused by name; a model or
//! an effort given there is a switch, recorded in each task's event (as `/model` and `/effort`).
use crate::args::{self, Options, Resume};
use crate::recorded::Fixed;
use nibux_journal::{Event, Journal, Kind};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// The keys a header fixes for the session's whole length: a continued session takes them from it.
const RECORDED: &[&str] = &["base_url", "level", "approve", "calls", "plan", "context_tokens", "tools", "network", "read",
                            "temperature", "top_p", "compact_at"];

/// One session of the project, as `/resume` lists it.
#[derive(Debug, Clone)]
pub(crate) struct Listed {
    pub(crate) path: PathBuf,
    pub(crate) modified: SystemTime,
    pub(crate) tasks: usize,
    /// Its first task, as typed; why it cannot be read when it cannot.
    pub(crate) first: String,
}

/// The options of a continued session: its journal found and read (a torn or corrupt one refused by the journal
/// brick, by name), its header's settings over the layers, a model or an effort of the command line kept as a switch.
/// Options that continue nothing are given back as they are.
pub(crate) fn resumed(options: &Options) -> Result<Options, String> {
    let Some(resume) = &options.resume else { return Ok(options.clone()) };
    let project = std::env::current_dir().and_then(|d| d.canonicalize()).map_err(|e| format!("the project directory: {e}"))?;
    let journal = journal_of(&project, resume)?;
    let events = Journal::read(&journal).map_err(|e| format!("{}: {e}", journal.display()))?;
    let header = &events[0].data["header"];
    if header["subagent"].is_object() {
        return Err(format!("{}: a subagent's journal; it is continued by its parent session only", journal.display()));
    }
    refuse_recorded_flags(options, &journal)?;
    let mut out = options.clone();
    from_header(&mut out, header, &journal)?;
    out.resume = Some(Resume::Journal(journal));
    Ok(out)
}

/// A flag that would change what the header fixes: refused by name, never silently dropped.
fn refuse_recorded_flags(options: &Options, journal: &Path) -> Result<(), String> {
    let given = RECORDED.iter().find(|key| options.origins.get(**key).is_some_and(|o| o.starts_with("flag ")));
    match given {
        Some(key) => Err(format!("{}: a continued session keeps the settings its header recorded ({}); only --model and --effort \
                                  switch, recorded per task", crate::settings::flag(key), journal.display())),
        None => Ok(()),
    }
}

/// The header's settings applied through the command line's own checks (`args::set`); a model or an effort given as
/// a flag is kept (the switch). A key an older header lacks is what nibux did then (`Fixed::recorded`).
fn from_header(options: &mut Options, header: &Value, journal: &Path) -> Result<(), String> {
    let said = format!("the header of {}", journal.display());
    let fixed = Fixed::recorded(header)?;
    options.sampling = nibux_context::Sampling { thinking: None, ..fixed.sampling };
    options.compact_at = fixed.compact_at;
    options.read = header["read"].as_array().into_iter().flatten().filter_map(Value::as_str).map(PathBuf::from).collect();
    let mut texts = vec![("level", text(&header["level"])), ("approve", text(&header["approve"])), ("calls", text(&header["calls"])),
                         ("base_url", text(&header["base_url"])), ("context_tokens", header["context_tokens"].as_u64().map(|n| n.to_string())),
                         ("plan", header["plan"].as_bool().map(|p| if p { "on" } else { "off" }.to_string())),
                         ("tools", Some(text(&header["tools"]).unwrap_or_else(|| "minimal".to_string()))),
                         ("network", Some(text(&header["network"]).unwrap_or_else(|| "none".to_string())))];
    if !flagged(options, "model") {
        texts.push(("model", text(&header["model"])));
    }
    if !flagged(options, "effort") {
        options.effort = fixed.sampling.thinking.map(|t| t.effort);
    }
    if !flagged(options, "effort_param") {
        options.effort_param = fixed.sampling.thinking.map(|t| t.param).or(options.effort_param);
    }
    for (key, value) in texts {
        if let Some(value) = value {
            args::set(options, key, &value, &format!("{said}: {key}"))?;
        }
    }
    let kept: Vec<&'static str> = RECORDED.iter().chain(&["model", "effort", "effort_param"]).copied().filter(|k| !flagged(options, k)).collect();
    for key in kept {
        options.origins.insert(key, said.clone());
    }
    Ok(())
}

fn text(value: &Value) -> Option<String> {
    value.as_str().map(str::to_string)
}

/// Whether `key` was given on the command line.
pub(crate) fn flagged(options: &Options, key: &str) -> bool {
    options.origins.get(key).is_some_and(|o| o.starts_with("flag "))
}

/// The journal a `Resume` names: the most recent session, or a path (as given, else a name in the project's
/// sessions); always one of this project's sessions.
pub(crate) fn journal_of(project: &Path, resume: &Resume) -> Result<PathBuf, String> {
    let dir = project.join(".nibux").join("sessions");
    let named = match resume {
        Resume::Last => return sessions(project).first().map(|s| s.path.clone())
            .ok_or_else(|| format!("no session to continue: {} holds none", dir.display())),
        Resume::Journal(path) => path,
    };
    let found = [named.clone(), dir.join(named), dir.join(format!("{}.jsonl", named.display()))].into_iter().find(|p| p.is_file())
        .ok_or_else(|| format!("{}: no such journal (nor in {})", named.display(), dir.display()))?;
    let found = found.canonicalize().map_err(|e| format!("{}: {e}", found.display()))?;
    if found.parent() != Some(dir.as_path()) {
        return Err(format!("{}: not a session of this project (its sessions are in {})", found.display(), dir.display()));
    }
    Ok(found)
}

/// The project's sessions, the most recently written first; a subagent's journal is its parent's, and one that holds
/// no task (a chat quit at once) is nothing to continue: both left out.
pub(crate) fn sessions(project: &Path) -> Vec<Listed> {
    let dir = project.join(".nibux").join("sessions");
    let mut listed: Vec<Listed> = std::fs::read_dir(&dir).into_iter().flatten().flatten().map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "jsonl")).filter_map(|p| listed(&p)).collect();
    listed.sort_by(|a, b| b.modified.cmp(&a.modified).then_with(|| b.path.cmp(&a.path)));
    listed
}

/// One journal as listed; `None` for a subagent's or one without a task. A journal that cannot be read whole is
/// listed: resuming it says why it is refused.
fn listed(path: &Path) -> Option<Listed> {
    let modified = std::fs::metadata(path).and_then(|m| m.modified()).ok()?;
    let events = match Journal::read(path) {
        Ok(events) => events,
        Err(why) => return Some(Listed { path: path.to_path_buf(), modified, tasks: 0, first: format!("({why})") }),
    };
    let tasks: Vec<&Event> = events.iter().filter(|e| e.kind == Kind::User).collect();
    if tasks.is_empty() || events[0].data["header"]["subagent"].is_object() {
        return None;
    }
    let first = tasks[0].data["text"].as_str().unwrap_or("").to_string();
    Some(Listed { path: path.to_path_buf(), modified, tasks: tasks.len(), first })
}

/// How many subagents a session has started: its children's journals are `<session>-a<n>-<agent>`.
pub(crate) fn children_of(project: &Path, session: &str) -> u32 {
    let prefix = format!("{session}-a");
    std::fs::read_dir(project.join(".nibux").join("sessions")).into_iter().flatten().flatten()
        .filter_map(|e| e.file_name().to_str().and_then(|n| n.strip_prefix(&prefix)?.split('-').next()?.parse::<u32>().ok()))
        .max().unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_childs_number_is_read_from_its_journals_name() {
        let dir = std::env::temp_dir().join(format!("nibux-resume-unit-{}", std::process::id()));
        let sessions = dir.join(".nibux").join("sessions");
        std::fs::create_dir_all(&sessions).unwrap();
        for name in ["s1-9.jsonl", "s1-9-a1-helper.jsonl", "s1-9-a3-reader.jsonl", "s1-99-a7-x.jsonl"] {
            std::fs::write(sessions.join(name), "").unwrap();
        }
        assert_eq!(children_of(&dir, "s1-9"), 3, "s1-99's child is another session's");
        assert_eq!(children_of(&dir, "s2-1"), 0);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
