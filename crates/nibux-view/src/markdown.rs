//! The agent's text as a person reads it: its Markdown rendered line by line as it streams (design page §19).
//! Whole lines only — a line is drawn when its end arrives, the rest at the turn's end — so a word is never split
//! by a chunk boundary. Inline code: italic in the code colour, no backticks; `**bold**`; a heading as bold; a list
//! kept; a fenced block on the code band with numbered, highlighted lines. Words wrap at the width behind the gutter.
use crate::highlight::{language, line as code_line, Lang};
use crate::theme::{Role, Theme, Weight};

/// The gutter of the agent's lane: its mark on a block's first line, two spaces after.
pub const AGENT_MARK: &str = "●";

#[derive(Debug)]
pub struct Narrative {
    theme: Theme,
    width: usize,
    pending: String,
    fence: Option<(Option<Lang>, usize)>,
    started: bool,
}

impl Narrative {
    pub fn new(theme: Theme, width: usize) -> Narrative {
        Narrative { theme, width, pending: String::new(), fence: None, started: false }
    }

    /// Whether anything of the current block was drawn.
    pub fn started(&self) -> bool {
        self.started
    }

    /// A chunk of the agent's text: the whole lines it completes, drawn.
    pub fn push(&mut self, chunk: &str) -> String {
        self.pending.push_str(chunk);
        let mut out = String::new();
        while let Some(end) = self.pending.find('\n') {
            let line: String = self.pending.drain(..=end).collect();
            out.push_str(&self.draw(line.trim_end_matches('\n')));
        }
        out
    }

    /// The block ends (a call, a turn's end): what is left, drawn; the next text starts a new block.
    pub fn finish(&mut self) -> String {
        let rest = std::mem::take(&mut self.pending);
        let out = if rest.is_empty() { String::new() } else { self.draw(&rest) };
        self.fence = None;
        self.started = false;
        out
    }

    fn gutter(&mut self) -> String {
        let mark = if self.started { "  ".to_string() } else { format!("{} ", self.theme.paint(Role::Agent, Weight::default(), AGENT_MARK)) };
        self.started = true;
        mark
    }

    fn draw(&mut self, line: &str) -> String {
        if let Some(tag) = line.trim_start().strip_prefix("```") {
            self.fence = match self.fence {
                Some(_) => None,
                None => Some((language(tag.trim()), 0)),
            };
            return String::new();
        }
        if let Some((lang, n)) = self.fence {
            self.fence = Some((lang, n + 1));
            let numbered = format!("{} {}", self.theme.paint(Role::Dim, Weight::default(), &format!("{:>3}", n + 1)), code_line(line, lang, self.theme));
            let gutter = self.gutter();
            return format!("{gutter}{}\n", self.theme.band(Role::CodeBand, &numbered, self.width.saturating_sub(2)));
        }
        if line.trim().is_empty() {
            return if self.started { "\n".to_string() } else { String::new() };
        }
        let (words, indent) = self.words(line);
        self.wrapped(&words, indent)
    }

    /// The line's words with their emphasis, and the indent its continuation lines keep (a list item's text).
    fn words(&self, line: &str) -> (Vec<(String, Weight, bool)>, usize) {
        let trimmed = line.trim_start();
        let heading = trimmed.starts_with('#');
        let body = if heading { trimmed.trim_start_matches('#').trim_start() } else { line };
        let marker = body.trim_start().split(' ').next().unwrap_or("");
        let list = marker == "-" || marker == "*" || (marker.ends_with('.') && marker[..marker.len() - 1].chars().all(|c| c.is_ascii_digit()) && marker.len() > 1);
        let indent = if list { body.len() - body.trim_start().len() + marker.len() + 1 } else { 0 };
        (inline(body, heading), indent)
    }

    fn wrapped(&mut self, words: &[(String, Weight, bool)], indent: usize) -> String {
        let room = self.width.saturating_sub(2).max(10);
        let mut out = String::new();
        let mut current = String::new();
        let (mut used, mut fresh) = (0, true);
        for (word, weight, code) in words {
            let len = word.chars().count();
            if !fresh && used + 1 + len > room {
                let gutter = self.gutter();
                out.push_str(&format!("{gutter}{current}\n"));
                current = " ".repeat(indent);
                (used, fresh) = (indent, true);
            }
            if !fresh {
                current.push(' ');
                used += 1;
            }
            fresh = false;
            let role = if *code { Role::Code } else { Role::Agent };
            current.push_str(&if *code || weight.bold { self.theme.paint(role, *weight, word) } else { word.clone() });
            used += len;
        }
        let gutter = self.gutter();
        out.push_str(&format!("{gutter}{current}\n"));
        out
    }
}

/// A line's words, each with its emphasis and whether it is code: `code` (backticks dropped), `**bold**`; a heading
/// is bold throughout.
fn inline(text: &str, heading: bool) -> Vec<(String, Weight, bool)> {
    let mut words = Vec::new();
    let (mut code, mut bold) = (false, heading);
    for raw in text.split(' ').filter(|w| !w.is_empty()) {
        let mut word = String::new();
        let mut chars = raw.chars().peekable();
        let (mut word_code, mut word_bold) = (code, bold);
        while let Some(c) = chars.next() {
            if c == '`' {
                code = !code;
                word_code |= code;
            } else if c == '*' && chars.peek() == Some(&'*') {
                chars.next();
                bold = !bold || heading;
                word_bold |= bold;
            } else {
                word.push(c);
            }
        }
        if !word.is_empty() {
            words.push((word, Weight { bold: word_bold, italic: word_code }, word_code));
        }
    }
    words
}
