//! The editor tool: view, create, replace, insert - every read and write done by a confined command.
use crate::bound::bounded;
use crate::{text, Context, Effect, ToolResult, ToolSpec};
use nibux_permissions::{refusal, sandbox_denied, READ_ONLY};
use nibux_sandbox::Level;
use serde_json::{json, Value};

const ACTIONS: &str = "view, create, replace, insert";

pub(crate) fn spec() -> ToolSpec {
    ToolSpec {
        name: "edit",
        description: "View or change a text file of the project (paths relative to the project). Actions: view \
                      (numbered lines: the numbers and the tab after them are the view's, never written back); create (a new file from `text`; never over an existing one); replace (`old` \
                      by `new`: `old` must be exactly one place in the file); insert (`text` after line \
                      `after_line` as view numbers it, 0 for the top; omit `after_line` to add at the end of the file).",
        parameters: json!({"type": "object", "required": ["action", "path"], "additionalProperties": false,
            "properties": {"action": {"type": "string", "enum": ["view", "create", "replace", "insert"]},
                           "path": {"type": "string"}, "text": {"type": "string"}, "old": {"type": "string"},
                           "new": {"type": "string"}, "after_line": {"type": "integer"}}}),
        effect: Effect::Writes,
        subject: Some(("path", crate::SubjectKind::Path)),
    }
}

pub(crate) fn run(context: &Context, arguments: &Value) -> ToolResult {
    let (action, path) = match (text(arguments, "action", "edit"), text(arguments, "path", "edit")) {
        (Ok(action), Ok(path)) => (action, path),
        (Err(refusal), _) | (_, Err(refusal)) => return refusal,
    };
    let done = match action {
        "view" => read(context, path, "edit").map(|content| numbered(&as_lf(&content))),
        "create" => create(context, path, arguments, "edit"),
        "replace" => replace(context, path, arguments, "edit"),
        "insert" => insert(context, path, arguments, "edit"),
        other => Err(ToolResult::error(format!("edit: no action {other:?}; the actions are: {ACTIONS}"))),
    };
    match done {
        Ok(output) => ToolResult { output: bounded(output), is_error: false, stripped: Vec::new() },
        Err(refusal) => refusal,
    }
}

/// A new file from `text`, written as given (a new file has no view to copy numbers from); never over an existing one.
/// (`who`: the tool named in what is said back.)
pub(crate) fn create(context: &Context, path: &str, arguments: &Value, who: &str) -> Result<String, ToolResult> {
    let new = text(arguments, "text", who)?;
    write(context, path, new, true, who).map(|()| format!("created {path}"))
}

pub(crate) fn replace(context: &Context, path: &str, arguments: &Value, who: &str) -> Result<String, ToolResult> {
    let content = read(context, path, who)?;
    let endings = Endings::of(&content);
    let (old, new) = (endings.of_file(given(arguments, "old", who, &content)?), endings.of_file(given(arguments, "new", who, &content)?));
    let (old, new) = (old.as_str(), new.as_str());
    match content.matches(old).count() {
        1 => {
            let changed = content.replacen(old, new, 1);
            let (at, span) = (content.find(old).unwrap_or(0), |t: &str| t.matches('\n').count() + usize::from(!t.ends_with('\n')));
            let start = crate::hunk::line_of(&content, at);
            let said = format!("replaced in {path} at line {}:", start + 1);
            write(context, path, &changed, false, who)
                .map(|()| crate::hunk::hunk(&said, &as_lf(&content), &as_lf(&changed), start, span(old), span(new)))
        }
        0 => Err(ToolResult::error(format!("{who}: `old` was not found in {path}: nothing changed"))),
        n => Err(ToolResult::error(format!("{who}: `old` is at {n} places in {path}: give more of the text around the one meant; nothing changed"))),
    }
}

pub(crate) fn insert(context: &Context, path: &str, arguments: &Value, who: &str) -> Result<String, ToolResult> {
    text(arguments, "text", who)?;
    let asked = match arguments.get("after_line") {
        None => None,
        Some(number) => Some(number.as_u64().ok_or_else(|| ToolResult::error(format!(
            "{who}: `after_line` is a line number as the view shows it (0 for the top); leave it out to add at the end of the file")))? as usize),
    };
    let content = read(context, path, who)?;
    let written = given(arguments, "text", who, &content)?;
    let endings = Endings::of(&content);
    let new = endings.of_file(written);
    let new = new.as_str();
    let mut lines: Vec<&str> = content.split_inclusive('\n').collect();
    let asked = asked.unwrap_or(lines.len());
    if asked > lines.len() {
        return Err(ToolResult::error(format!("{who}: {path} has {} lines; `after_line` {asked} is past its end; nothing changed", lines.len())));
    }
    if let Some(end) = python(path, &content).then(|| splits_a_block(&lines, asked, new)).flatten() {
        let start = asked.max(1);
        return Err(ToolResult::error(format!(
            "{who}: after line {asked} would split the block of `{}` (lines {start}-{end}) in {path}: insert after line {end}, \
             or omit `after_line` to add at the end of the file; nothing changed", lines[start - 1].trim())));
    }
    let after = asked;
    // a last line without its newline gets one before a text that follows it: the text starts on a line of its own
    let ended = lines.last().map(|last| format!("{last}{}", endings.of_file("\n")));
    if after == lines.len() && after > 0 && !content.ends_with('\n') {
        lines[after - 1] = ended.as_deref().unwrap_or_default();
    }
    lines.insert(after, new);
    let changed = lines.concat();
    let said = format!("inserted after line {after} of {path}:");
    write(context, path, &changed, false, who)
        .map(|()| crate::hunk::hunk(&said, &as_lf(&content), &as_lf(&changed), after, 0, new.lines().count().max(1)))
}

/// Whether a file is Python (`.py`, `.pyi`, or a `#!` line naming python): there, and only there, a text that starts
/// less indented than the block it lands in can never be valid code, so `splits_a_block` is checked. Elsewhere a line at
/// column 0 inside a block is often meant (C's `#ifdef`, a label, a heredoc's end) and is written where asked.
fn python(path: &str, content: &str) -> bool {
    let extension = std::path::Path::new(path).extension().and_then(|e| e.to_str()).unwrap_or("");
    matches!(extension, "py" | "pyi") || content.lines().next().is_some_and(|first| first.starts_with("#!") && first.contains("python"))
}

/// Whether a text asked after line `after` of a Python file would cut a block in two: its first line is less indented
/// than the line that follows, which it would cut from its block (a function's body from its `def`). Then the line
/// the block ends at (its more indented lines and the blank lines between them), for the refusal to name; the text is
/// never moved behind the model's back. Seen with two model families adding a function to a file that ends in code:
/// both asked after the `def` line, Qwen2.5 even with the end of the file shown and `after_line` optional.
fn splits_a_block(lines: &[&str], after: usize, text: &str) -> Option<usize> {
    let indent = |line: &str| line.len() - line.trim_start_matches([' ', '\t']).len();
    let first = text.lines().find(|line| !line.trim().is_empty())?;
    let deeper = |line: &str| !line.trim().is_empty() && indent(line) > indent(first);
    if !lines.get(after).is_some_and(|line| deeper(line)) {
        return None;
    }
    let mut end = after;
    for (at, line) in lines.iter().enumerate().skip(after) {
        if deeper(line) {
            end = at + 1;
        } else if !line.trim().is_empty() {
            break;
        }
    }
    Some(end)
}

/// A file's line endings: every line ending with CR LF (common on Windows), or anything else (taken as it is).
#[derive(Clone, Copy, PartialEq)]
enum Endings {
    Crlf,
    AsItIs,
}

impl Endings {
    fn of(content: &str) -> Endings {
        let lf = content.matches('\n').count();
        if lf > 0 && content.matches("\r\n").count() == lf { Endings::Crlf } else { Endings::AsItIs }
    }

    /// The model's text (its lines end with LF) with the file's endings.
    fn of_file(self, text: &str) -> String {
        match self {
            Endings::Crlf => text.replace("\r\n", "\n").replace('\n', "\r\n"),
            Endings::AsItIs => text.to_string(),
        }
    }
}

/// A file's text as the model reads it: CR LF shown as LF in a file of CR LF lines (the same lines, the same numbers).
fn as_lf(content: &str) -> std::borrow::Cow<'_, str> {
    match Endings::of(content) {
        Endings::Crlf => std::borrow::Cow::Owned(content.replace("\r\n", "\n")),
        Endings::AsItIs => std::borrow::Cow::Borrowed(content),
    }
}

/// The read view: each line after its number and a tab (`view_number` reads that shape back), then one line with the
/// file's end and its number of lines, so a model that counts sees the last number (`insert` without `after_line` adds
/// there).
pub(crate) fn numbered(content: &str) -> String {
    let mut view: String = content.split_inclusive('\n').enumerate().map(|(i, line)| format!("{}\t{line}", i + 1)).collect();
    if !view.is_empty() && !view.ends_with('\n') {
        view.push('\n');
    }
    let count = content.split_inclusive('\n').count();
    view + &format!("(end of file: {count} line{})", if count == 1 { "" } else { "s" })
}

/// The number the read view puts before a line, when the line starts with one (digits, then a tab).
fn view_number(line: &str) -> Option<usize> {
    let (number, _) = line.split_once('\t')?;
    if number.is_empty() || !number.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    number.parse().ok()
}

/// Whether two adjacent lines carry the read view's numbering (N, then N+1).
fn view_numbered(text: &str) -> bool {
    let numbers: Vec<Option<usize>> = text.lines().map(view_number).collect();
    numbers.windows(2).any(|pair| matches!(pair, [Some(a), Some(b)] if *b == a + 1))
}

/// A text argument of the editor for the file `content`, refused by name when it carries the read view's numbering
/// and the file's own lines do not: copied from the view, those numbers would be written into the file. A file
/// numbered so by its own data (a table with an id column; an `old` found in it as it is) takes them. Never stripped
/// behind the model's back.
fn given<'a>(arguments: &'a Value, key: &str, who: &str, content: &str) -> Result<&'a str, ToolResult> {
    let said = text(arguments, key, who)?;
    if view_numbered(said) && !view_numbered(&as_lf(content)) {
        return Err(ToolResult::error(format!(
            "{who}: `{key}` carries the numbers the read view adds before each line (a number and a tab): write the \
             lines without them; nothing changed")));
    }
    Ok(said)
}

/// The file's text, read by a confined `cat`: what the profile refuses to read, the editor does not read. A file
/// larger than what is kept of a command's output is refused by name: the editor writes back what it read, whole.
pub(crate) fn read(context: &Context, path: &str, who: &str) -> Result<String, ToolResult> {
    let outcome = sandboxed(context, crate::scripts::READ, path, &[])?;
    if outcome.exit != 0 || outcome.timed_out {
        return Err(failed(&outcome, path, who));
    }
    if outcome.cut > 0 {
        return Err(ToolResult::error(format!("{who}: {path} is larger than {} MiB, more than the editor reads; nothing \
                                              changed (the shell reads a part: sed -n, head, tail)", nibux_sandbox::MOST_KEPT >> 20)));
    }
    Ok(outcome.output)
}

use crate::scripts::EXISTS;

/// The file written by a confined writer fed on its standard input. `fresh`: never over an existing file (the test,
/// then noclobber against a file made between the two).
fn write(context: &Context, path: &str, content: &str, fresh: bool, who: &str) -> Result<(), ToolResult> {
    if content.is_empty() {
        return Err(ToolResult::error(format!("{who}: an empty file is not written by this tool: use the shell")));
    }
    let command = if fresh { crate::scripts::create() } else { crate::scripts::WRITE.to_string() };
    let outcome = sandboxed(context, &command, path, content.as_bytes())?;
    match outcome.exit {
        0 if !outcome.timed_out => Ok(()),
        EXISTS if fresh => Err(ToolResult::error(format!("{who}: {path} exists: `create` never writes over a file (use replace or insert)"))),
        _ if context.policy.level == Level::ReadOnly && sandbox_denied(&outcome.output) => {
            Err(ToolResult::error(refusal(who, &format!("{path}: {READ_ONLY}"))))
        }
        _ => Err(failed(&outcome, path, who)),
    }
}

fn sandboxed(context: &Context, command: &str, path: &str, input: &[u8]) -> Result<nibux_sandbox::Outcome, ToolResult> {
    let mut env = context.env.clone();
    env.push(("NIBUX_EDIT_FILE".to_string(), path.to_string()));
    nibux_sandbox::run_with_input(command, input, &context.policy, &env, context.limit).map_err(|refusal| ToolResult::error(refusal.to_string()))
}

fn failed(outcome: &nibux_sandbox::Outcome, path: &str, who: &str) -> ToolResult {
    ToolResult::error(format!("{who}: {path}: {}", outcome.output.trim()))
}
