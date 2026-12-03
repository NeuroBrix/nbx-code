//! The editor tool: view, create, replace, insert — every read and write done by a confined command.
use crate::bound::bounded;
use crate::{text, Context, Effect, ToolResult, ToolSpec};
use serde_json::{json, Value};

const ACTIONS: &str = "view, create, replace, insert";

pub(crate) fn spec() -> ToolSpec {
    ToolSpec {
        name: "edit",
        description: "View or change a text file of the project (paths relative to the project). Actions: view \
                      (numbered lines: the numbers and the tab after them are the view's, never written back); create (a new file from `text`; never over an existing one); replace (`old` \
                      by `new`: `old` must be exactly one place in the file); insert (`text` after line \
                      `after_line`, 0 for the top).",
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
    let after = arguments.get("after_line").and_then(Value::as_u64)
        .ok_or_else(|| ToolResult::error(format!("{who}: the argument `after_line` (an integer, 0 for the top) is required")))? as usize;
    let content = read(context, path, who)?;
    let text = given(arguments, "text", who, &content)?;
    let new = Endings::of(&content).of_file(text);
    let new = new.as_str();
    let mut lines: Vec<&str> = content.split_inclusive('\n').collect();
    if after > lines.len() {
        return Err(ToolResult::error(format!("{who}: {path} has {} lines; `after_line` {after} is past its end; nothing changed", lines.len())));
    }
    lines.insert(after, new);
    let changed = lines.concat();
    let said = format!("inserted after line {after} of {path}:");
    write(context, path, &changed, false, who)
        .map(|()| crate::hunk::hunk(&said, &as_lf(&content), &as_lf(&changed), after, 0, new.lines().count().max(1)))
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

/// The read view: each line after its number and a tab (`view_number` reads that shape back).
pub(crate) fn numbered(content: &str) -> String {
    content.split_inclusive('\n').enumerate().map(|(i, line)| format!("{}\t{line}", i + 1)).collect()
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
