//! The local sandbox: runs ONE command under a policy the operating system enforces.
//!
//! CONTRACT (brick 3 of NBX Code; it EXECUTES a policy, it decides none).
//! - Takes: a shell command, a `Policy` (data: level, network, the project, the home, the secret patterns, what is
//!   never read), the parent's environment as pairs, a time limit.
//! - Gives: `Outcome` — the exit code, the combined output, whether the time limit stopped it, and the variables
//!   stripped from the child's environment (name and value: the journal keeps those values out of its lines).
//! - The child runs in the project directory with a private temporary directory, removed afterwards.
//! - Levels: `ReadOnly` (writes only in the private temporary directory) and `Project` (writes in the project too,
//!   never in `.git` nor `.nibux`). Every level is a profile: no command is ever started without one. The design's
//!   third level (`Host`, design page §9) is not in this build.
//! - Read and network are tied: network isolated -> reads everywhere less the deny data; network opened -> the home
//!   is not readable, the project is. The project's secret files are never readable.
//! - Drivers: Seatbelt on macOS, bubblewrap on Linux (design page §20).
//! - `start(argv, policy, env)`: the same, for a LONG-LIVED program (an MCP server): started under the same driver
//!   and the same environment stripping, its stdin, stdout and stderr piped to the caller; gives `Running`, whose
//!   drop stops the program and everything it started; `Running::stopper` gives a `Stopper` that does the same stop
//!   from another thread (a second Ctrl-C exits without drops: review finding M9-4). Never started unconfined either. Its mounts
//!   are made once: under bubblewrap at the project level, a read-only directory missing at its start is made empty
//!   to be laid read-only, and removed when it stops if still empty (`placeholder`, review finding B9-1).
//! - Refuses by name: an operating system with no driver for the level asked, a driver not installed — never a
//!   silent unconfined run.

#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub(crate) mod bwrap;
mod environment;
#[cfg(target_os = "linux")]
mod landlock;
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub(crate) mod plan;
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub(crate) mod seccomp;
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
mod placeholder;
mod policy;
mod process;
mod running;
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
mod seatbelt;

pub use policy::{is_secret_path, Level, Network, Policy, ProxyPlace};
pub use running::{Running, Stopper};

use std::fmt;
use std::time::Duration;

/// The most bytes kept of the start of a command's output (its last few are kept too, the middle counted in `cut`).
pub const MOST_KEPT: usize = process::HEAD;

/// The language of a command line given to `run`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shell {
    /// A `/bin/sh` line.
    Posix,
    /// A Windows PowerShell 5.1 script.
    PowerShell,
}

/// The language `run` takes on this system: a caller writes its command in it.
#[cfg(windows)]
pub const SHELL: Shell = Shell::PowerShell;
#[cfg(not(windows))]
pub const SHELL: Shell = Shell::Posix;

/// Windows: remove from `project` the access the sandbox was given there. Nothing yet: the Windows driver is not
/// built, and the sandbox refuses every level there by name (its tests are written first, and are red).
pub fn release(project: &std::path::Path) {
    let _ = project;
}

/// Windows: how many entries of the access list of `path` name the sandbox. None yet (see `release`).
#[cfg(windows)]
pub fn access_entries(path: &std::path::Path) -> std::io::Result<usize> {
    let _ = path;
    Ok(0)
}

/// What a command did.
#[derive(Debug)]
pub struct Outcome {
    pub exit: i32,
    /// Standard output and standard error, in the order they were written.
    pub output: String,
    pub timed_out: bool,
    /// The bytes of the output not kept (its middle, past `HEAD`): the output then says so where it was cut.
    pub cut: u64,
    /// The variables removed from the child's environment: (name, value).
    pub stripped: Vec<(String, String)>,
}

#[derive(Debug)]
pub enum SandboxError {
    /// No driver confines this level on this operating system.
    NoDriver { os: &'static str, level: Level },
    /// The driver of this operating system is not installed.
    NotInstalled { driver: &'static str, path: &'static str },
    /// Linux without bubblewrap: the project level cannot keep `.git` read-only (Landlock alone).
    NeedsBubblewrap,
    /// At the project level, `.git` or `.nibux` is a link whose target does not exist (review finding B9-1, open point 1):
    /// a program could create the target, which nothing lays read-only, and plant a git hook there.
    DanglingReadOnly(std::path::PathBuf),
    /// The command could not be started.
    Spawn(String),
}

impl fmt::Display for SandboxError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SandboxError::NoDriver { os, level } => write!(
                f, "no sandbox driver confines the level {level:?} on {os}: the command is not run{}",
                if *os == "windows" { "; on Windows, install WSL2 and run nibux inside it (the Linux sandbox confines it there)" } else { "" }),
            SandboxError::NotInstalled { driver, path } => write!(
                f, "{driver} is available here (looked for {path}): nibux runs no command unconfined"),
            SandboxError::NeedsBubblewrap => write!(
                f, "the project level and the proxied network need bubblewrap on Linux (/usr/bin/bwrap): without it the \
                    sandbox cannot keep .git and .nibux read-only inside the project, nor bridge the proxy; install \
                    bubblewrap, or run with --level read-only and --network none"),
            SandboxError::DanglingReadOnly(path) => write!(
                f, "{} is a link to nothing: at the project level nibux keeps it read-only, and a command could create \
                    what it points to and plant a git hook there; remove the link or make its target, or run with \
                    --level read-only. The command is not run", path.display()),
            SandboxError::Spawn(why) => write!(f, "the command could not be started: {why}"),
        }
    }
}

impl std::error::Error for SandboxError {}

/// Run `command` (a shell line) under `policy`. `env` is the parent's environment.
pub fn run(command: &str, policy: &Policy, env: &[(String, String)], limit: Duration) -> Result<Outcome, SandboxError> {
    run_with_input(command, &[], policy, env, limit)
}

/// The same, the command reading `input` on its standard input (how a file's new content reaches a confined
/// writer: the write itself is then judged by the profile, like any other).
pub fn run_with_input(command: &str, input: &[u8], policy: &Policy, env: &[(String, String)], limit: Duration)
                      -> Result<Outcome, SandboxError> {
    refuse_dangling_read_only(policy)?;
    let scratch = process::Scratch::new().map_err(|e| SandboxError::Spawn(e.to_string()))?;
    let (child_env, stripped) = environment::for_child(env, policy, scratch.path());
    let (argv, hook) = confined(command, policy, scratch.path())?;
    let (exit, kept, timed_out) = process::run(&argv, input, &policy.project, &child_env, limit, hook).map_err(SandboxError::Spawn)?;
    Ok(Outcome { exit, output: kept.text, timed_out, cut: kept.cut, stripped })
}

/// Start `argv` (a program and its arguments) under `policy`, its pipes handed back. `env` is the parent's
/// environment. The program runs under the SAME driver path as `run`: there is no way to start one unconfined.
pub fn start(argv: &[String], policy: &Policy, env: &[(String, String)]) -> Result<Running, SandboxError> {
    if argv.is_empty() {
        return Err(SandboxError::Spawn("no program to start".to_string()));
    }
    refuse_dangling_read_only(policy)?;
    let scratch = process::Scratch::new().map_err(|e| SandboxError::Spawn(e.to_string()))?;
    let held = held_read_only(policy).map_err(|e| SandboxError::Spawn(format!("a read-only directory could not be made: {e}")))?;
    let (child_env, stripped) = environment::for_child(env, policy, scratch.path());
    let line = format!("exec {}", argv.iter().map(|a| quoted(a)).collect::<Vec<_>>().join(" "));
    let (argv, hook) = confined(&line, policy, scratch.path())?;
    let child = process::start(&argv, &policy.project, &child_env, hook).map_err(SandboxError::Spawn)?;
    Ok(Running::new(child, scratch, held, stripped))
}

/// At the project level, a read-only directory (`.git`, `.nibux`) that is a link to nothing is refused by name: every
/// driver lays read-only only what exists (bubblewrap mounts what it finds; Seatbelt judges the path a write resolves
/// to), so the link's target, once a command made it, would be writable. Every OS, a one-shot command or a long-lived
/// program alike. At the read-only level nothing in the project is writable: nothing to refuse.
fn refuse_dangling_read_only(policy: &Policy) -> Result<(), SandboxError> {
    if policy.level != Level::Project {
        return Ok(());
    }
    let dangling = |path: &std::path::PathBuf| std::fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_symlink())
        && std::fs::metadata(path).is_err();
    match policy.project_read_only.iter().map(|name| policy.project.join(name)).find(dangling) {
        Some(path) => Err(SandboxError::DanglingReadOnly(path)),
        None => Ok(()),
    }
}

/// Linux, under bubblewrap, at the project level: the read-only directories (`.git`, `.nibux`) missing at a
/// long-lived start, made empty so that its once-made mounts lay them read-only (`placeholder`). A one-shot command
/// needs none: its mounts are gathered again at each run. Landlock is refused at the project level (`confined`).
#[cfg(target_os = "linux")]
fn held_read_only(policy: &Policy) -> std::io::Result<placeholder::Held> {
    if policy.level != Level::Project || !std::path::Path::new(bwrap::BWRAP).exists() {
        return Ok(placeholder::Held::default());
    }
    placeholder::Held::make(policy.project_read_only.iter().map(|name| policy.project.join(name)))
}

/// Seatbelt (macOS) denies a write by path, whether the path exists or not: nothing to hold.
#[cfg(not(target_os = "linux"))]
fn held_read_only(_policy: &Policy) -> std::io::Result<placeholder::Held> {
    Ok(placeholder::Held::default())
}

/// One word for `/bin/sh`, whatever it holds: single-quoted, a single quote written as `'\''`.
fn quoted(word: &str) -> String {
    format!("'{}'", word.replace('\'', "'\\''"))
}

/// The command line that runs `command` under the driver of this operating system. The ONLY way a command is
/// started: there is no path without a profile (design page §9.3 (d)).
#[cfg(target_os = "macos")]
fn confined(command: &str, policy: &Policy, scratch: &std::path::Path) -> Result<(Vec<String>, Option<process::Hook>), SandboxError> {
    Ok((seatbelt::argv(command, policy, scratch), None))
}

/// Linux (design page §20, as measured): bubblewrap first — it alone keeps `.git` and `.nibux` read-only inside a
/// writable project; Landlock + seccomp where bubblewrap is missing, at the read-only level only (Landlock grants a
/// right to a whole tree and cannot carve `.git` out of it); otherwise a refusal by name.
#[cfg(target_os = "linux")]
fn confined(command: &str, policy: &Policy, scratch: &std::path::Path) -> Result<(Vec<String>, Option<process::Hook>), SandboxError> {
    if std::path::Path::new(bwrap::BWRAP).exists() {
        return Ok((bwrap::argv(command, policy, scratch, &bwrap::gather(policy)), None));
    }
    let abi = landlock::abi();
    match (abi, policy.level) {
        (0, _) => Err(SandboxError::NotInstalled { driver: "neither bubblewrap nor Landlock (Linux 5.13 or later)", path: bwrap::BWRAP }),
        (_, Level::Project) => Err(SandboxError::NeedsBubblewrap),
        (_, _) if policy.network == Network::Proxy => Err(SandboxError::NeedsBubblewrap),
        (_, Level::ReadOnly) => {
            let (argv, hook) = landlock::confine(command, policy, scratch, abi)
                .map_err(|e| SandboxError::Spawn(format!("the Landlock ruleset could not be built: {e}")))?;
            Ok((argv, Some(hook)))
        }
    }
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
fn confined(_command: &str, policy: &Policy, _scratch: &std::path::Path) -> Result<(Vec<String>, Option<process::Hook>), SandboxError> {
    Err(SandboxError::NoDriver { os: std::env::consts::OS, level: policy.level })
}

#[cfg(test)]
mod refusal_words {
    use super::*;

    #[test]
    fn a_word_is_quoted_whole_for_the_shell() {
        assert_eq!(quoted("plain"), "'plain'");
        assert_eq!(quoted("it's $HOME; rm -rf /"), "'it'\\''s $HOME; rm -rf /'");
    }

    #[test]
    fn native_windows_is_refused_with_the_wsl2_way() {
        let said = SandboxError::NoDriver { os: "windows", level: Level::Project }.to_string();
        assert!(said.contains("WSL2") && said.contains("is not run"), "{said}");
        let other = SandboxError::NoDriver { os: "freebsd", level: Level::Project }.to_string();
        assert!(!other.contains("WSL2"), "{other}");
    }
}
