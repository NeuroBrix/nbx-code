//! The lines typed in this project's chats, oldest first, in `<project>/.nibux/history` (one per line, the last
//! `MOST` kept). The person's own: git ignores it and the trust inventory leaves it out. Only lines typed at the chat's
//! prompt come here; the answer to a question (y/N) is read elsewhere and never does.
use std::path::{Path, PathBuf};

/// How many lines are kept.
pub(crate) const MOST: usize = 500;

pub(crate) struct History {
    file: PathBuf,
    lines: Vec<String>,
}

impl History {
    /// The project's history; empty when there is none or it cannot be read (a convenience, never a reason to stop).
    pub(crate) fn of(project: &Path) -> History {
        let file = project.join(".nibux").join("history");
        let text = std::fs::read_to_string(&file).unwrap_or_default();
        let mut lines: Vec<String> = text.lines().filter(|l| !l.trim().is_empty()).map(str::to_string).collect();
        lines.drain(..lines.len().saturating_sub(MOST));
        History { file, lines }
    }

    pub(crate) fn lines(&self) -> &[String] {
        &self.lines
    }

    /// A line typed: kept unless it is blank or the last one again, then the file written (a failure to write is
    /// passed over, as a failure to read is).
    pub(crate) fn push(&mut self, line: &str) {
        if line.trim().is_empty() || self.lines.last().is_some_and(|last| last == line) {
            return;
        }
        self.lines.push(line.to_string());
        self.lines.drain(..self.lines.len().saturating_sub(MOST));
        if let Some(dir) = self.file.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let _ = std::fs::write(&self.file, self.lines.iter().map(|l| format!("{l}\n")).collect::<String>());
    }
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
}
