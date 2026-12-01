//! The commands built into nibux (lot L14, design page §14): `/help`, `/model`, `/effort`, `/clear`, `/compact`,
//! `/config`, `/status`, `/init`, `/memory`, `/resume`, `/tokens`, `/quit`. One table, one function per command; the
//! front door (`chat`, `headless`) dispatches a typed line through it before the project's commands and skills, whose
//! names may not take a built-in's (`Catalogue::reserve`: refused by name in the header).
//!
//! A built-in either answers at once (`Act::Say`), or asks the front door to do what needs its screen and its
//! Ctrl-C: run a compaction or `/init`'s task, continue another session, quit. In `exec` the informative built-ins
//! answer as the task's answer; those that change what later tasks do, or the session itself, are `chat`'s only and
//! refused by name before anything starts.
mod change;
pub(crate) mod init;
mod show;

use crate::args::Options;
use crate::session::Session;
use std::path::PathBuf;

/// What the front door does after a built-in.
#[derive(Debug, PartialEq)]
pub(crate) enum Act {
    /// Show this text; nothing else.
    Say(String),
    /// Compact the conversation now (`Session::compact`).
    Compact,
    /// Run `/init`'s task (`init::run`).
    Init,
    /// Continue the session of this journal in its place (`/resume <n|path>`).
    Resume(PathBuf),
    Quit,
}

/// What a built-in reads and changes: the session, and the options it runs with.
pub(crate) struct Here<'a> {
    pub(crate) session: &'a mut Session,
    pub(crate) options: &'a Options,
}

type Run = fn(&mut Here, &str) -> Result<Act, String>;

/// One built-in: its name, how it is typed, what it does, whether `exec` takes it (else the hint its refusal gives).
pub(crate) struct Builtin {
    pub(crate) name: &'static str,
    pub(crate) usage: &'static str,
    pub(crate) about: &'static str,
    exec: Result<(), &'static str>,
    run: Run,
}

const CHAT_ONLY: Result<(), &str> = Err("");

pub(crate) const BUILTINS: &[Builtin] = &[
    Builtin { name: "help", usage: "/help", about: "these commands, then the project's commands and skills", exec: Ok(()), run: show::help },
    Builtin { name: "model", usage: "/model [id]", about: "the model, or switch it for the next tasks", exec: Err("; exec takes --model"), run: change::model },
    Builtin { name: "effort", usage: "/effort [level]", about: "the effort (off, low, medium, high, server), or switch it", exec: Err("; exec takes --effort"),
              run: change::effort },
    Builtin { name: "clear", usage: "/clear", about: "start a new session (a new journal; the old one is named)", exec: CHAT_ONLY, run: change::clear },
    Builtin { name: "compact", usage: "/compact", about: "summarise the conversation now", exec: Ok(()), run: change::compact },
    Builtin { name: "config", usage: "/config", about: "every setting in force and where it came from", exec: Ok(()), run: show::config },
    Builtin { name: "status", usage: "/status", about: "the model, server, level, mode, effort, tokens used and context left", exec: Ok(()),
              run: show::status },
    Builtin { name: "init", usage: "/init", about: "draft nibux.md from what the model reads of the project", exec: Ok(()), run: change::init },
    Builtin { name: "memory", usage: "/memory", about: "the instruction files read at the start", exec: Ok(()), run: show::memory },
    Builtin { name: "resume", usage: "/resume [n|journal]", about: "the project's recent sessions, or continue one", exec: CHAT_ONLY,
              run: change::resume },
    Builtin { name: "tokens", usage: "/tokens", about: "the prompt and completion tokens of this session", exec: Ok(()), run: show::tokens },
    Builtin { name: "quit", usage: "/quit", about: "end the chat", exec: CHAT_ONLY, run: change::quit },
];

/// Every built-in's name: what no command or skill may be named.
pub(crate) fn names() -> Vec<&'static str> {
    BUILTINS.iter().map(|b| b.name).collect()
}

/// The built-in a typed line names, and its argument (trimmed); `None` when the line is not one (a task, a project's
/// `/command`, a path such as `/usr/bin/cc`).
pub(crate) fn find(line: &str) -> Option<(&'static Builtin, &str)> {
    let rest = line.trim().strip_prefix('/')?;
    let (name, argument) = rest.split_once(char::is_whitespace).unwrap_or((rest, ""));
    BUILTINS.iter().find(|b| b.name == name).map(|b| (b, argument.trim()))
}

impl Builtin {
    pub(crate) fn run(&self, here: &mut Here, argument: &str) -> Result<Act, String> {
        (self.run)(here, argument)
    }

    /// `Ok` when `exec` takes it; else its refusal, by name.
    pub(crate) fn in_exec(&self) -> Result<(), String> {
        self.exec.map_err(|hint| format!("/{} is a command of `nibux chat`: an exec runs one task and has no next one to change{hint}",
                                         self.name))
    }
}

/// The refusal of an argument given to a built-in that takes none.
fn no_argument(name: &str, argument: &str) -> Result<(), String> {
    if argument.is_empty() { Ok(()) } else { Err(format!("/{name} takes no argument (given: {argument:?})")) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_names_a_built_in_by_its_first_word_only() {
        assert_eq!(find("/model  bigger ").map(|(b, a)| (b.name, a)), Some(("model", "bigger")));
        assert_eq!(find("/help").map(|(b, a)| (b.name, a)), Some(("help", "")));
        for not in ["/models", "/usr/bin/cc", "model", "/review the diff", ""] {
            assert!(find(not).is_none(), "{not}");
        }
        assert!(find("/clear").unwrap().0.in_exec().unwrap_err().starts_with("/clear is a command of `nibux chat`"));
        assert!(find("/model x").unwrap().0.in_exec().unwrap_err().ends_with("exec takes --model"));
        assert!(find("/tokens").unwrap().0.in_exec().is_ok());
        assert_eq!(names().len(), BUILTINS.len());
        assert_eq!(no_argument("clear", "x").unwrap_err(), "/clear takes no argument (given: \"x\")");
    }
}
