//! `nibux` — the command: arguments in, events out.
//!
//! CONTRACT (brick 8 of NBX Code; the front door: it assembles the bricks and decides nothing they decide).
//! - `nibux exec "<task>" --base-url <http://host:port/v1 or https://host/v1> --model <id>` runs one task headless in the current
//!   directory (the project): one JSON object per line on standard output, each carrying the sandbox level; the last
//!   line is the end, with the outcome and the session's journal. Options: `--level read-only|project` (default
//!   project), `--approve all|default|edits|free` (default default; edits: file writes allowed, commands asked),
//!   `--calls auto|required`, `--plan on|off` (default on), `--max-tokens`, `--max-turns`, `--context-tokens`,
//!   `--compact-at`, `--temperature`, `--top-p`, `--effort`, `--effort-param` (design page §36), `--api-key-file`,
//!   `--wait-first` and `--wait-between` (seconds the server may take before the first part of an answer, default 900, and between two
//!   parts, default 300), `--tls-roots system|bundled` (the anchors of an `https://` server: the system's store, the
//!   default, or the Mozilla set in the binary) and `--ca-file F` (repeatable: PEM certificates ADDED to them, with
//!   `SSL_CERT_FILE`; design page §34).
//! - `nibux chat` (same options) is one session a human watches and continues: each line typed is a task run on the
//!   same journal, shown as text (brick 9); a call that asks is asked on the terminal; a built-in command (`/help`,
//!   `/model`, `/effort`, `/clear`, `/compact`, `/config`, `/status`, `/init`, `/memory`, `/resume`, `/tokens`, `/quit`:
//!   `builtins.rs`) is answered by nibux, never by a project's command of its name; `/quit` ends. `exec
//!   --output-format text` shows one task the same way; `json`, one object at the end; `stream-json` (the default)
//!   the JSON lines; `--view text|json` is kept as an alias of text and stream-json.
//! - `--continue` (the project's most recent session) or `--resume <journal>`, for `exec` and `chat`: the session goes
//!   on on that journal with its header's settings (one given again as a flag is refused by name); a `--model` or
//!   `--effort` given then is a switch recorded per task (design page §14).
//! - `nibux verify <journal>` replays a recorded session under the same options and runs nothing; a subagent's
//!   journal replays alone, with the prompt and tools its header records (design page §30).
//! - Every option but `--trust-project` may come from the settings (design page §36): `~/.nibux/settings.json` <
//!   `<project>/.nibux/settings.json` < `<project>/.nibux/settings.local.json` < `NIBUX_<KEY>` < the command line;
//!   a file not of the shape is refused by name; the header records where each value came from.
//! - A session with subagents gives the model the `agent` tool (brick 12): each call a child run on its own journal.
//! - Without a human, a call that asks is answered no, and the model is told which option would allow it.
//! - The home is the one `$HOME` names (`USERPROFILE` on Windows), the user database's when it names none (`home`).
//! - `nibux login`, `nibux logout`, `nibux whoami`, `nibux models` (`hub/`): the person's login on the NeuroBrix hub
//!   (`--hub-url`, setting `hub_url`, the person's only; default `https://neurobrix.org`), kept in `~/.nibux/hub.json`;
//!   the models the hub lets the coding agent propose; `nibux models get <org/name>`: one model's file fetched (its
//!   licence accepted at the terminal first when the hub asks), verified, and handed to `neurobrix import`. Their exit
//!   codes are said in `hub/mod.rs`.
//! - `nibux engine setup [-- ARG...]` (`engine.rs`): NeuroBrix's own `neurobrix setup`, the one installed next to nibux
//!   first, run OUTSIDE the sandbox with what follows `--` passed as typed, the exact command said first; nibux exits
//!   with its code.
//! - The update check (`update.rs`): before a command, a newer `nbx-code` seen by an earlier check is said in one line
//!   on standard error (never under `exec`'s JSON outputs); once a day at most, a new check runs in the background and
//!   never holds the command up. `nibux update` asks now and says the pip line; nothing is ever installed. Settings
//!   `update_check` and `update_index`, the person's only.
//! - Exit codes: 0 done (or verified), 1 a session that does not verify, 2 cut by the token bound, 3 the turn limit,
//!   4 failed, 5 cancelled, 6 stuck (the same call, or the same cycle of 2 or 3 calls, with the same results three times in a row), 64 a refusal before anything started (usage, the level, the home).

mod args;
mod builtins;
mod calls;
mod chat;
mod command_line;
mod effort;
mod engine;
mod headless;
mod home;
mod hub;
mod in_clear;
mod interrupt;
mod listed;
mod paths;
mod proxied;
mod recorded;
mod resume;
mod session;
mod settings;
mod subagents;
mod tls;
mod update;
mod usage;

use std::process::ExitCode;

const USAGE: &str = "usage: nibux exec \"<task>\" --base-url http(s)://host:port/v1 --model <id> [--level read-only|project] \
[--approve all|default|edits|free] [--calls auto|required] [--plan on|off] [--tools minimal|full] [--output-format stream-json|json|text] [--theme dark|light] [--network none|proxy] [--read FOLDER]... [--max-tokens N] [--max-turns N] [--context-tokens N] [--compact-at P] [--api-key-file F] [--wait-first S] [--wait-between S] [--temperature T] [--top-p P] [--effort off|low|medium|high|server] [--effort-param reasoning_effort|chat_template_kwargs|none] [--tls-roots system|bundled] [--ca-file F]... [--trust-project] [--continue | --resume <journal>]\n       \
nibux exec [the options of exec] -- <task>     (every word after -- is the task, even one starting with -; --sandbox is another name of --level)\n       \
nibux chat --base-url http(s)://host:port/v1 --model <id> [the options of exec]\n       nibux verify <journal> [--approve all|default|edits|free] [--calls auto|required] [--plan on|off] [--model <id>] [--max-tokens N] [--max-turns N] [--context-tokens N]\n       \
nibux login | logout | whoami | models [--hub-url http(s)://host] [--tls-roots system|bundled] [--ca-file F]... [--proxy URL|none]\n       \
nibux models get <org/name> [--download-folder FOLDER] [the options of models]     (fetches the model's file, then runs neurobrix import)\n       \
nibux update [--update-index http(s)://host] [--tls-roots system|bundled] [--ca-file F]... [--proxy URL|none]\n       \
nibux engine setup [-- ARG...]     (runs NeuroBrix's neurobrix setup ARG..., outside the sandbox)\n       \
every option but --trust-project, --continue and --resume may also be set in ~/.nibux/settings.json, <project>/.nibux/settings.json, <project>/.nibux/settings.local.json or NIBUX_<KEY>";

fn main() -> ExitCode {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    #[cfg(unix)]
    if let [cmd, socket, port, dash, command @ ..] = argv.as_slice() {
        if cmd == "__bridge" && dash == "--" {
            // inside a Linux sandbox's own network: the proxy's bridge (design page §22), never typed by a person
            let port = port.parse().unwrap_or(0);
            return ExitCode::from(nibux_proxy::bridge(std::path::Path::new(socket), port, command) as u8);
        }
    }
    if matches!(argv.as_slice(), [flag] if flag == "--version" || flag == "-V") {
        println!("nibux {}", nibux_hub::index::version());          // as the wheel spells it (PEP 440)
        return ExitCode::SUCCESS;
    }
    if let [cmd, flags @ ..] = argv.as_slice() {
        if cmd == update::CHILD {
            return ExitCode::from(update::in_background(flags));
        }
    }
    let (home, below) = match layers(&argv) {
        Ok(layers) => layers,
        Err(refusal) => return not_started(&refusal),
    };
    let options = match args::parse_over(&argv, below) {
        Ok(options) => options,
        Err(refusal) => return refused(&refusal),
    };
    if !matches!(options.command, args::Command::Update | args::Command::Engine) {
        update::before(&options, &home, &argv);
    }
    let done = match options.command {
        args::Command::Exec => resume::resumed(&options).and_then(|options| headless::exec(&options)),
        args::Command::Chat => resume::resumed(&options).and_then(|options| chat::chat(&options)),
        args::Command::Verify => session::verify(&options),
        args::Command::Update => update::run(&options),
        args::Command::Engine => engine::setup(&options.passed),
        _ => hub::run(&options),
    };
    match done {
        Ok(code) => ExitCode::from(code),
        Err(refusal) => not_started(&refusal),
    }
}

/// The home, and the settings under the command line (design page §36): the person's file, the project's two, the
/// variables; for a command that runs no session (the hub's, `update`, `engine`), the person's file and the variables
/// only (each key they take is the person's alone).
fn layers(argv: &[String]) -> Result<(std::path::PathBuf, Vec<settings::Given>), String> {
    let home = home::person()?;
    let env: Vec<(String, String)> = std::env::vars().collect();
    if args::command_of(argv).is_ok_and(args::Command::is_persons) {
        let below = settings::persons_layers(&home, &env)?;
        return Ok((home, below));
    }
    let project = crate::paths::project()?;
    let below = settings::below_flags(&home, &project, &env)?;
    Ok((home, below))
}

/// The session refused to start (the home, a settings file, trust, sandbox): said by name, not a usage error.
fn not_started(why: &str) -> ExitCode {
    eprintln!("nibux: {why}");
    ExitCode::from(64)
}

/// A command line that is not one: said on standard error, with the usage.
fn refused(why: &str) -> ExitCode {
    eprintln!("nibux: {why}\n{USAGE}");
    ExitCode::from(64)
}
