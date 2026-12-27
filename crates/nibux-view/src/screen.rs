//! The screen a person reads: the loop's events in lanes with a gutter (design page §19). Stateful only for drawing:
//! the agent's block in progress, the last call (a result is drawn by what it answers), whether the person was asked.
use crate::highlight::{language, line as code_line};
use crate::markdown::Narrative;
use crate::theme::{Role, Theme, Weight};
use nibux_loop::{LoopEvent, Outcome};
use serde_json::Value;

pub const PERSON_MARK: &str = "›";
pub const TOOL_MARK: &str = "▸";
pub const OUTPUT_MARK: &str = "│";
pub const QUESTION_MARK: &str = "?";
/// A turn's speed is said only when it means something: enough tokens, a time long enough to measure.
pub const SPEED_TOKENS: u64 = 10;
pub const SPEED_SECONDS: f64 = 0.5;
/// Lines of a tool's output shown before the rest is folded.
const SHOWN: usize = 8;

pub struct Screen {
    theme: Theme,
    width: usize,
    narrative: Narrative,
    call: Option<(String, Value)>,
    asked: bool,
    spoke: bool,
}

const PLAIN: Weight = Weight { bold: false, italic: false };
const BOLD: Weight = Weight { bold: true, italic: false };

impl Screen {
    pub fn new(theme: Theme, width: usize) -> Screen {
        Screen { theme, width, narrative: Narrative::new(theme, width), call: None, asked: false, spoke: false }
    }

    fn mark(&self, role: Role, mark: &str) -> String {
        format!("{} ", self.theme.paint(role, PLAIN, mark))
    }

    /// The two-line banner: our name, then the model, the server it is asked of (`host:port`: nibux knows the
    /// address it was given, never which engine answers there) and the sandbox level.
    pub fn banner(&self, model: &str, server: &str, level: &str) -> String {
        format!("{}\n{}\n", self.theme.paint(Role::Accent, BOLD, "NBX Code"),
                self.theme.paint(Role::Dim, PLAIN, &format!("{model} · server {server} · sandbox {level}")))
    }

    /// The prompt the person types at.
    pub fn prompt(&self) -> String {
        self.mark(Role::Accent, PERSON_MARK)
    }

    /// The person's request as a solid block: bold on the request band, the full width.
    pub fn request(&self, text: &str) -> String {
        let room = self.width.saturating_sub(2);
        let mut out = String::new();
        for (i, chunk) in wrap_plain(text, room.saturating_sub(1)).iter().enumerate() {
            let mark = if i == 0 { self.mark(Role::Accent, PERSON_MARK) } else { "  ".to_string() };
            let body = self.theme.paint(Role::Accent, BOLD, &format!(" {chunk}"));
            out.push_str(&format!("{mark}{}\n", self.theme.band(Role::RequestBand, &body, room)));
        }
        out
    }

    /// The text for one event of the loop (empty when nothing is shown for it).
    pub fn event(&mut self, event: &LoopEvent) -> String {
        match event {
            LoopEvent::Text(text) => {
                self.spoke = true;
                self.narrative.push(text)
            }
            LoopEvent::Calling { tool, arguments } => self.calling(tool, arguments),
            LoopEvent::Decided { tool, verdict, rule } if *verdict == "deny" =>
                format!("{}{}\n", self.mark(Role::Error, OUTPUT_MARK), self.theme.paint(Role::Error, PLAIN, &format!("{tool}: refused ({rule})"))),
            LoopEvent::Decided { .. } => String::new(),
            LoopEvent::Result { is_error, output, .. } => self.result(output, *is_error),
            LoopEvent::Turn { number, seconds, writing, generated, shaped } => {
                let rest = self.narrative.finish();
                format!("{rest}{}\n", self.rule(*number, *seconds, *writing, *generated, *shaped))
            }
            LoopEvent::Compacted { summary_tokens } => format!("{}\n", self.theme.paint(Role::Dim, PLAIN,
                &format!("── the conversation was compacted into the model's own summary, {summary_tokens} tokens ──"))),
        }
    }

    fn calling(&mut self, tool: &str, arguments: &str) -> String {
        let rest = self.narrative.finish();
        let read = serde_json::from_str::<Value>(arguments).unwrap_or(Value::Null);
        let line = format!("{}{}  {}", self.mark(Role::Tool, TOOL_MARK), self.theme.paint(Role::Tool, BOLD, tool),
                           cut(&subject(tool, &read, arguments), self.width.saturating_sub(tool.len() + 6)));
        self.call = Some((tool.to_string(), read));
        self.asked = false;
        format!("{rest}{line}\n")
    }

    /// The thin rule at a turn's end: its number, its time, the model's writing speed, and the grammar's mark.
    pub fn rule(&self, number: u32, seconds: f64, writing: f64, generated: u64, shaped: bool) -> String {
        let rate = if writing >= SPEED_SECONDS && generated >= SPEED_TOKENS { format!(" · {:.1} tok/s", generated as f64 / writing) } else { String::new() };
        let grammar = if shaped { " · grammar ✓" } else { "" };
        let label = format!("── turn {number} · {seconds:.1} s{rate}{grammar} ");
        let fill = "─".repeat(self.width.saturating_sub(label.chars().count()));
        self.theme.paint(Role::Dim, PLAIN, &format!("{label}{fill}"))
    }

    fn result(&mut self, output: &str, is_error: bool) -> String {
        let (tool, read) = self.call.clone().unwrap_or_default();
        let action = read.get("action").and_then(Value::as_str).unwrap_or("");
        let path = read.get("path").and_then(Value::as_str).unwrap_or("");
        if is_error {
            return self.folded(output, Role::Error);
        }
        match (tool.as_str(), action) {
            ("read", _) | ("edit", "view") => self.file(output, path),
            ("replace" | "insert", _) | ("edit", "replace" | "insert") if self.asked =>
                self.folded(output.lines().next().unwrap_or(""), Role::Dim),
            ("replace" | "insert", _) | ("edit", "replace" | "insert") => self.diff(output),
            _ => self.folded(output, Role::Dim),
        }
    }

    /// Output dimmed (or red), folded after SHOWN lines.
    fn folded(&self, output: &str, role: Role) -> String {
        let lines: Vec<&str> = output.lines().collect();
        let mark = self.mark(role, OUTPUT_MARK);
        let mut out: String = lines.iter().take(SHOWN)
            .map(|l| format!("{mark}{}\n", self.theme.paint(role, PLAIN, &cut(l, self.width.saturating_sub(2))))).collect();
        if lines.len() > SHOWN {
            out.push_str(&format!("{mark}{}\n", self.theme.paint(Role::Dim, PLAIN, &format!("… {} more lines", lines.len() - SHOWN))));
        }
        if lines.is_empty() {
            out.push_str(&format!("{mark}{}\n", self.theme.paint(Role::Dim, PLAIN, "(no output)")));
        }
        out
    }

    /// A file the tool read (`N\tline`): on the code band, numbers dim, highlighted by its extension; folded.
    fn file(&self, output: &str, path: &str) -> String {
        let lang = language(path);
        let lines: Vec<&str> = output.lines().collect();
        let mark = self.mark(Role::Dim, OUTPUT_MARK);
        let mut out = String::new();
        for l in lines.iter().take(SHOWN) {
            let (n, text) = l.split_once('\t').unwrap_or(("", l));
            let numbered = format!("{} {}", self.theme.paint(Role::Dim, PLAIN, &format!("{n:>3}")), code_line(text, lang, self.theme));
            out.push_str(&format!("{mark}{}\n", self.theme.band(Role::CodeBand, &numbered, self.width.saturating_sub(2))));
        }
        if lines.len() > SHOWN {
            out.push_str(&format!("{mark}{}\n", self.theme.paint(Role::Dim, PLAIN, &format!("… {} more lines", lines.len() - SHOWN))));
        }
        out
    }

    /// An edit's hunk (`  N │ line` context, `- N │` removed, `+ N │` added) as a diff on its bands.
    fn diff(&self, output: &str) -> String {
        let mut lines = output.lines();
        let mark = self.mark(Role::Dim, OUTPUT_MARK);
        let mut out = format!("{mark}{}\n", self.theme.paint(Role::Dim, PLAIN, lines.next().unwrap_or("")));
        for l in lines {
            out.push_str(&format!("{mark}{}\n", self.diff_line(l)));
        }
        out
    }

    fn diff_line(&self, line: &str) -> String {
        let room = self.width.saturating_sub(2);
        match line.chars().next() {
            Some('-') => self.theme.band(Role::RemovedBand, &self.theme.paint(Role::Removed, PLAIN, line), room),
            Some('+') => self.theme.band(Role::AddedBand, &self.theme.paint(Role::Added, PLAIN, line), room),
            _ => self.theme.paint(Role::Dim, PLAIN, line),
        }
    }

    /// The question for a call that asks: the tool and its subject, then what would be done - whole, never cut -
    /// then the rule and `[y/N]`. A later result of an edit then says only where it landed.
    pub fn question(&mut self, tool: &str, arguments: &str, rule: &str) -> String {
        self.asked = true;
        let read = serde_json::from_str::<Value>(arguments).unwrap_or(Value::Null);
        let mut out = format!("{}{} {}  {}\n", self.mark(Role::Question, QUESTION_MARK),
                              self.theme.paint(Role::Question, BOLD, "allow"), self.theme.paint(Role::Tool, BOLD, tool),
                              subject(tool, &read, arguments));
        let text = |key: &str| read.get(key).and_then(Value::as_str);
        if let Some(old) = text("old") {
            old.lines().for_each(|l| out.push_str(&format!("  {}\n", self.diff_line(&format!("- {l}")))));
        }
        for key in ["new", "text"] {
            if let Some(added) = text(key) {
                added.lines().for_each(|l| out.push_str(&format!("  {}\n", self.diff_line(&format!("+ {l}")))));
            }
        }
        if !read.is_object() {
            out.push_str(&format!("  {arguments}\n"));
        }
        out.push_str(&format!("  {} [y/N] ", self.theme.paint(Role::Dim, PLAIN, &format!("({rule})"))));
        out
    }

    /// The server will run only a very slow plan: the model, the plan in plain words, the estimate in words
    /// (`SlowPlan::estimate_words`: "estimated …", or that the server has none); no is the default.
    pub fn slow_plan_question(&mut self, model: &str, plan: &str, estimate: &str) -> String {
        self.asked = true;
        format!("{}{}  {}\n  {plan}, {estimate}\n  This may take a very long time.\n  Continue? [y/N]: ",
                self.mark(Role::Question, QUESTION_MARK), self.theme.paint(Role::Question, BOLD, "very slow plan"),
                self.theme.paint(Role::Tool, BOLD, model))
    }

    /// How a task ended. An answer already streamed is not said twice.
    pub fn ended(&mut self, outcome: &Outcome) -> String {
        let rest = self.narrative.finish();
        let said = match outcome {
            Outcome::Done(answer) if !self.spoke && !answer.is_empty() => {
                let mut n = Narrative::new(self.theme, self.width);
                let text = n.push(&format!("{answer}\n"));
                format!("{text}{}", n.finish())
            }
            Outcome::Done(_) => String::new(),
            Outcome::Cut(why) | Outcome::Stuck(why) | Outcome::Failed(why) | Outcome::NeedsConsent(why) => self.stopped(why),
            Outcome::TurnLimit(turns) => self.stopped(&format!("the task did not end in {turns} turns")),
            Outcome::Cancelled => format!("{}\n", self.theme.paint(Role::Dim, PLAIN, "cancelled")),
        };
        self.spoke = false;
        format!("{rest}{said}")
    }

    /// Under the answer of a task that ended without a call that was refused: what was refused, and what allows it.
    pub fn refused(&self, why: &str) -> String {
        self.stopped(why)
    }

    fn stopped(&self, why: &str) -> String {
        format!("{}{}\n", self.mark(Role::Error, "✗"), self.theme.paint(Role::Error, PLAIN, &format!("stopped: {why}")))
    }
}

/// What matters of a call's arguments, by tool: a command, a path (and where), a pattern, a searched string.
fn subject(tool: &str, read: &Value, raw: &str) -> String {
    let field = |name: &str| read.get(name).and_then(Value::as_str);
    match (tool, field("command"), field("path"), field("action")) {
        (_, Some(command), _, _) => command.to_string(),
        ("insert", _, Some(path), _) => format!("{path}  after line {}", read.get("after_line").and_then(Value::as_u64).unwrap_or(0)),
        (_, _, Some(path), Some(action)) => format!("{action}  {path}"),
        (_, _, Some(path), None) => path.to_string(),
        _ => field("pattern").map(str::to_string).or_else(|| field("text").map(|t| format!("\"{t}\""))).unwrap_or_else(|| raw.to_string()),
    }
}

/// One line, cut at `width` characters with a mark when longer; line breaks shown as a space.
pub fn cut(text: &str, width: usize) -> String {
    let flat: String = text.chars().map(|c| if c == '\n' { ' ' } else { c }).collect();
    if flat.chars().count() <= width {
        return flat;
    }
    format!("{}…", flat.chars().take(width.saturating_sub(1)).collect::<String>())
}

/// Plain words wrapped at `room` columns.
fn wrap_plain(text: &str, room: usize) -> Vec<String> {
    let mut lines = vec![String::new()];
    for word in text.split_whitespace() {
        let last = lines.last_mut().unwrap_or_else(|| unreachable!());
        if !last.is_empty() && last.chars().count() + 1 + word.chars().count() > room {
            lines.push(word.to_string());
        } else {
            if !last.is_empty() {
                last.push(' ');
            }
            last.push_str(word);
        }
    }
    lines
}
