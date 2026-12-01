//! The line being typed: its characters, the cursor, and the walk through the history. Pure: a key in, the new
//! state out, tested without a terminal. A character is one step and one column (a wide character, CJK or an emoji,
//! takes two columns on screen: approximated as one).
use super::keys::Key;

/// What a key did to the line.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Outcome {
    Editing,
    /// Enter: the line typed.
    Done(String),
    /// Ctrl-D on an empty line: the end, as `/quit`.
    End,
}

pub(crate) struct Edit<'h> {
    chars: Vec<char>,
    cursor: usize,
    history: &'h [String],
    /// Which history line is shown; `history.len()` is the line being typed.
    at: usize,
    /// The line being typed, kept while the history is walked.
    draft: Vec<char>,
}

impl<'h> Edit<'h> {
    pub(crate) fn new(history: &'h [String]) -> Edit<'h> {
        Edit { chars: Vec::new(), cursor: 0, history, at: history.len(), draft: Vec::new() }
    }

    pub(crate) fn press(&mut self, key: Key) -> Outcome {
        match key {
            Key::Enter => return Outcome::Done(self.chars.iter().collect()),
            Key::CtrlD if self.chars.is_empty() => return Outcome::End,
            Key::Char(c) => {
                self.chars.insert(self.cursor, c);
                self.cursor += 1;
            }
            Key::Left => self.cursor = self.cursor.saturating_sub(1),
            Key::Right => self.cursor = (self.cursor + 1).min(self.chars.len()),
            Key::Home => self.cursor = 0,
            Key::End => self.cursor = self.chars.len(),
            Key::Backspace if self.cursor > 0 => {
                self.cursor -= 1;
                self.chars.remove(self.cursor);
            }
            Key::Delete | Key::CtrlD if self.cursor < self.chars.len() => {
                self.chars.remove(self.cursor);
            }
            Key::ToStart => {
                self.chars.drain(..self.cursor);
                self.cursor = 0;
            }
            Key::ToEnd => self.chars.truncate(self.cursor),
            Key::WordBack => self.word_back(),
            Key::Up => self.walk(-1),
            Key::Down => self.walk(1),
            _ => {}
        }
        Outcome::Editing
    }

    /// The spaces before the cursor, then the word before them.
    fn word_back(&mut self) {
        let mut start = self.cursor;
        while start > 0 && self.chars[start - 1].is_whitespace() {
            start -= 1;
        }
        while start > 0 && !self.chars[start - 1].is_whitespace() {
            start -= 1;
        }
        self.chars.drain(start..self.cursor);
        self.cursor = start;
    }

    /// One line older (`-1`) or newer (`1`) in the history; past the newest, the line being typed comes back.
    fn walk(&mut self, step: isize) {
        let Some(to) = self.at.checked_add_signed(step).filter(|to| *to <= self.history.len()) else { return };
        if self.at == self.history.len() {
            self.draft = self.chars.clone();
        }
        self.at = to;
        self.chars = match self.history.get(to) {
            Some(line) => line.chars().collect(),
            None => self.draft.clone(),
        };
        self.cursor = self.chars.len();
    }

    /// What fits in `room` columns around the cursor, and the cursor's column in it: the whole line when it fits,
    /// else a window that keeps the cursor in sight.
    pub(crate) fn view(&self, room: usize) -> (String, usize) {
        let room = room.max(1);
        let start = (self.cursor + 1).saturating_sub(room);
        let end = (start + room).min(self.chars.len());
        (self.chars[start..end].iter().copied().map(visible).collect(), self.cursor - start)
    }
}

/// A character as it is drawn: a control character (from a recalled or pasted line) never reaches the terminal, it is
/// drawn as one visible character — its picture (`␛` for ESC), `␡` for DEL, `�` for the others (qa 1430 B2).
fn visible(c: char) -> char {
    match c {
        '\0'..='\x1f' => char::from_u32(0x2400 + c as u32).unwrap_or('\u{fffd}'),
        '\x7f' => '\u{2421}',
        c if c.is_control() => '\u{fffd}',
        c => c,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn typed(edit: &mut Edit, text: &str) {
        for c in text.chars() {
            edit.press(Key::Char(c));
        }
    }

    fn state(edit: &Edit) -> (String, usize) {
        (edit.chars.iter().collect(), edit.cursor)
    }

    #[test]
    fn the_cursor_moves_by_characters_and_the_line_is_edited_where_it_stands() {
        let mut e = Edit::new(&[]);
        typed(&mut e, "naïve 中");
        assert_eq!(state(&e), ("naïve 中".to_string(), 7), "one step per character, never per byte");
        e.press(Key::Left);
        e.press(Key::Backspace);
        assert_eq!(state(&e), ("naïve中".to_string(), 5));
        e.press(Key::Home);
        e.press(Key::Delete);
        typed(&mut e, "N");
        assert_eq!(state(&e), ("Naïve中".to_string(), 1));
        e.press(Key::Right);
        e.press(Key::Right);
        e.press(Key::Backspace);
        assert_eq!(state(&e), ("Nave中".to_string(), 2), "the ï goes whole");
        e.press(Key::End);
        e.press(Key::Right);
        e.press(Key::Delete);
        assert_eq!(state(&e), ("Nave中".to_string(), 5), "nothing past the end");
        e.press(Key::Home);
        e.press(Key::Left);
        e.press(Key::Backspace);
        assert_eq!(state(&e), ("Nave中".to_string(), 0), "nothing before the start");
    }

    #[test]
    fn ctrl_u_k_and_w_delete_to_the_start_to_the_end_and_the_word_before() {
        let mut e = Edit::new(&[]);
        typed(&mut e, "run the  tests now");
        for _ in 0..4 {
            e.press(Key::Left);
        }
        e.press(Key::WordBack);
        assert_eq!(state(&e), ("run the   now".to_string(), 9));
        e.press(Key::WordBack);
        assert_eq!(state(&e), ("run  now".to_string(), 4), "the spaces before, then the word");
        e.press(Key::ToEnd);
        assert_eq!(state(&e), ("run ".to_string(), 4));
        e.press(Key::Left);
        e.press(Key::ToStart);
        assert_eq!(state(&e), (" ".to_string(), 0));
        e.press(Key::WordBack);
        assert_eq!(state(&e), (" ".to_string(), 0), "nothing before the start");
    }

    #[test]
    fn up_and_down_walk_the_history_and_the_line_being_typed_comes_back() {
        let history = ["first".to_string(), "second".to_string()];
        let mut e = Edit::new(&history);
        typed(&mut e, "dra");
        e.press(Key::Up);
        assert_eq!(state(&e), ("second".to_string(), 6));
        e.press(Key::Up);
        e.press(Key::Up);
        assert_eq!(state(&e), ("first".to_string(), 5), "the oldest stays");
        e.press(Key::Down);
        e.press(Key::Down);
        assert_eq!(state(&e), ("dra".to_string(), 3), "the draft comes back");
        e.press(Key::Down);
        assert_eq!(state(&e), ("dra".to_string(), 3));
        e.press(Key::Up);
        typed(&mut e, "!");
        assert_eq!(e.press(Key::Enter), Outcome::Done("second!".to_string()), "a recalled line edited is a new line");
    }

    #[test]
    fn enter_gives_the_line_and_ctrl_d_ends_only_an_empty_one() {
        let mut e = Edit::new(&[]);
        typed(&mut e, "ab");
        e.press(Key::Home);
        assert_eq!(e.press(Key::CtrlD), Outcome::Editing, "on a line, Ctrl-D deletes");
        assert_eq!(state(&e), ("b".to_string(), 0));
        assert_eq!(e.press(Key::Enter), Outcome::Done("b".to_string()));
        assert_eq!(Edit::new(&[]).press(Key::CtrlD), Outcome::End);
        let mut other = Edit::new(&[]);
        assert_eq!(other.press(Key::Other), Outcome::Editing);
        assert_eq!(state(&other), (String::new(), 0));
    }

    #[test]
    fn a_line_wider_than_the_room_is_shown_around_the_cursor() {
        let mut e = Edit::new(&[]);
        typed(&mut e, "abcdefghij");
        assert_eq!(e.view(20), ("abcdefghij".to_string(), 10));
        assert_eq!(e.view(4), ("hij".to_string(), 3), "the end, the cursor after it");
        e.press(Key::Home);
        assert_eq!(e.view(4), ("abcd".to_string(), 0));
        for _ in 0..5 {
            e.press(Key::Right);
        }
        assert_eq!(e.view(4), ("cdef".to_string(), 3));
    }

    /// qa 1430 B2: a line recalled from the history (a file that came with the project) or pasted may hold control
    /// characters: each is drawn as one visible character, never sent to the terminal.
    #[test]
    fn a_control_character_in_the_line_is_drawn_visible_one_column_each() {
        let history = vec!["a\x1b[2Jb\u{9b}c\x7f".to_string()];
        let mut edit = Edit::new(&history);
        edit.press(Key::Up);
        let (shown, column) = edit.view(40);
        assert_eq!(shown, "a\u{241b}[2Jb\u{fffd}c\u{2421}");
        assert!(!shown.chars().any(char::is_control), "{shown:?}");
        assert_eq!(column, 9, "one column per character, as before");
    }
}
