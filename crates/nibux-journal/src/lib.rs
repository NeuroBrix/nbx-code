//! The session journal: the append-only record of everything the model saw and everything done for it.
//!
//! CONTRACT (brick 1 of NBX Code; it EXECUTES, it decides nothing about a session).
//! - Takes: a project directory and a session name; events as a kind and a JSON value it does not interpret.
//! - Gives: `append` -> the event's sequence number, the line on disk before it returns; `read` -> the events in
//!   order; `fork` -> a new journal holding a parent's events up to a point and naming that parent.
//! - Never rewrites a line: the file is opened for append only; an existing session is never created over.
//! - Never holds the value of a variable the sandbox strips: every string written passes the `Redactor`.
//! - Lives under `<project>/.nibux/sessions/`, a directory git ignores from its creation (`.nibux/.gitignore`, which
//!   ignores the sessions and the local files only: design page §25).
//! - Refuses by name: a session name that would leave that directory; a torn last line (the normal state after a
//!   power cut: `repair` truncates to the last whole event and says its sequence number); a broken line that is not
//!   the last, or a sequence that does not count up (corruption: never repaired by cutting whole events away).

mod error;
mod event;
mod redact;
mod scan;

pub use error::JournalError;
pub use event::{Event, Kind};
pub use redact::Redactor;

use serde_json::{json, Value};
use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

/// Where sessions live under a project, and the one line that keeps the directory out of git.
const DIR: &str = ".nibux";
const SESSIONS: &str = "sessions";
/// What git ignores under `.nibux/` (design page §25): the sessions, the local files and the chat's history (the
/// person's own lines, §19); a team shares the rest (rules, skills, commands, subagents). An existing `.gitignore` is
/// never rewritten.
const IGNORE: &str = "sessions/\n*.local.*\nhistory\n";

/// One open session journal. Writing goes through `append` only.
#[derive(Debug)]
pub struct Journal {
    path: PathBuf,
    file: File,
    next_seq: u64,
    redactor: Redactor,
}

impl Journal {
    /// A new session under `project`. Its first event (sequence 0) is the session's start: its name and `header`.
    pub fn create(project: &Path, session: &str, header: Value, redactor: Redactor) -> Result<Journal, JournalError> {
        let path = session_path(project, session)?;
        let file = new_append_only(&path)?;
        let mut journal = Journal { path, file, next_seq: 0, redactor };
        journal.append(Kind::SessionStart, json!({"session": session, "header": header}))?;
        Ok(journal)
    }

    /// An existing journal, to continue it. A torn or corrupt file is refused by name: nothing is appended to it.
    pub fn open(path: &Path, redactor: Redactor) -> Result<Journal, JournalError> {
        let events = Journal::read(path)?;
        let file = OpenOptions::new().append(true).open(path).map_err(|e| JournalError::io(path, e))?;
        Ok(Journal { path: path.to_path_buf(), file, next_seq: events.len() as u64, redactor })
    }

    /// Every event of a journal, in order.
    pub fn read(path: &Path) -> Result<Vec<Event>, JournalError> {
        let bytes = fs::read(path).map_err(|e| JournalError::io(path, e))?;
        scan::whole_events(&bytes).map(|(events, _)| events)
    }

    /// Write one event; it is on disk when this returns.
    pub fn append(&mut self, kind: Kind, data: Value) -> Result<u64, JournalError> {
        let event = Event { seq: self.next_seq, t_ms: event::now_ms(), kind, data: self.redactor.clean(data) };
        let mut line = serde_json::to_vec(&event).map_err(|e| JournalError::Encode(e.to_string()))?;
        line.push(b'\n');
        self.file.write_all(&line).map_err(|e| JournalError::io(&self.path, e))?;
        self.file.sync_data().map_err(|e| JournalError::io(&self.path, e))?;
        self.next_seq += 1;
        Ok(event.seq)
    }

    /// Repair a journal whose LAST line is torn: cut that line away, record the repair as an event, and return the
    /// sequence number of the last whole event. Refuses a whole journal and a corrupt one.
    pub fn repair(path: &Path) -> Result<u64, JournalError> {
        let bytes = fs::read(path).map_err(|e| JournalError::io(path, e))?;
        let (last_whole_seq, whole_bytes) = match scan::whole_events(&bytes) {
            Ok(_) => return Err(JournalError::NothingToRepair),
            Err(JournalError::Torn { last_whole_seq, whole_bytes }) => (last_whole_seq, whole_bytes),
            Err(other) => return Err(other),
        };
        let file = OpenOptions::new().write(true).open(path).map_err(|e| JournalError::io(path, e))?;
        file.set_len(whole_bytes).map_err(|e| JournalError::io(path, e))?;
        file.sync_data().map_err(|e| JournalError::io(path, e))?;
        let mut journal = Journal::open(path, Redactor::none())?;
        journal.append(Kind::Repair, json!({"truncated_after_seq": last_whole_seq}))?;
        Ok(last_whole_seq)
    }

    /// A new session holding `parent`'s events up to `at_seq` included, then one event naming the parent.
    pub fn fork(parent: &Path, at_seq: u64, session: &str, redactor: Redactor) -> Result<Journal, JournalError> {
        let events = Journal::read(parent)?;
        if at_seq >= events.len() as u64 {
            return Err(JournalError::NoSuchSeq(at_seq));
        }
        let project = project_of(parent)?;
        let path = session_path(&project, session)?;
        let file = new_append_only(&path)?;
        let mut child = Journal { path, file, next_seq: 0, redactor };
        for event in &events[..=at_seq as usize] {
            child.append(event.kind, event.data.clone())?;
        }
        let parent_name = events[0].data["session"].clone();
        child.append(Kind::Fork, json!({"parent": parent_name, "at_seq": at_seq, "session": session}))?;
        Ok(child)
    }

    /// The journal's file.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Make `<project>/.nibux/sessions/` and the git ignore, as `create` does; gives the sessions directory. A session
    /// calls it before it starts any program: the sandbox lays `.nibux/` read-only only if it exists then (§26).
    /// Never through a link (review finding M-a): `.nibux`, `.nibux/sessions` or `.nibux/.gitignore` that is a link, even
    /// to nothing, is refused by name; the git ignore is created only where nothing is (`create_new`: no link followed).
    pub fn make_dir(project: &Path) -> Result<PathBuf, JournalError> {
        let root = project.join(DIR);
        let sessions = root.join(SESSIONS);
        let ignore = root.join(".gitignore");
        for own in [&root, &sessions, &ignore] {
            not_a_link(own)?;
        }
        fs::create_dir_all(&sessions).map_err(|e| JournalError::io(&sessions, e))?;
        match fs::OpenOptions::new().write(true).create_new(true).open(&ignore) {
            Ok(mut file) => std::io::Write::write_all(&mut file, IGNORE.as_bytes()).map_err(|e| JournalError::io(&ignore, e))?,
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => not_a_link(&ignore)?,   // made meanwhile: still no link
            Err(e) => return Err(JournalError::io(&ignore, e)),
        }
        Ok(sessions)
    }
}

/// Refused by name when `path` is a link (whatever it points to, or nothing).
fn not_a_link(path: &Path) -> Result<(), JournalError> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.file_type().is_symlink() => Err(JournalError::Link(path.to_path_buf())),
        _ => Ok(()),
    }
}

/// `<project>/.nibux/sessions/<session>.jsonl`, the directories made and the git ignore written (`make_dir`). A name
/// that is not one plain path component is refused: a session cannot be written outside its directory.
fn session_path(project: &Path, session: &str) -> Result<PathBuf, JournalError> {
    let plain = !session.is_empty() && session != "." && session != ".."
        && !session.contains(['/', '\\', '\0']);
    if !plain {
        return Err(JournalError::BadName(session.to_string()));
    }
    Ok(Journal::make_dir(project)?.join(format!("{session}.jsonl")))
}

/// The project a journal file belongs to: three levels up from `<project>/.nibux/sessions/<name>.jsonl`.
fn project_of(journal: &Path) -> Result<PathBuf, JournalError> {
    journal.parent().and_then(Path::parent).and_then(Path::parent).map(Path::to_path_buf)
        .ok_or_else(|| JournalError::BadName(journal.display().to_string()))
}

/// A file that did not exist, opened for append only.
fn new_append_only(path: &Path) -> Result<File, JournalError> {
    OpenOptions::new().append(true).create_new(true).open(path).map_err(|e| {
        if e.kind() == std::io::ErrorKind::AlreadyExists {
            JournalError::Exists(path.to_path_buf())
        } else {
            JournalError::io(path, e)
        }
    })
}
