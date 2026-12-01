//! The built-ins that change what comes next: `/model`, `/effort` (the next tasks, recorded in their events), `/clear`
//! (a new journal), `/compact`, `/init`, `/resume`, `/quit` (done by the front door).
use super::{no_argument, Act, Here};
use crate::args::Resume;
use crate::resume::{journal_of, sessions, Listed};
use nibux_api::Effort;

/// `/model`: the model in force; `/model <id>`: the next tasks run with it.
pub(super) fn model(here: &mut Here, argument: &str) -> Result<Act, String> {
    let recorded = here.session.recorded().model.clone();
    if argument.is_empty() {
        let note = if here.session.current.model == recorded { "the header's".to_string() } else { format!("switched; the header's: {recorded}") };
        return Ok(Act::Say(format!("model: {} ({note})", here.session.current.model)));
    }
    here.session.current.model = argument.to_string();
    Ok(Act::Say(format!("the next tasks run with the model {argument} (recorded in each task's event)")))
}

/// `/effort`: the effort in force; `/effort <level>`: the next tasks ask it.
pub(super) fn effort(here: &mut Here, argument: &str) -> Result<Act, String> {
    if argument.is_empty() {
        let way = here.session.current.thinking.map(|t| format!(", sent as {}", t.param.name())).unwrap_or_default();
        return Ok(Act::Say(format!("effort: {}{way} (the header's: {})", here.session.current.effort_name(),
                                   here.session.recorded().effort_name())));
    }
    let effort = Effort::from_name(argument).map_err(|why| format!("/effort: {why}"))?;
    let note = here.session.switch_effort(here.options, effort);
    let said = format!("the next tasks run with the effort {} (recorded in each task's event)", here.session.current.effort_name());
    Ok(Act::Say(note.map_or(said.clone(), |note| format!("{said}\n{note}"))))
}

/// `/clear`: a new journal; the old one named, as at the end of a session.
pub(super) fn clear(here: &mut Here, argument: &str) -> Result<Act, String> {
    no_argument("clear", argument)?;
    let old = here.session.clear()?;
    Ok(Act::Say(format!("session: {}\na new session begins: {}", old.display(), here.session.journal.path().display())))
}

/// `/compact`: done by the front door, on its screen.
pub(super) fn compact(_here: &mut Here, argument: &str) -> Result<Act, String> {
    no_argument("compact", argument)?;
    Ok(Act::Compact)
}

/// `/init`: refused at once when nibux.md exists; else its task, run by the front door.
pub(super) fn init(here: &mut Here, argument: &str) -> Result<Act, String> {
    no_argument("init", argument)?;
    super::init::absent(here.session.project())?;
    Ok(Act::Init)
}

/// `/resume`: the project's sessions, newest first, numbered; `/resume <n|journal>`: continue that one instead.
pub(super) fn resume(here: &mut Here, argument: &str) -> Result<Act, String> {
    let project = here.session.project().to_path_buf();
    let listed = sessions(&project);
    let journal = match argument.parse::<usize>() {
        _ if argument.is_empty() => return Ok(Act::Say(listing(&listed, here.session.journal.path()))),
        Ok(n) => listed.get(n.wrapping_sub(1)).map(|l| l.path.clone())
            .ok_or_else(|| format!("/resume {n}: the list has {} sessions (/resume shows them)", listed.len()))?,
        Err(_) => journal_of(&project, &Resume::Journal(argument.into()))?,
    };
    if journal == here.session.journal.path() {
        return Err(format!("/resume: {} is this session", journal.display()));
    }
    Ok(Act::Resume(journal))
}

/// The sessions as `/resume` lists them: a number, when, how many tasks, the first one.
fn listing(listed: &[Listed], this: &std::path::Path) -> String {
    if listed.is_empty() {
        return "no session of this project holds a task yet".to_string();
    }
    let mut text = String::from("The project's sessions, the most recent first (/resume <n> continues one):\n");
    for (n, l) in listed.iter().enumerate().take(LISTED) {
        let here = if l.path == this { "  (this session)" } else { "" };
        let first = nibux_view::cut(&l.first, 60);
        text.push_str(&format!("  {:>2}  {}  {} tasks  {first}{here}\n", n + 1, l.path.file_name().unwrap_or_default().to_string_lossy(), l.tasks));
    }
    text.trim_end().to_string()
}

/// The most sessions `/resume` lists.
const LISTED: usize = 20;

/// `/quit`: the end of the chat.
pub(super) fn quit(_here: &mut Here, argument: &str) -> Result<Act, String> {
    no_argument("quit", argument)?;
    Ok(Act::Quit)
}
