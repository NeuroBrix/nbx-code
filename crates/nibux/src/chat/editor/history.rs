//! The lines typed in this project's chats, oldest first, in `<project>/.nibux/history` (one per line, the last
//! `MOST` kept). The person's own: git ignores it and the trust inventory leaves it out. Only lines typed at the chat's
//! prompt come here; the answer to a question (y/N) is read elsewhere and never does.
//!
//! The file comes with the project, so it is never read nor written through a link (qa 1430 B2): it is opened
//! without following one and without blocking, judged on the handle (a regular file only), read within a bound, and
//! written as a new file renamed over it (a rename replaces the name, never what a link points to). One that is not
//! a regular file is refused by name; the chat then keeps its lines for itself only.
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

/// How many lines are kept.
pub(crate) const MOST: usize = 500;

/// The most bytes read of the file: its end, where its last lines are.
const MOST_BYTES: u64 = 1 << 20;

/// The file as the person reads its name.
const SHOWN: &str = ".nibux/history";

pub(crate) struct History {
    file: PathBuf,
    lines: Vec<String>,
    /// Why the file is neither read nor written (said once by the chat); `None` when it is used.
    refused: Option<String>,
}

impl History {
    /// The project's history; empty when there is none or it cannot be read (a convenience, never a reason to stop).
    pub(crate) fn of(project: &Path) -> History {
        let file = project.join(".nibux").join("history");
        let (text, refused) = match read(&file) {
            Ok(text) => (text, None),
            Err(why) => (String::new(), why),
        };
        let mut lines: Vec<String> = text.lines().filter(|l| !l.trim().is_empty()).map(str::to_string).collect();
        lines.drain(..lines.len().saturating_sub(MOST));
        History { file, lines, refused }
    }

    pub(crate) fn lines(&self) -> &[String] {
        &self.lines
    }

    /// Why the project's history file is not used, when it is not.
    pub(crate) fn refused(&self) -> Option<&str> {
        self.refused.as_deref()
    }

    /// A line typed: kept unless it is blank or the last one again, then the file written (a failure to write is
    /// passed over, as a failure to read is).
    pub(crate) fn push(&mut self, line: &str) {
        if line.trim().is_empty() || self.lines.last().is_some_and(|last| last == line) {
            return;
        }
        self.lines.push(line.to_string());
        self.lines.drain(..self.lines.len().saturating_sub(MOST));
        if self.refused.is_none() {
            let _ = write(&self.file, &self.lines.iter().map(|l| format!("{l}\n")).collect::<String>());
        }
    }
}

/// The file's text (its last `MOST_BYTES`), `Err(None)` when there is none, `Err(Some(why))` when it is refused.
fn read(file: &Path) -> Result<String, Option<String>> {
    let mut options = std::fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    let is_link = || std::fs::symlink_metadata(file).is_ok_and(|m| m.file_type().is_symlink());
    if is_link() {
        return Err(Some(link_said()));
    }
    let mut handle = match options.open(file) {
        Ok(handle) => handle,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Err(None),
        Err(_) if is_link() => return Err(Some(link_said())),
        Err(e) => return Err(Some(format!("{SHOWN}: {e}: the chat's history is not used (kept for this chat only)"))),
    };
    let found = handle.metadata().map_err(|e| Some(format!("{SHOWN}: {e}")))?;
    if !found.is_file() {
        return Err(Some(format!("{SHOWN} is not a regular file: the chat's history is neither read nor written (kept for this \
                                 chat only)")));
    }
    if found.len() > MOST_BYTES {
        handle.seek(SeekFrom::End(-(MOST_BYTES as i64))).map_err(|e| Some(format!("{SHOWN}: {e}")))?;
    }
    let mut bytes = Vec::new();
    handle.take(MOST_BYTES).read_to_end(&mut bytes).map_err(|e| Some(format!("{SHOWN}: {e}")))?;
    let text = String::from_utf8_lossy(&bytes).into_owned();
    Ok(if found.len() > MOST_BYTES { text.split_once('\n').map_or(String::new(), |(_, rest)| rest.to_string()) } else { text })
}

fn link_said() -> String {
    format!("{SHOWN} is a link: the chat's history is neither read nor written through it (kept for this chat only)")
}

/// `text` as the whole new file: written beside it (a new name, made here), then renamed over it. Its folder is the
/// project's `.nibux`, made at the session's start where it is no link (`Journal::make_dir`).
fn write(file: &Path, text: &str) -> std::io::Result<()> {
    use std::io::Write;
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let fresh = file.with_extension(format!("{}.new", std::process::id()));
    let mut out = std::fs::OpenOptions::new().write(true).create_new(true).open(&fresh)?;
    let written = out.write_all(text.as_bytes()).and_then(|()| std::fs::rename(&fresh, file));
    if written.is_err() {
        let _ = std::fs::remove_file(&fresh);
    }
    written
}

#[cfg(test)]
mod tests {
    use super::*;

    fn project(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("nibux-history-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_line_is_kept_in_the_projects_file_and_read_back_by_the_next_chat() {
        let p = project("kept");
        let mut h = History::of(&p);
        assert!(h.lines().is_empty(), "no file: nothing");
        for line in ["one", "  ", "two", "two", "one"] {
            h.push(line);
        }
        assert_eq!(h.lines(), ["one", "two", "one"], "a blank line and the same line twice in a row are not kept");
        assert_eq!(std::fs::read_to_string(p.join(".nibux/history")).unwrap(), "one\ntwo\none\n");
        assert_eq!(History::of(&p).lines(), ["one", "two", "one"]);
    }

    #[test]
    fn only_the_last_lines_are_kept() {
        let p = project("bounded");
        let mut h = History::of(&p);
        for i in 0..MOST + 20 {
            h.push(&format!("line {i}"));
        }
        let read = History::of(&p);
        assert_eq!(read.lines().len(), MOST);
        assert_eq!((read.lines()[0].as_str(), read.lines()[MOST - 1].as_str()), ("line 20", "line 519"));
        std::fs::write(p.join(".nibux/history"), (0..MOST + 3).map(|i| format!("{i}\n")).collect::<String>()).unwrap();
        assert_eq!(History::of(&p).lines()[0], "3", "a longer file is read for its last lines");
    }

    /// qa 1430 B2: `.nibux/history` comes with the project; a link there (to `~/.bashrc`, say) is neither read nor
    /// written through, and the refusal is said; a FIFO there does not block the chat.
    #[cfg(unix)]
    #[test]
    fn a_history_that_is_a_link_or_not_a_regular_file_is_neither_read_nor_written_and_said() {
        let p = project("link");
        let outside = p.with_extension("outside");
        std::fs::write(&outside, "PLANTED\n").unwrap();
        std::fs::create_dir_all(p.join(".nibux")).unwrap();
        std::os::unix::fs::symlink(&outside, p.join(".nibux/history")).unwrap();
        let mut h = History::of(&p);
        assert!(h.lines().is_empty(), "the link's target was read: {:?}", h.lines());
        assert!(h.refused().is_some_and(|why| why.contains(".nibux/history") && why.contains("link")), "{:?}", h.refused());
        h.push("typed");
        assert_eq!(std::fs::read_to_string(&outside).unwrap(), "PLANTED\n", "written through the link");
        assert_eq!(h.lines(), ["typed"], "kept for this chat, in memory");
        let fifo = project("fifo");
        std::fs::create_dir_all(fifo.join(".nibux")).unwrap();
        let made = std::process::Command::new("mkfifo").arg(fifo.join(".nibux/history")).status().unwrap();
        assert!(made.success());
        let (tx, rx) = std::sync::mpsc::channel();
        let dir = fifo.clone();
        std::thread::spawn(move || { let _ = tx.send(History::of(&dir).refused().map(str::to_string)); });
        let said = rx.recv_timeout(std::time::Duration::from_secs(5)).expect("a FIFO as the history blocked the chat");
        assert!(said.is_some_and(|why| why.contains("not a regular file")), "a FIFO is refused by name");
        let _ = std::fs::remove_file(&outside);
    }
}
