//! Permissions: DECIDES whether a tool call may run, and which sandbox level a session may ask for.
//!
//! CONTRACT (brick 4 of NBX Code; it decides, it executes nothing and asks nobody).
//! - `decide(effect, mode)` -> `Decision`: allow / ask / deny, with the rule that said so in words. The asking itself
//!   - and what a session without a human does with "ask" - is the front door's (brick 8).
//! - Modes: validate all (every call asks), default (a call that only reads is allowed; one that writes or runs a
//!   process asks), edits (reading and the file tools' writes are allowed; a call that runs a process asks -
//!   acceptEdits / auto_edit elsewhere), free (every call is allowed - within the sandbox level, which no mode widens).
//! - `level_for(name)` -> the sandbox level a session may run at, or the refusal by name. This build grants the two
//!   confined levels. The design's third level (allowed to act on the machine, design page sections 9 and 10) is
//!   refused by name: the code that would grant it is not in this build.
//! - `Effect` - what a call does to the world - is defined here because it is what a decision is made ON; the tools
//!   (brick 5) state it for each tool.
//!
//! - `decide_call(call, rules, mode)` -> `Decision`: the fine rules (design page §15) first - the MOST restrictive
//!   matching rule wins, whichever file it came from - then the mode when none matches. In mode `all` an allow rule
//!   does not apply (deny does); an allow rule never matches a chained shell command; no rule widens the level.
//!   A subject is a command line, a path, or a name (a subagent's, §30: matched whole, no chain rule).
//! - `Rules::parse(text, source)`: a file not of the rules' shape is refused by name (source, index, what is wrong).

mod refusal;
mod rules;

pub use refusal::{is_refusal, refusal, sandbox_denied, READ_ONLY, READ_ONLY_NOTE};
pub use rules::{glob, Rule, Rules, Subject, SubjectKind};

use nibux_sandbox::Level;

/// What running a tool call does to the world.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Effect {
    ReadsOnly,
    Writes,
    RunsProcess,
}

/// The approval mode of a session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    ValidateAll,
    Default,
    /// A file write is allowed; whatever runs a process asks.
    Edits,
    Free,
}

const MODE_NAMES: &str = "all, default, edits, free";

impl Mode {
    pub fn name(self) -> &'static str {
        match self {
            Mode::ValidateAll => "all",
            Mode::Default => "default",
            Mode::Edits => "edits",
            Mode::Free => "free",
        }
    }

    pub fn from_name(name: &str) -> Result<Mode, String> {
        match name {
            "all" => Ok(Mode::ValidateAll),
            "default" => Ok(Mode::Default),
            "edits" => Ok(Mode::Edits),
            "free" => Ok(Mode::Free),
            other => Err(format!("no approval mode {other:?}; the modes are: {MODE_NAMES}")),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    Allow,
    Ask,
    Deny,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Decision {
    pub verdict: Verdict,
    /// The rule that decided, in words: it is written to the journal with the call.
    pub rule: String,
}

/// Why the default mode asks for a call that writes: the one reason `Mode::Edits` lifts.
pub const WRITE_ASKS: &str = "a call that writes asks";

/// Decide a call from what it does and the session's mode.
pub fn decide(effect: Effect, mode: Mode) -> Decision {
    let (verdict, why) = match (mode, effect) {
        (Mode::ValidateAll, _) => (Verdict::Ask, "every call asks"),
        (Mode::Default, Effect::ReadsOnly) => (Verdict::Allow, "a call that only reads is allowed"),
        (Mode::Default, Effect::Writes) => (Verdict::Ask, WRITE_ASKS),
        (Mode::Default, Effect::RunsProcess) => (Verdict::Ask, "a call that runs a process asks"),
        (Mode::Edits, Effect::ReadsOnly) => (Verdict::Allow, "a call that only reads is allowed"),
        (Mode::Edits, Effect::Writes) => (Verdict::Allow, "a call that writes a file is allowed"),
        (Mode::Edits, Effect::RunsProcess) => (Verdict::Ask, "a call that runs a process asks"),
        (Mode::Free, _) => (Verdict::Allow, "every call is allowed, within the sandbox level"),
    };
    Decision { verdict, rule: format!("mode {}: {why}", mode.name()) }
}

/// One call as a decision sees it: the tool's name, the subject its rules are matched on, what it does.
#[derive(Debug, Clone, Copy)]
pub struct Call<'a> {
    pub tool: &'a str,
    pub subject: Subject<'a>,
    pub effect: Effect,
}

/// Decide a call from the fine rules, then from the mode when no rule speaks for it.
pub fn decide_call(call: Call, rules: &Rules, mode: Mode) -> Decision {
    let applies = |rule: &&Rule| !(mode == Mode::ValidateAll && rule.verdict == Verdict::Allow);
    let strongest = rules.0.iter().filter(applies).filter(|rule| rule.matches(call.tool, call.subject))
        .fold(None::<&Rule>, |best, rule| match best {
            Some(b) if rules::weight(b.verdict) >= rules::weight(rule.verdict) => Some(b),
            _ => Some(rule),
        });
    match strongest {
        Some(rule) => Decision { verdict: rule.verdict, rule: rule.words() },
        None => decide(call.effect, mode),
    }
}

/// The sandbox level a session may run at, by its name; a refusal by name otherwise.
pub fn level_for(asked: &str) -> Result<Level, String> {
    match asked {
        "read-only" => Ok(Level::ReadOnly),
        "project" => Ok(Level::Project),
        "host" | "full" => Err(format!(
            "the host mode is not available in this build: a session runs at one of read-only, project (asked: {asked})")),
        other => Err(format!("no sandbox level {other:?}; the levels are: read-only, project")),
    }
}
