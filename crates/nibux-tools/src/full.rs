//! The full set (design page §16): one tool per action, every argument a tool reads REQUIRED in its schema — so a
//! server that forces a call cannot let the model close the arguments early. Reads and writes go through the same
//! confined reader and writer as the minimal editor; listing and searching through a confined `find` and `grep`.
use crate::bound::bounded;
use crate::{edit, text, Context, Effect, SubjectKind, ToolResult, ToolSpec};
use nibux_permissions::glob;
use serde_json::{json, Value};

/// `optional`: the one kind of argument a forced call may leave out, because leaving it out has a meaning of its own
/// (`insert` without `after_line`: the end of the file); every other argument is required.
fn spec(name: &'static str, description: &'static str, properties: Value, optional: &[&str], effect: Effect, on_path: bool) -> ToolSpec {
    let required: Vec<&String> = properties.as_object().map(|p| p.keys().filter(|k| !optional.contains(&k.as_str())).collect()).unwrap_or_default();
    ToolSpec {
        name,
        description,
        parameters: json!({"type": "object", "required": required, "additionalProperties": false, "properties": properties}),
        effect,
        subject: on_path.then_some(("path", SubjectKind::Path)),
    }
}

pub(crate) fn specs() -> Vec<ToolSpec> {
    let s = json!({"type": "string"});
    vec![
        spec("read", "Read a text file of the project, its lines numbered (path relative to the project). The numbers \
                      and the tab after them are the view's, not the file's: never write them back.",
             json!({"path": s}), &[], Effect::ReadsOnly, true),
        spec("create", "Create a new text file of the project from `text`; never writes over an existing file.",
             json!({"path": s, "text": s}), &[], Effect::Writes, true),
        spec("replace", "Replace `old` by `new` in a file of the project; `old` must be at exactly one place.",
             json!({"path": s, "old": s, "new": s}), &[], Effect::Writes, true),
        spec("insert", "Insert `text` into a file of the project after line `after_line` as `read` numbers it (0 for the \
                        top); omit `after_line` to add at the end of the file.",
             json!({"path": s, "after_line": {"type": "integer"}, "text": s}), &["after_line"], Effect::Writes, true),
        spec("find", "List the project's files whose path matches `pattern` (`*` matches any characters, `/` \
                      included; paths relative to the project; .git and .nibux left out).",
             json!({"pattern": s}), &[], Effect::ReadsOnly, false),
        spec("search", "Find a fixed string (not a pattern) in every file of the project: path, line number, line \
                        (.git and .nibux left out).",
             json!({"text": s}), &[], Effect::ReadsOnly, false),
    ]
}

/// Run one of the full set's tools (`None` when the name is not one of them).
pub(crate) fn run(context: &Context, name: &str, arguments: &Value) -> Option<ToolResult> {
    let path = || text(arguments, "path", name);
    let done = match name {
        "read" => path().and_then(|p| edit::read(context, p, name)).map(|content| edit::numbered(&content)),
        "create" => path().and_then(|p| edit::create(context, p, arguments, name)),
        "replace" => path().and_then(|p| edit::replace(context, p, arguments, name)),
        "insert" => path().and_then(|p| edit::insert(context, p, arguments, name)),
        "find" => text(arguments, "pattern", name).and_then(|pattern| find(context, pattern)),
        "search" => text(arguments, "text", name).and_then(|wanted| search(context, wanted)),
        _ => return None,
    };
    Some(match done {
        Ok(output) => ToolResult { output: bounded(output), is_error: false, stripped: Vec::new() },
        Err(refusal) => refusal,
    })
}

use crate::scripts::{GREP, LIST};

fn find(context: &Context, pattern: &str) -> Result<String, ToolResult> {
    let (listed, _) = confined(context, LIST, "", "find")?;
    let (lines, unread) = split_notes(&listed, "find: ");
    let mut paths: Vec<&str> = lines.into_iter().filter(|p| glob(pattern, p)).collect();
    paths.sort_unstable();
    let shown = if paths.is_empty() { format!("no file of the project matches {pattern:?}") } else { paths.join("\n") };
    Ok(shown + &unread)
}

fn search(context: &Context, wanted: &str) -> Result<String, ToolResult> {
    if wanted.is_empty() {
        return Err(ToolResult::error("search: `text` is empty: give the string to find"));
    }
    let (found, _) = confined(context, GREP, wanted, "search")?;
    let (lines, unread) = split_notes(&found, "grep: ");
    let shown = if lines.is_empty() { format!("{wanted:?} is in no file of the project") } else { lines.join("\n") };
    Ok(shown + &unread)
}

/// The tool's lines (`./` taken off) and, apart, a count of what it could not read (the sandbox refuses some files:
/// secrets), said in one line — never silently dropped.
fn split_notes<'a>(output: &'a str, note: &str) -> (Vec<&'a str>, String) {
    let (notes, lines): (Vec<&str>, Vec<&str>) = output.lines().filter(|l| !l.is_empty()).partition(|l| l.starts_with(note));
    let lines = lines.into_iter().map(|l| l.strip_prefix("./").unwrap_or(l)).collect();
    let unread = if notes.is_empty() { String::new() } else { format!("\n[{} could not be read here]", notes.len()) };
    (lines, unread)
}

/// A confined listing or search from the project's root: (output, exit). A non-zero exit is not a failure by itself
/// (grep says 1 for "nothing found", 2 when a file was refused); the time limit is.
fn confined(context: &Context, command: &str, wanted: &str, who: &str) -> Result<(String, i32), ToolResult> {
    let mut env = context.env.clone();
    env.push(("NIBUX_ROOT".to_string(), nibux_sandbox::plain_path(&context.policy.project).display().to_string()));
    env.push(("NIBUX_TEXT".to_string(), wanted.to_string()));
    let outcome = nibux_sandbox::run(command, &context.policy, &env, context.limit)
        .map_err(|refusal| ToolResult::error(refusal.to_string()))?;
    if outcome.timed_out {
        return Err(ToolResult::error(format!("{who}: stopped at its {} s limit", context.limit.as_secs())));
    }
    Ok((outcome.output, outcome.exit))
}
