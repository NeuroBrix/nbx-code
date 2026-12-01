//! `nibux` — the command: arguments in, events out.
//!
//! CONTRACT (brick 8 of NBX Code; the front door: it assembles the bricks and decides nothing they decide).
//! - `nibux exec "<task>" --base-url <http://host:port/v1 or https://host/v1> --model <id>` runs one task headless in the current
//!   directory (the project): one JSON object per line on standard output, each carrying the sandbox level; the last
//!   line is the end, with the outcome and the session's journal. Options: `--level read-only|project` (default
//!   project), `--approve all|default|free` (default default), `--calls auto|required`, `--plan on|off` (default
//!   on), `--max-tokens`, `--max-turns`, `--context-tokens`, `--api-key-file`, `--wait-first` and
//!   `--wait-between` (seconds the server may take before the first part of an answer, default 900, and between two
//!   parts, default 300), `--tls-roots system|bundled` (the anchors of an `https://` server: the system's store, the
//!   default, or the Mozilla set in the binary) and `--ca-file F` (repeatable: PEM certificates ADDED to them, with
//!   `SSL_CERT_FILE`; design page §34).
//! - `nibux chat` (same options) is one session a human watches and continues: each line typed is a task run on the
//!   same journal, shown as text (brick 9); a call that asks is asked on the terminal; `/quit` ends. `exec --view
//!   text` shows one task the same way.
//! - `nibux verify <journal>` replays a recorded session under the same options and runs nothing; a subagent's
//!   journal replays alone, with the prompt and tools its header records (design page §30).
//! - A session with subagents gives the model the `agent` tool (brick 12): each call a child run on its own journal.
//! - Without a human, a call that asks is answered no, and the model is told which option would allow it.
//! - The home is read from the user database, never from `$HOME`; a `$HOME` that disagrees is refused by name.
//! - Exit codes: 0 done (or verified), 1 a session that does not verify, 2 cut by the token bound, 3 the turn limit,
//!   4 failed, 5 cancelled, 6 stuck (the same call, or the same cycle of 2 or 3 calls, with the same results three times in a row), 64 a refusal before anything started (usage, the level, the home).

mod args;
mod chat;
mod home;
mod interrupt;
mod session;
mod subagents;
mod tls;

use std::process::ExitCode;

const USAGE: &str = "usage: nibux exec \"<task>\" --base-url http(s)://host:port/v1 --model <id> [--level read-only|project] \
[--approve all|default|free] [--calls auto|required] [--plan on|off] [--tools minimal|full] [--view json|text] [--theme dark|light] [--network none|proxy] [--read FOLDER]... [--max-tokens N] [--max-turns N] [--context-tokens N] [--api-key-file F] [--wait-first S] [--wait-between S] [--tls-roots system|bundled] [--ca-file F]... [--trust-project]\n       \
nibux chat --base-url http(s)://host:port/v1 --model <id> [the options of exec]\n       nibux verify <journal> [--approve all|default|free] [--calls auto|required] [--plan on|off] [--model <id>] [--max-tokens N] [--max-turns N] [--context-tokens N]";

fn main() -> ExitCode {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    if let [cmd, socket, port, dash, command @ ..] = argv.as_slice() {
        if cmd == "__bridge" && dash == "--" {
            // inside a Linux sandbox's own network: the proxy's bridge (design page §22), never typed by a person
            let port = port.parse().unwrap_or(0);
            return ExitCode::from(nibux_proxy::bridge(std::path::Path::new(socket), port, command) as u8);
        }
    }
    if matches!(argv.as_slice(), [flag] if flag == "--version" || flag == "-V") {
        println!("nibux {}", env!("CARGO_PKG_VERSION"));
        return ExitCode::SUCCESS;
    }
    let options = match args::parse(&argv) {
        Ok(options) => options,
        Err(refusal) => return refused(&refusal),
    };
    let done = match options.command {
        args::Command::Exec => session::exec(&options),
        args::Command::Chat => chat::chat(&options),
        args::Command::Verify => session::verify(&options),
    };
    match done {
        Ok(code) => ExitCode::from(code),
        Err(refusal) => {                   // the session refused to start (trust, sandbox, a file): not a usage error
            eprintln!("nibux: {refusal}");
            ExitCode::from(64)
        }
    }
}

/// A command line that is not one: said on standard error, with the usage.
fn refused(why: &str) -> ExitCode {
    eprintln!("nibux: {why}\n{USAGE}");
    ExitCode::from(64)
}
