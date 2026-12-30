//! The shell tool: one command line in the project, confined; its working directory persists between calls.
use crate::bound::bounded;
use crate::{text, Context, Effect, ToolResult, ToolSpec};
use nibux_permissions::{sandbox_denied, READ_ONLY_NOTE};
use nibux_sandbox::Level;
use serde_json::{json, Value};
use std::path::PathBuf;

use crate::scripts::MARK;

/// What the shell tool says of itself: its language (Windows: PowerShell), then the rules the sandbox keeps.
macro_rules! rules {
    () => {
        " The working directory persists from one call to the next; exported variables do not. The command is \
         confined: it cannot write outside the project nor into .git, and has no network unless the session allows it."
    };
}
#[cfg(unix)]
const DESCRIPTION: &str = concat!("Run one shell command line in the project.", rules!());
#[cfg(windows)]
const DESCRIPTION: &str = concat!("Run one Windows PowerShell command line in the project.", rules!());

pub(crate) fn spec() -> ToolSpec {
    ToolSpec {
        name: "shell",
        description: DESCRIPTION,
        parameters: json!({"type": "object", "required": ["command"], "additionalProperties": false,
                           "properties": {"command": {"type": "string", "description": "the command line"}}}),
        effect: Effect::RunsProcess,
        subject: Some(("command", crate::SubjectKind::Command)),
    }
}

pub(crate) fn run(context: &mut Context, arguments: &Value) -> ToolResult {
    let command = match text(arguments, "command", "shell") {
        Ok(command) => command,
        Err(refusal) => return refusal,
    };
    let wrapped = crate::scripts::shell(command);
    let mut env = context.env.clone();
    env.push(("NIBUX_CWD".to_string(), nibux_sandbox::plain_path(&context.cwd).display().to_string()));
    let outcome = match nibux_sandbox::run(&wrapped, &context.policy, &env, context.limit) {
        Ok(outcome) => outcome,
        Err(refusal) => return ToolResult::error(refusal.to_string()),
    };
    let (shown, stood) = split_mark(&outcome.output);
    if let Some(dir) = stood {
        context.cwd = dir;
    }
    let refused = context.policy.level == Level::ReadOnly && outcome.exit != 0 && !outcome.timed_out && sandbox_denied(&shown);
    let mut output = bounded(shown);
    if outcome.timed_out {
        output.push_str(&format!("\n[stopped: the command ran past its {} s limit]", context.limit.as_secs()));
    } else if outcome.exit != 0 {
        output.push_str(&format!("\n[exit code {}]", outcome.exit));
    }
    if refused {
        output.push_str(READ_ONLY_NOTE);
    }
    ToolResult { output, is_error: outcome.exit != 0 || outcome.timed_out, stripped: outcome.stripped }
}

/// (the command's own output, the directory the wrapper reported) - the LAST mark is the wrapper's.
fn split_mark(output: &str) -> (String, Option<PathBuf>) {
    let Some(end) = output.rfind(MARK) else {
        return (output.to_string(), None);
    };
    let Some(start) = output[..end].rfind(MARK) else {
        return (output.to_string(), None);
    };
    let dir = &output[start + MARK.len_utf8()..end];
    let shown = output[..start].strip_suffix('\n').unwrap_or(&output[..start]);
    (shown.to_string(), (!dir.is_empty()).then(|| PathBuf::from(dir)))
}
