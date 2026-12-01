//! A recorded session continued (lot L14, design page §14): `--continue` takes the project's most recent session,
//! `--resume <journal>` the one named, `/resume` in chat lists them. The session goes on ON THE SAME journal with the
//! settings its header recorded: a recorded setting given again on the command line is refused by name; a model or
//! an effort given there is a switch, recorded in each task's event (as `/model` and `/effort`).
use crate::args::{self, Options, Resume};
use crate::recorded::Fixed;
use nibux_journal::{Event, Journal, Kind};
use serde_json::Value;
use nibux_permissions::Mode;
use nibux_sandbox::Level;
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
    let mut out = options.clone();
    from_header(&mut out, header, &journal)?;
    refuse_recorded_flags(options, &out, &journal)?;
    let wider = widened(options, &out);
    if !wider.is_empty() {
        return Err(format!("{}: this journal's header asks for more than your own settings give, and a journal may come \
                            with the project: {}. To continue it so, give {} (your choice for this run); or start a new \
                            session", journal.display(), wider.join("; "), confirming(&wider, &out)));
    }
    out.resume = Some(Resume::Journal(journal));
    Ok(out)
}

/// A flag of a recorded key is the person's confirmation when it says what the header recorded; any other value is
/// refused by name, never silently dropped (`continued`: the options with the header applied).
fn refuse_recorded_flags(options: &Options, continued: &Options, journal: &Path) -> Result<(), String> {
    let differs = RECORDED.iter().find(|key| flagged(options, key) && args::shown(options, key) != args::shown(continued, key));
    match differs {
        Some(key) => Err(format!("{} {}: a continued session keeps the settings its header recorded ({}: {}); only --model and \
                                  --effort switch, recorded per task", crate::settings::flag(key), args::shown(options, key),
                                 journal.display(), args::shown(continued, key))),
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

/// What a continued header would do that the person's own layers (`person`: settings, variables, flags) do not give:
/// change the server, or widen the approval, the level, the network, the tool set or the folders opened for reading
/// (qa 1430 B1). Each named with the person's value and the header's. A key the person flagged is theirs already
/// (`refuse_recorded_flags` made sure it equals the header's): not counted.
fn widened(person: &Options, continued: &Options) -> Vec<String> {
    let rank = |mode: Mode| match mode { Mode::ValidateAll => 0, Mode::Default => 1, Mode::Edits => 2, Mode::Free => 3 };
    let read_added: Vec<&PathBuf> = continued.read.iter().filter(|r| !person.read.contains(r)).collect();
    let wider = [("base_url", continued.base_url != person.base_url),
                 ("approve", rank(continued.mode) > rank(person.mode)),
                 ("level", continued.level == Level::Project && person.level == Level::ReadOnly),
                 ("network", continued.network_proxy && !person.network_proxy),
                 ("tools", continued.full_tools && !person.full_tools),
                 ("read", !read_added.is_empty())];
    wider.into_iter().filter(|(key, wider)| *wider && !flagged(person, key)).map(|(key, _)| {
        let theirs = if key == "read" {
            read_added.iter().map(|p| p.display().to_string()).collect::<Vec<_>>().join(", ")
        } else {
            args::shown(continued, key)
        };
        format!("{} {theirs} (yours: {})", crate::settings::flag(key), args::shown(person, key))
    }).collect()
}

/// The flags that would confirm what `widened` names, as the person would type them.
fn confirming(wider: &[String], continued: &Options) -> String {
    let mut flags = Vec::new();
    for key in ["base_url", "approve", "level", "network", "tools", "read"] {
        let flag = crate::settings::flag(key);
        if !wider.iter().any(|w| w.starts_with(&format!("{flag} "))) {
            continue;
        }
        if key == "read" {
            flags.extend(continued.read.iter().map(|p| format!("{flag} {}", p.display())));
        } else {
            flags.push(format!("{flag} {}", args::shown(continued, key)));
        }
    }
    flags.join(" ")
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

#[cfg(test)]
mod widening {
    use super::widened;
    use crate::args::{defaults, Command, Options};
    use nibux_permissions::Mode;
    use nibux_sandbox::Level;
    use std::path::PathBuf;

    fn person() -> Options {
        let mut o = defaults(Command::Exec, "t".to_string());
        o.base_url = Some("http://127.0.0.1:8080/v1".to_string());
        o.level = Level::ReadOnly;
        o.full_tools = false;
        o.read = vec![PathBuf::from("/data")];
        o
    }

    /// qa 1430 B1: a journal comes with the project (a clone, an archive): its header may keep or narrow what the
    /// person's own layers give, never widen it nor change the server, unless the person says so on the command line.
    #[test]
    fn a_header_that_widens_the_persons_layers_or_changes_the_server_is_named_key_by_key() {
        let same = person();
        assert!(widened(&person(), &same).is_empty(), "the same settings widen nothing");
        let mut narrower = person();
        narrower.mode = Mode::ValidateAll;
        narrower.read.clear();
        assert!(widened(&person(), &narrower).is_empty(), "a narrower header widens nothing");
        let mut wider = person();
        wider.base_url = Some("https://elsewhere.example/v1".to_string());
        wider.mode = Mode::Free;
        wider.level = Level::Project;
        wider.network_proxy = true;
        wider.full_tools = true;
        wider.read.push(PathBuf::from("/home/someone"));
        let said = widened(&person(), &wider);
        for key in ["--base-url", "--approve", "--level", "--network", "--tools", "--read"] {
            assert!(said.iter().any(|s| s.contains(key)), "{key} not named: {said:?}");
        }
        assert!(said.iter().any(|s| s.contains("https://elsewhere.example/v1") && s.contains("http://127.0.0.1:8080/v1")), "{said:?}");
        assert!(said.iter().any(|s| s.contains("/home/someone")), "the folder the header adds is named: {said:?}");
        let mut none = person();
        none.base_url = None;
        assert!(!widened(&none, &person()).is_empty(), "a server the person's layers do not give is a change too");
    }
}
