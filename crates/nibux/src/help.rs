//! The usage: whole on standard error under a command line that is refused; on standard output, exit 0, when it is
//! asked for (`nibux --help`, `-h`, `help`; `nibux <command> --help`, `-h`, `nibux help <command>`: that command's).
use crate::args::{self, Command};
use crate::settings;
use std::io::Write;

/// The options `exec` and `chat` share.
const OPTIONS: &str = "[--level read-only|project] \
[--approve all|default|edits|free] [--calls auto|required] [--plan on|off] [--tools minimal|full] [--output-format stream-json|json|text] [--theme dark|light] [--network none|proxy] [--read FOLDER]... [--max-tokens N] [--max-turns N] [--context-tokens N] [--compact-at P] [--api-key-file F] [--wait-first S] [--wait-between S] [--temperature T] [--top-p P] [--effort off|low|medium|high|server] [--effort-param reasoning_effort|chat_template_kwargs|none] [--tls-roots system|bundled] [--ca-file F]... [--trust-project] [--continue | --resume <journal>]";

const SETTINGS: &str = "every option but --trust-project, --continue and --resume may also be set in ~/.nibux/settings.json, \
<project>/.nibux/settings.json, <project>/.nibux/settings.local.json or NIBUX_<KEY>";

const TASK_AFTER: &str = "nibux exec [the options of exec] -- <task>     (every word after -- is the task, even one starting \
with -; --sandbox is another name of --level)";

const HUB: &str = "[--hub-url http(s)://host] [--tls-roots system|bundled] [--ca-file F]... [--proxy URL|none]";

const GET: &str = "nibux models get <org/name> [--download-folder FOLDER] [the options of models]     (fetches the model's \
file, then runs neurobrix import)";

fn exec() -> String {
    format!("nibux exec \"<task>\" --base-url http(s)://host:port/v1 --model <id> {OPTIONS}")
}

/// The usage of nibux, one line per command.
pub(crate) fn usage() -> String {
    lines(&[exec(), TASK_AFTER.into(), "nibux chat --base-url http(s)://host:port/v1 --model <id> [the options of exec]".into(),
            own(Command::Verify), format!("nibux login | logout | whoami | models {HUB}"), GET.into(), own(Command::Update),
            own(Command::Engine), "nibux --help | nibux <command> --help | nibux --version".into(), SETTINGS.into()])
}

/// The usage of one command, its options written out.
fn usage_of(command: Command) -> String {
    match command {
        Command::Exec => lines(&[exec(), TASK_AFTER.into(), SETTINGS.into()]),
        Command::Chat => lines(&[own(command), SETTINGS.into()]),
        Command::Models => lines(&[own(command), GET.into()]),
        _ => lines(&[own(command)]),
    }
}

fn own(command: Command) -> String {
    match command {
        Command::Exec => exec(),
        Command::Chat => format!("nibux chat --base-url http(s)://host:port/v1 --model <id> {OPTIONS}"),
        Command::Verify => "nibux verify <journal> [--approve all|default|edits|free] [--calls auto|required] [--plan on|off] \
                            [--model <id>] [--max-tokens N] [--max-turns N] [--context-tokens N]".into(),
        Command::Login | Command::Logout | Command::Whoami | Command::Models => format!("nibux {} {HUB}", command.name()),
        Command::Update => "nibux update [--update-index http(s)://host] [--tls-roots system|bundled] [--ca-file F]... [--proxy URL|none]".into(),
        Command::Engine => "nibux engine setup [-- ARG...]     (runs NeuroBrix's neurobrix setup ARG..., outside the sandbox)".into(),
    }
}

fn lines(lines: &[String]) -> String {
    format!("usage: {}", lines.join("\n       "))
}

/// The help this command line asks for, if it asks for some. An option's value and what follows `--` are never a call
/// for help; a command nibux does not have is left to its refusal.
pub(crate) fn asked(argv: &[String]) -> Result<Option<String>, String> {
    Ok(match argv {
        [word] if word == "help" || is_help(word) => Some(usage()),
        [word, command] if word == "help" => Some(usage_of(args::command_of(std::slice::from_ref(command))?)),
        [_, rest @ ..] => {
            let Ok(command) = args::command_of(argv) else { return Ok(None) };
            let mut words = rest.iter().take_while(|w| *w != "--");
            while let Some(word) = words.next() {
                if is_help(word) {
                    return Ok(Some(usage_of(command)));
                }
                if settings::takes_a_value(word) {
                    words.next();
                }
            }
            None
        }
        [] => None,
    })
}

fn is_help(word: &str) -> bool {
    word == "--help" || word == "-h"
}

/// Said on standard output; a reader that closed it early (`nibux --help | head -1`) is no failure.
pub(crate) fn print(help: &str) {
    let _ = writeln!(std::io::stdout(), "{help}");
}
