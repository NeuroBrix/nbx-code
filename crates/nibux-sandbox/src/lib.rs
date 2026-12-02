//! The local sandbox: runs ONE command under a policy the operating system enforces.
//!
//! CONTRACT (brick 3 of NBX Code; it EXECUTES a policy, it decides none).
//! - Takes: a shell command, a `Policy` (data: level, network, the project, the home, the secret patterns, what is
//!   never read), the parent's environment as pairs, a time limit. The command's language is the system's (`SHELL`):
//!   a `/bin/sh` line on Unix, a Windows PowerShell 5.1 script on Windows (run by its full path as `-Command`, after
//!   a prologue that makes its input and output UTF-8; its exit code is the script's `exit`, else 1 when its last
//!   statement failed).
//! - Gives: `Outcome` — the exit code, the combined output, whether the time limit stopped it, and the variables
//!   stripped from the child's environment (name and value: the journal keeps those values out of its lines).
//! - The child runs in the project directory with a private temporary directory, removed afterwards.
//! - Levels: `ReadOnly` (writes only in the private temporary directory) and `Project` (writes in the project too,
//!   never in `.git` nor `.nibux`). Every level is a profile: no command is ever started without one. The design's
//!   third level (`Host`, design page §9) is not in this build.
//! - Read and network are tied: network isolated -> reads everywhere less the deny data; network opened -> the home
//!   is not readable, the project is. The project's secret files are never readable.
//! - Drivers: Seatbelt on macOS, bubblewrap on Linux (design page §20), an AppContainer and a Job Object on Windows
//!   (`windows`).
//! - On Windows a command runs in an AppContainer of its project and level (one per project: `access_container`),
//!   which reads only what an access list gives it: the system's folders, the project, the folders opened
//!   (`Policy::with_opened`), its private temporary directory — nothing else of the home, and no other project,
//!   whatever the network. The network is isolated or refused by name: the proxied and the opened network are not
//!   in this version. Inside the project, `.git`, `.nibux` and the secret files are cut out of what the project
//!   gives, before it is given (their access lists stop inheriting while nibux runs; the person's own rights are
//!   copied, unchanged); no access list is changed through a link. Every change to an access list, and every
//!   container profile registered, is first written in a ledger under the home's `.nibux`, kept for the life of the
//!   process and put back at its end, or by `release`; what a killed nibux left is put back by the next one, before
//!   anything else. A `.git` or `.nibux` that is a link is refused by name at the project level, and so is the home's
//!   `.nibux` when the project holds it (it is kept read-only: no command writes a ledger). In a command the project
//!   is also the PowerShell drive `Project:`, its starting location (`windows/prologue.ps1`).
//! - `start(argv, policy, env)`: the same, for a LONG-LIVED program (an MCP server): started under the same driver
//!   and the same environment stripping, its stdin, stdout and stderr piped to the caller (on Windows the program is
//!   found on the path given to it and run directly, no shell between; a batch file is refused by name); gives `Running`, whose
//!   drop stops the program and everything it started; `Running::stopper` gives a `Stopper` that does the same stop
//!   from another thread (a second Ctrl-C exits without drops). Never started unconfined either. Its mounts
//!   are made once: under bubblewrap at the project level, a read-only directory missing at its start is made empty
//!   to be laid read-only, and removed when it stops if still empty (`placeholder`).
//! - Refuses by name: an operating system with no driver for the level asked, a driver not installed, on Windows
//!   a network other than isolated, an access list that cannot be set and a ledger that cannot be written — never
//!   a silent unconfined run.

#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub(crate) mod bwrap;
mod environment;
mod linked;
mod named;
#[cfg(target_os = "linux")]
mod landlock;
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub(crate) mod plan;
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub(crate) mod seccomp;
#[cfg_attr(not(any(target_os = "linux", windows)), allow(dead_code))]
mod placeholder;
mod policy;
mod process;
mod running;
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
mod seatbelt;
#[cfg_attr(not(windows), allow(dead_code))]
mod windows;

pub use policy::{is_secret_path, Level, Network, Policy, ProxyPlace};
pub use named::plain_path;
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
    /// At the project level, `.git` or `.nibux` is a link whose target does not exist:
    /// a program could create the target, which nothing lays read-only, and plant a git hook there.
    DanglingReadOnly(std::path::PathBuf),
    /// Windows: the network asked is not the isolated one (the only one an AppContainer gives without an administrator).
    WindowsNetwork(Network),
    /// At the project level, `.git` or `.nibux`, or a file or folder directly in `.git`, `.git/hooks` or `.nibux`, is
    /// a link (inside the project or outside it): a command could write through the link's target, which the sandbox
    /// does not lay read-only by that name (`linked`).
    LinkedReadOnly(std::path::PathBuf),
    /// At the project level, `.git` is a file naming its repository folder (`gitdir:`) inside the project: a folder of
    /// the project, which a command could change (`linked`).
    GitdirInProject { git: std::path::PathBuf, folder: String },
    /// At the project level (Unix), a file directly in `.git`, `.git/hooks` or `.nibux` has a second name (a hard
    /// link): a command could change it through that name (`linked`).
    HardLinkedReadOnly(std::path::PathBuf),
    /// Windows: the access list of this path could not be read or set for the sandbox's container.
    Access { path: std::path::PathBuf, why: std::io::Error },
    /// Windows: the ledger of the access lists the sandbox changes could not be written under the home's `.nibux`.
    Ledger { path: std::path::PathBuf, why: std::io::Error },
    /// The command could not be started.
    Spawn(String),
}

impl fmt::Display for SandboxError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SandboxError::NoDriver { os, level } => write!(
                f, "no sandbox driver confines the level {level:?} on {os}: the command is not run"),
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
            SandboxError::WindowsNetwork(network) => write!(
                f, "{} is not available on Windows in this version{}: run with --network none. The command is not run",
                if *network == Network::Proxy { "the proxied network" } else { "an opened network" },
                if *network == Network::Proxy { " (the sandbox reaches a proxy on this machine only with an administrator's exemption)" } else { "" }),
            SandboxError::LinkedReadOnly(path) => write!(
                f, "{} is a link: at the project level nibux keeps .git and .nibux read-only by their own names, and a \
                    command could change them through what the link points to (and plant a git hook your git then runs); \
                    put the file or folder itself there, or run with --level read-only. The command is not run", path.display()),
            SandboxError::GitdirInProject { git, folder } => write!(
                f, "{} names its repository folder inside the project (gitdir: {folder}): at the project level nibux \
                    keeps .git read-only by its own name, and a command could change that folder (and plant a git hook \
                    your git then runs); move the repository folder to .git, or run with --level read-only. The command \
                    is not run", git.display()),
            SandboxError::HardLinkedReadOnly(path) => write!(
                f, "{} has another name (a hard link): at the project level nibux keeps .git and .nibux read-only by \
                    their own names, and a command could change this file through the other one; remove the other name, \
                    or run with --level read-only. The command is not run", path.display()),
            SandboxError::Access { path, why } => write!(
                f, "the access of {} could not be set for the sandbox ({why}): the command would not be confined as \
                    asked, so it is not run", path.display()),
            SandboxError::Ledger { path, why } => write!(
                f, "the sandbox's record of the access lists it changes could not be written ({}: {why}): without it \
                    they could not be put back, so nothing is changed and the command is not run", path.display()),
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
    linked::refuse_other_names(policy)?;
    let scratch = process::Scratch::new().map_err(|e| SandboxError::Spawn(e.to_string()))?;
    let (child_env, stripped) = environment::for_child(env, policy, scratch.path());
    let (argv, hook) = confined(Asked::Line(command), policy, scratch.path(), &child_env)?;
    let (exit, kept, timed_out) = process::run(&argv, input, &policy.project, &child_env, limit, hook).map_err(SandboxError::Spawn)?;
    Ok(Outcome { exit, output: kept.text, timed_out, cut: kept.cut, stripped })
}

/// Start `argv` (a program and its arguments) under `policy`, its pipes handed back. `env` is the parent's
/// environment. The program runs under the SAME driver path as `run`: there is no way to start one unconfined.
pub fn start(argv: &[String], policy: &Policy, env: &[(String, String)]) -> Result<Running, SandboxError> {
    if argv.is_empty() {
        return Err(SandboxError::Spawn("no program to start".to_string()));
    }
    linked::refuse_other_names(policy)?;
    let scratch = process::Scratch::new().map_err(|e| SandboxError::Spawn(e.to_string()))?;
    let held = held_read_only(policy).map_err(|e| SandboxError::Spawn(format!("a read-only directory could not be made: {e}")))?;
    let (child_env, stripped) = environment::for_child(env, policy, scratch.path());
    let (argv, hook) = confined(Asked::Program(argv), policy, scratch.path(), &child_env)?;
    let started = process::start(&argv, &policy.project, &child_env, hook).map_err(SandboxError::Spawn)?;
    Ok(Running::new(started, scratch, held, stripped))
}

/// Windows: remove from `project` (and from what was given with it: its secret files, the folders opened) the
/// access its containers were given, and delete their profiles, unless a command or a program still runs in it.
/// Called when a session, or a subagent working in a project of its own, ends; without this call it is done when the
/// process ends. Nothing to do on the other systems: they change nothing on disk.
pub fn release(project: &std::path::Path) {
    #[cfg(windows)]
    windows::release(project);
    #[cfg(not(windows))]
    let _ = project;
}

/// Windows: how many entries of the access list of `path`, its own or inherited, name an AppContainer (none once
/// the project is released: what a check, or a person, looks at to see nothing was left behind).
#[cfg(windows)]
pub fn access_entries(path: &std::path::Path) -> std::io::Result<usize> {
    windows::entries(path)
}

/// Windows: the access list of `path` as text (SDDL), as it is now: after `release`, or after the next nibux put
/// back what a killed one left, it reads as it did before the sandbox touched it.
#[cfg(windows)]
pub fn access_list(path: &std::path::Path) -> std::io::Result<String> {
    windows::list(path)
}

/// Windows: the name of the AppContainer a command under `policy` runs in (what Windows registers its profile by):
/// one per project and level, the same in every process of the person.
#[cfg(windows)]
pub fn access_container(policy: &Policy) -> String {
    windows::container_name(&policy.project, policy.level)
}

/// What is asked to run: a line in the system's shell language, or a program and its arguments.
#[derive(Clone, Copy)]
pub(crate) enum Asked<'a> {
    Line(&'a str),
    Program(&'a [String]),
}

impl Asked<'_> {
    /// As one `/bin/sh` line: a program and its arguments take the shell's place (`exec`), each word quoted whole.
    #[cfg(unix)]
    fn line(&self) -> std::borrow::Cow<'_, str> {
        match self {
            Asked::Line(line) => std::borrow::Cow::Borrowed(line),
            Asked::Program(argv) => format!("exec {}", argv.iter().map(|a| quoted(a)).collect::<Vec<_>>().join(" ")).into(),
        }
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

/// Seatbelt (macOS) denies a write by path, whether the path exists or not: nothing to hold. On Windows what is
/// held belongs to the project's grant, made before each command and kept for the process's life (`windows::grants`).
#[cfg(not(target_os = "linux"))]
fn held_read_only(_policy: &Policy) -> std::io::Result<placeholder::Held> {
    Ok(placeholder::Held::default())
}

/// One word for `/bin/sh`, whatever it holds: single-quoted, a single quote written as `'\''`.
#[cfg(unix)]
fn quoted(word: &str) -> String {
    format!("'{}'", word.replace('\'', "'\\''"))
}

/// The command line that runs what is `asked` under the driver of this operating system. The ONLY way a command is
/// started: there is no path without a profile (design page §9.3 (d)). `env` is the child's environment.
#[cfg(target_os = "macos")]
fn confined(asked: Asked<'_>, policy: &Policy, scratch: &std::path::Path, _env: &[(String, String)]) -> Result<(Vec<String>, Option<process::Hook>), SandboxError> {
    Ok((seatbelt::argv(&asked.line(), policy, scratch), None))
}

/// Linux (design page §20, as measured): bubblewrap first — it alone keeps `.git` and `.nibux` read-only inside a
/// writable project; Landlock + seccomp where bubblewrap is missing, at the read-only level only (Landlock grants a
/// right to a whole tree and cannot carve `.git` out of it); otherwise a refusal by name.
#[cfg(target_os = "linux")]
fn confined(asked: Asked<'_>, policy: &Policy, scratch: &std::path::Path, _env: &[(String, String)]) -> Result<(Vec<String>, Option<process::Hook>), SandboxError> {
    let command = &asked.line();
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

/// Windows: the process is created in the AppContainer of the level, which the "hook" names (`windows`); a one-shot
/// line is a PowerShell script, a program is run directly.
#[cfg(windows)]
fn confined(asked: Asked<'_>, policy: &Policy, scratch: &std::path::Path, env: &[(String, String)]) -> Result<(Vec<String>, Option<process::Hook>), SandboxError> {
    let (argv, container) = windows::confine(asked, policy, scratch, env)?;
    Ok((argv, Some(container)))
}

#[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
fn confined(_asked: Asked<'_>, policy: &Policy, _scratch: &std::path::Path, _env: &[(String, String)]) -> Result<(Vec<String>, Option<process::Hook>), SandboxError> {
    Err(SandboxError::NoDriver { os: std::env::consts::OS, level: policy.level })
}

#[cfg(test)]
mod refusal_words {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn a_word_is_quoted_whole_for_the_shell() {
        assert_eq!(quoted("plain"), "'plain'");
        assert_eq!(quoted("it's $HOME; rm -rf /"), "'it'\\''s $HOME; rm -rf /'");
    }

    #[test]
    fn a_system_without_a_driver_is_refused_by_name() {
        let said = SandboxError::NoDriver { os: "freebsd", level: Level::Project }.to_string();
        assert!(said.contains("freebsd") && said.contains("is not run"), "{said}");
    }

    #[test]
    fn what_windows_cannot_confine_is_refused_with_the_way_out() {
        let proxy = SandboxError::WindowsNetwork(Network::Proxy).to_string();
        assert!(proxy.contains("the proxied network is not available on Windows in this version") && proxy.contains("--network none")
                && proxy.contains("is not run"), "{proxy}");
        let open = SandboxError::WindowsNetwork(Network::Open).to_string();
        assert!(open.contains("an opened network is not available on Windows") && open.contains("--network none"), "{open}");
        let link = SandboxError::LinkedReadOnly(std::path::PathBuf::from("p/.git")).to_string();
        assert!(link.contains(".git is a link") && link.contains("--level read-only") && link.contains("is not run"), "{link}");
        let access = SandboxError::Access { path: std::path::PathBuf::from("p"), why: std::io::Error::other("denied") }.to_string();
        assert!(access.contains("the access of p could not be set") && access.contains("denied") && access.contains("not run"), "{access}");
        let ledger = SandboxError::Ledger { path: std::path::PathBuf::from("h/.nibux"), why: std::io::Error::other("read-only") }.to_string();
        assert!(ledger.contains("record of the access lists it changes could not be written (h/.nibux: read-only)") && ledger.contains("is not run"), "{ledger}");
    }

    #[test]
    fn the_language_of_a_command_is_the_systems() {
        assert_eq!(SHELL, if cfg!(windows) { Shell::PowerShell } else { Shell::Posix });
    }
}
