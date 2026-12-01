//! What the journal refuses, each by name.
use std::fmt;
use std::path::{Path, PathBuf};

#[derive(Debug)]
pub enum JournalError {
    /// A session name that is not one plain path component.
    BadName(String),
    /// The session's journal already exists: it is never created over.
    Exists(PathBuf),
    /// The last line is not a whole event (a write cut short). `whole_bytes` is where the whole events end.
    Torn { last_whole_seq: u64, whole_bytes: u64 },
    /// A line that is not the last is broken, or the sequence does not count up from 0. `line` counts from 1.
    Corrupt { line: usize, why: String },
    /// `repair` was asked for a journal that is whole.
    NothingToRepair,
    /// `fork` was asked at a sequence number the parent does not hold.
    NoSuchSeq(u64),
    /// An event could not be written as JSON.
    Encode(String),
    /// One of nibux's own paths (`.nibux`, `.nibux/sessions`, `.nibux/.gitignore`) is a link: never written through.
    Link(PathBuf),
    /// The file system refused.
    Io { path: PathBuf, why: String },
}

impl JournalError {
    pub(crate) fn io(path: &Path, e: std::io::Error) -> JournalError {
        JournalError::Io { path: path.to_path_buf(), why: e.to_string() }
    }
}

impl fmt::Display for JournalError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            JournalError::BadName(name) => write!(f, "a session name is one plain file name, not {name:?}"),
            JournalError::Exists(path) => write!(f, "the journal {} exists: a session is never created over", path.display()),
            JournalError::Torn { last_whole_seq, whole_bytes } => write!(
                f, "the journal's last line is torn (a write cut short); its last whole event is {last_whole_seq}. To go on \
                    with it, copy it without the torn line, beside it in the project's .nibux/sessions/ (`head -c \
                    {whole_bytes} <journal> > <copy>.jsonl`), and continue the copy with --resume <copy>.jsonl; or start a \
                    new session"),
            JournalError::Corrupt { line, why } => write!(f, "the journal is corrupt at line {line}: {why}"),
            JournalError::NothingToRepair => write!(f, "the journal is whole: nothing to repair"),
            JournalError::NoSuchSeq(seq) => write!(f, "the journal holds no event {seq}"),
            JournalError::Encode(why) => write!(f, "an event could not be written: {why}"),
            JournalError::Link(path) => write!(
                f, "{} is a link: nibux writes its own files only in real folders and files of the project, never \
                    through a link (remove it; nibux makes it again)", path.display()),
            JournalError::Io { path, why } => write!(f, "{}: {why}", path.display()),
        }
    }
}

impl std::error::Error for JournalError {}
