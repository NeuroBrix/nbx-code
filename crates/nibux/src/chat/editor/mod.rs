//! The chat's own line editor (design page §19; plan §3.9: std and the C library's termios, no readline crate):
//! left and right, Home and End (Ctrl-A, Ctrl-E), Backspace and Delete, Ctrl-U, Ctrl-K, Ctrl-W, up and down through
//! the project's history. A pure core (`keys`: bytes to keys; `line`: a key to the new line) and a thin terminal layer
//! (`terminal`, and `read` below). Used only when both standard input and output are terminals: a pipe reads plain
//! lines, as before.
mod history;
mod keys;
mod line;
mod terminal;

use history::History;
use line::{Edit, Outcome};
use std::io::{self, ErrorKind, Read, Write};
use std::path::Path;

pub(crate) use terminal::restore;

/// What the person typed: a line, or the end (Ctrl-D on an empty line, or the end of input).
pub(crate) enum Typed {
    Line(String),
    End,
}

pub(crate) struct Editor {
    history: History,
    columns: usize,
}

impl Editor {
    /// The editor of a chat in `project`, on a terminal `columns` wide.
    pub(crate) fn new(project: &Path, columns: usize) -> Editor {
        Editor { history: History::of(project), columns }
    }

    /// Why the project's history file is not used, when it is not (said once by the chat).
    pub(crate) fn refused(&self) -> Option<&str> {
        self.history.refused()
    }

    /// One line, typed after `prompt`; kept in the history when it is not blank.
    pub(crate) fn read(&mut self, prompt: &str) -> io::Result<Typed> {
        let _raw = terminal::Raw::enter()?;
        let typed = self.keys(prompt)?;
        if let Typed::Line(line) = &typed {
            self.history.push(line);
        }
        Ok(typed)
    }

    /// Keys read one byte at a time (nothing past the line is taken), each drawn as it changes the line.
    fn keys(&self, prompt: &str) -> io::Result<Typed> {
        let mut edit = Edit::new(self.history.lines());
        let (mut pending, mut byte) = (Vec::new(), [0u8; 1]);
        let mut out = io::stdout();
        self.draw(&mut out, prompt, &edit)?;
        loop {
            match io::stdin().lock().read(&mut byte) {
                Ok(0) => return finished(&mut out, Typed::End),
                Ok(_) => pending.push(byte[0]),
                Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                Err(e) => return Err(e),
            }
            while let Some((key, used)) = keys::decode(&pending) {
                pending.drain(..used);
                match edit.press(key) {
                    Outcome::Editing => self.draw(&mut out, prompt, &edit)?,
                    Outcome::Done(line) => return finished(&mut out, Typed::Line(line)),
                    Outcome::End => return finished(&mut out, Typed::End),
                }
            }
        }
    }

    /// The prompt and what fits of the line on one row, the rest of the row cleared, the cursor put back in place.
    fn draw(&self, out: &mut impl Write, prompt: &str, edit: &Edit) -> io::Result<()> {
        let before = visible_width(prompt);
        let (shown, column) = edit.view(self.columns.saturating_sub(before + 1));
        let to = before + column;
        let back = if to > 0 { format!("\r\x1b[{to}C") } else { "\r".to_string() };
        write!(out, "\r{prompt}{shown}\x1b[K{back}")?;
        out.flush()
    }
}

/// The line ends: the cursor to the next row, as a typed Enter leaves it.
fn finished(out: &mut impl Write, typed: Typed) -> io::Result<Typed> {
    write!(out, "\r\n")?;
    out.flush()?;
    Ok(typed)
}

/// The columns `text` takes: its characters, its escape sequences (colours) none.
fn visible_width(text: &str) -> usize {
    let mut width = 0;
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c == '\x1b' {
            if chars.next() == Some('[') {
                for c in chars.by_ref() {
                    if ('\x40'..='\x7e').contains(&c) {
                        break;
                    }
                }
            }
        } else if !c.is_control() {
            width += 1;
        }
    }
    width
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_prompts_width_counts_its_characters_not_its_colours() {
        assert_eq!(visible_width("› "), 2);
        assert_eq!(visible_width("\x1b[38;2;1;2;3m›\x1b[0m "), 2);
        assert_eq!(visible_width("\n› "), 2);
    }

    #[test]
    fn a_line_is_drawn_on_one_row_and_the_cursor_put_back_after_the_prompt() {
        let editor = Editor { history: History::of(Path::new("/nonexistent-nibux-project")), columns: 10 };
        let mut edit = Edit::new(&[]);
        for c in "hello world".chars() {
            edit.press(keys::Key::Char(c));
        }
        edit.press(keys::Key::Home);
        let mut out = Vec::new();
        editor.draw(&mut out, "› ", &edit).unwrap();
        assert_eq!(String::from_utf8(out).unwrap(), "\r› hello w\x1b[K\r\x1b[2C", "7 columns of 10 for the line");
        let mut out = Vec::new();
        editor.draw(&mut out, "", &Edit::new(&[])).unwrap();
        assert_eq!(String::from_utf8(out).unwrap(), "\r\x1b[K\r");
    }
}
