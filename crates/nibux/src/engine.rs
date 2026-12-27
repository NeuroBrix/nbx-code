//! `nibux engine setup`: the latest NeuroBrix installed with the newest libraries it allows (`python -m pip install
//! --upgrade --upgrade-strategy eager neurobrix`, with the Python of the environment `neurobrix` belongs to), then NeuroBrix's own `neurobrix setup`, run and reported - never done again
//! here: the engine knows which torch build each driver needs, nibux does not. What follows `--` on nibux's line is passed to it as typed
//! (`nibux engine setup -- --help`). `nibux models get` hands the file it fetched to `neurobrix import` the same way
//! (`run`).
//! - The `neurobrix` set up is the one installed next to `nibux` (the same environment's scripts folder: pip puts both
//!   there), else the first on PATH (absolute folders only); with none, the Python next to `nibux` installs it first;
//!   without that Python either, it is refused by name with the pip line.
//! - The engine may set itself up in another environment than the one it was installed in (a Python that has torch
//!   builds): its last line names the `neurobrix` to use from then on (`NBX-ENGINE-PATH <path>`). nibux reads it as it
//!   passes the output through, says it and keeps it in `~/.nibux/engine`: `neurobrix()`, which `nibux models get`
//!   asks, takes that one first. `setup` itself never starts from it, and one that ends well without naming a path
//!   (nothing passed after `--`) forgets it.
//! - The Python is the one next to `neurobrix` (a virtual environment's `bin/` or `Scripts\`), else, on Unix, the
//!   interpreter its `#!` line names; none found is refused by name with the pip line. pip runs from that Python's own
//!   folder: `-m` puts the current folder on the import path, and the project's folder never chooses the program. A pip
//!   that fails ends the command with pip's code: an older engine is not set up in silence.
//! - Both run OUTSIDE the sandbox, with the person's own rights, standard streams and environment: it installs into
//!   the person's Python environment. The first line says so, with the exact command (`command_line`: each argument
//!   quoted when it has to be); the output is passed through as it comes; the last line says the exit code, which is
//!   nibux's own.
//! - On a machine the local engine does not run on it is refused before anything runs, in one neutral sentence
//!   (macOS: `sysctl hw.optional.arm64` not 1).
//! - Exit codes: neurobrix's own (4 when it could not be started, or was ended without one, or when pip left no
//!   `neurobrix`); 64 a refusal (none found and no Python to install it with, a machine the engine does not run on).
use nibux_hub::kept::{self, Refused};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Stdio};

/// What a person runs to install the engine.
const PIP_LINE: &str = "python -m pip install --upgrade --upgrade-strategy eager neurobrix";

/// What nibux runs with the engine's Python before `neurobrix setup`: the latest NeuroBrix, and with `eager` the newest
/// of each library its own requirements allow (nbxtensor, nbxgrammar where the engine's markers ask for it): nibux
/// holds no copy of them. pip's own settings in the environment apply as usual: `PIP_FIND_LINKS` and `PIP_PRE`
/// install a release candidate from a folder.
const UPGRADE: [&str; 7] = ["-m", "pip", "install", "--upgrade", "--upgrade-strategy", "eager", "neurobrix"];

/// How `neurobrix setup` names, on a line of its own, the `neurobrix` of the environment it set up.
const ENGINE_PATH: &str = "NBX-ENGINE-PATH ";

/// The most of one output line kept to look for `ENGINE_PATH`, and the most read back from `~/.nibux/engine`.
const LINE_MOST: usize = 8 * 1024;

/// Where the engine `neurobrix setup` named is kept, as it is said.
const KEPT_SHOWN: &str = "~/.nibux/engine";

/// When `neurobrix` could not be started, or ended without a code.
const FAILED: u8 = 4;

/// The names `neurobrix` may have in a folder: pip's launcher on Windows (an `.exe`; a `.cmd` or `.bat` also run),
/// the script itself elsewhere.
#[cfg(windows)]
const NAMES: [&str; 3] = ["neurobrix.exe", "neurobrix.cmd", "neurobrix.bat"];
#[cfg(not(windows))]
const NAMES: [&str; 1] = ["neurobrix"];

/// The names of the Python next to `neurobrix` in a virtual environment.
#[cfg(windows)]
const PYTHONS: [&str; 1] = ["python.exe"];
#[cfg(not(windows))]
const PYTHONS: [&str; 2] = ["python3", "python"];

/// `neurobrix` in `folder`, when one is there that can be run.
fn in_folder(folder: &Path) -> Option<PathBuf> {
    NAMES.iter().map(|name| folder.join(name)).find(|path| runnable(path))
}

#[cfg(unix)]
fn runnable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(path).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

#[cfg(not(unix))]
fn runnable(path: &Path) -> bool {
    std::fs::metadata(path).is_ok_and(|m| m.is_file())
}

/// The Python of the environment `neurobrix` belongs to: the one next to it, else (Unix) the absolute interpreter its
/// `#!` line names.
fn python_of(neurobrix: &Path) -> Option<PathBuf> {
    python_in(neurobrix.parent()?).or_else(|| shebang(neurobrix))
}

/// The Python in `folder`, when one is there that can be run.
fn python_in(folder: &Path) -> Option<PathBuf> {
    PYTHONS.iter().map(|name| folder.join(name)).find(|path| runnable(path))
}

/// The interpreter a script's first line names (`#!/abs/python3`, as pip writes it), when it is a Python that can be
/// run (a shell wrapper's `#!/bin/sh` is not); never on Windows, where pip's launcher is an `.exe`.
fn shebang(script: &Path) -> Option<PathBuf> {
    if cfg!(windows) {
        return None;
    }
    let mut first = String::new();
    std::io::BufRead::read_line(&mut std::io::BufReader::new(std::fs::File::open(script).ok()?), &mut first).ok()?;
    let named = PathBuf::from(first.strip_prefix("#!")?.split_whitespace().next()?);
    let a_python = named.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with("python"));
    (a_python && named.is_absolute() && runnable(&named)).then_some(named)
}

/// The folder nibux runs from: its environment's scripts folder when pip installed it.
fn own_folder() -> Option<PathBuf> {
    std::env::current_exe().ok()?.parent().map(Path::to_path_buf)
}

/// The `neurobrix` nibux runs: next to it first, then on PATH (a relative PATH entry is passed over: the project's
/// folder never chooses the program).
fn found(own: Option<&Path>, path: Option<&std::ffi::OsStr>) -> Option<PathBuf> {
    let on_path = || path.map(std::env::split_paths).into_iter().flatten().filter(|dir| dir.is_absolute()).find_map(|dir| in_folder(&dir));
    own.and_then(in_folder).or_else(on_path)
}

/// The `neurobrix` nibux runs: the one the last `neurobrix setup` named, else the one `found`; or why there is none.
/// `then` is what to run after installing it.
pub(crate) fn neurobrix(then: &str) -> Result<PathBuf, String> {
    if let Some(set_up) = remembered() {
        return Ok(set_up);
    }
    let own = own_folder();
    found(own.as_deref(), std::env::var_os("PATH").as_deref()).ok_or_else(|| none_found(own.as_deref(), then))
}

/// Why there is no `neurobrix`: where it was looked for, and the pip line.
fn none_found(own: Option<&Path>, then: &str) -> String {
    let next_to = own.map_or_else(|| "nibux's folder".to_string(), |dir| dir.display().to_string());
    format!("neurobrix was found neither next to nibux ({next_to}) nor on PATH: install NeuroBrix in the Python \
             environment nibux is installed in, with {PIP_LINE}, then {then}")
}

/// `~/.nibux/engine`.
fn kept_file() -> Option<PathBuf> {
    Some(crate::home::person().ok()?.join(".nibux").join("engine"))
}

/// The `neurobrix` kept, when it can still be run (its environment may have been removed since: the usual search then
/// decides). A record that cannot be read is said, and passed over.
fn remembered() -> Option<PathBuf> {
    match kept::read(&kept_file()?, LINE_MOST as u64) {
        Ok(text) => text.map(|t| PathBuf::from(t.trim())).filter(|path| path.is_absolute() && runnable(path)),
        Err(refused) => {
            eprintln!("nibux: {}", said(&refused));
            None
        }
    }
}

fn said(refused: &Refused) -> String {
    match refused {
        Refused::Link => format!("{KEPT_SHOWN} is a link: nibux never reads nor writes it through one"),
        Refused::NotRegular => format!("{KEPT_SHOWN} is not a regular file"),
        Refused::Io(e) => format!("{KEPT_SHOWN}: {e}"),
    }
}

/// The engine a setup that ended well `named`, kept and said; `forget` when it named none: what an earlier one named is
/// no longer the engine set up. What could not be done is said: `models get` would use another engine.
fn keep(named: Option<&str>, forget: bool, said_by: &str) {
    let Some(file) = kept_file() else {
        if let Some(path) = named {
            eprintln!("nibux: the engine now runs from {path}; it could not be kept: no home folder");
        }
        return;
    };
    let done = match named.map(Path::new) {
        Some(path) if !(path.is_absolute() && runnable(path)) => {
            eprintln!("nibux: neurobrix setup named {} as the engine: it cannot be run, and is not kept", path.display());
            return;
        }
        Some(path) => kept::write(&file, &format!("{}\n", path.display()))
            .map(|()| println!("{said_by}: the engine now runs from {}, kept in {KEPT_SHOWN} for nibux models get", path.display())),
        None if forget => kept::remove(&file).map(|_| ()),
        None => Ok(()),
    };
    if let Err(refused) = done {
        eprintln!("nibux: the engine neurobrix setup set up could not be kept: {}", said(&refused));
    }
}

/// The refusal, in the owner's neutral words, on a machine the local engine does not run on.
const DOES_NOT_RUN: &str = "This application does not run on this machine";

/// Why the local engine cannot run on this machine, or `None`: `os` is the system nibux runs on, `arm64` the answer
/// of `sysctl hw.optional.arm64` on macOS (`None` when it could not be read: the engine's own setup decides).
fn no_local_engine(os: &str, arm64: Option<bool>) -> Option<String> {
    (os == "macos" && arm64 == Some(false)).then(|| DOES_NOT_RUN.to_string())
}

/// macOS: whether `hw.optional.arm64` is 1 (a translated nibux included); `None` elsewhere, or when `sysctl` could not
/// be run.
fn arm64() -> Option<bool> {
    if !cfg!(target_os = "macos") {
        return None;
    }
    let out = std::process::Command::new("/usr/sbin/sysctl").args(["-n", "hw.optional.arm64"]).output().ok()?;
    Some(out.status.success() && String::from_utf8_lossy(&out.stdout).trim() == "1")
}

/// `nibux engine setup [-- ARG...]`: the latest NeuroBrix installed, then `neurobrix setup ARG...`.
pub(crate) fn setup(passed: &[String]) -> Result<u8, String> {
    const SAID_BY: &str = "nibux engine setup";
    if let Some(why) = no_local_engine(std::env::consts::OS, arm64()) {
        return Err(why);
    }
    let own = own_folder();
    let look = || found(own.as_deref(), std::env::var_os("PATH").as_deref());
    let there = look();
    let (python, into) = match &there {
        Some(neurobrix) => (python_of(neurobrix).ok_or_else(|| {
            format!("the Python that {} belongs to was found neither next to it nor in its first line: run {PIP_LINE} with \
                     that Python, then neurobrix setup", neurobrix.display())
        })?, "neurobrix belongs to"),
        None => (own.as_deref().and_then(python_in).ok_or_else(|| none_found(own.as_deref(), "run nibux engine setup again"))?,
                 "nibux is installed in"),
    };
    let upgrade: Vec<String> = UPGRADE.iter().map(|a| a.to_string()).collect();
    let installed = launched(&python, &upgrade, python.parent(), "pip install", SAID_BY,
                             &format!("it installs the latest NeuroBrix into the Python environment {into}"), &mut Command::status);
    if installed != 0 {
        println!("{SAID_BY}: the latest NeuroBrix could not be installed: neurobrix setup was not run");
        return Ok(installed);
    }
    let Some(neurobrix) = there.or_else(look) else {
        println!("{SAID_BY}: pip installed NeuroBrix, and neurobrix is neither next to nibux nor on PATH: run neurobrix setup \
                  with the environment {} belongs to", python.display());
        return Ok(FAILED);
    };
    let args: Vec<String> = std::iter::once("setup".to_string()).chain(passed.iter().cloned()).collect();
    Ok(launched(&neurobrix, &args, None, "neurobrix setup", SAID_BY, "it installs the engine's libraries", &mut |command| {
        let (status, named) = passed_through(command)?;
        if status.success() {
            keep(named.as_deref(), passed.is_empty(), SAID_BY);
        }
        Ok(status)
    }))
}

/// `command` run with its standard output passed through as it comes (a question without its line end included), and
/// the path its last `NBX-ENGINE-PATH` line named. The other streams are the person's own.
fn passed_through(command: &mut Command) -> std::io::Result<(ExitStatus, Option<String>)> {
    command.stdout(Stdio::piped()).env("PYTHONUNBUFFERED", "1");    // a pipe: Python would hold its lines back
    if cfg!(windows) {
        command.env("PYTHONIOENCODING", "utf-8");                   // and would write the code page, not the console's text
    }
    let mut child = command.spawn()?;
    let mut named = None;
    if let Some(mut from) = child.stdout.take() {
        let (mut chunk, mut line, mut out) = ([0u8; 4096], Vec::new(), std::io::stdout());
        loop {
            let read = match from.read(&mut chunk) {
                Ok(0) => break,
                Ok(read) => &chunk[..read],
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(_) => break,
            };
            let _ = out.write_all(read).and_then(|()| out.flush());  // nobody reads any more: the setup still goes on
            for &byte in read {
                match byte {
                    b'\n' => {
                        named = path_named(&line).or(named);
                        line.clear();
                    }
                    _ if line.len() < LINE_MOST => line.push(byte),
                    _ => {}
                }
            }
        }
        named = path_named(&line).or(named);
    }
    Ok((child.wait()?, named))
}

/// The path an `NBX-ENGINE-PATH` line names.
fn path_named(line: &[u8]) -> Option<String> {
    let path = std::str::from_utf8(line).ok()?.strip_prefix(ENGINE_PATH)?.trim();
    (!path.is_empty()).then(|| path.to_string())
}

/// `neurobrix` run with `args` outside the sandbox, with the person's rights and standard streams, said first as the
/// exact command (`said_by` names the nibux command, `what_it_does` why it runs outside); its exit code, said last.
pub(crate) fn run(neurobrix: &Path, args: &[String], said_by: &str, what_it_does: &str) -> u8 {
    let name = format!("neurobrix {}", args.first().map_or("", String::as_str));
    launched(neurobrix, args, None, &name, said_by, what_it_does, &mut Command::status)
}

/// `program` run with `args` (from the folder `from` when given) as `run` says it: the command first, its output as it
/// comes, `name` and its exit code last. `how` starts it and waits for its end.
fn launched(program: &Path, args: &[String], from: Option<&Path>, name: &str, said_by: &str, what_it_does: &str,
            how: &mut dyn FnMut(&mut Command) -> std::io::Result<ExitStatus>) -> u8 {
    let command = crate::command_line::shown(program, args);
    println!("{said_by}: running {command}, outside the sandbox, with your rights: {what_it_does}");
    let _ = std::io::stdout().flush();
    let mut started = Command::new(program);
    if let Some(folder) = from {
        started.current_dir(folder);
    }
    let status = match how(started.args(args)) {
        Ok(status) => status,
        Err(e) => {
            eprintln!("nibux: {} could not be started: {e}", program.display());
            return FAILED;
        }
    };
    match status.code() {
        Some(code) => {
            println!("{said_by}: {name} exited with code {code}");
            u8::try_from(code).unwrap_or(FAILED)
        }
        None => {
            println!("{said_by}: {name} was ended without an exit code ({status})");
            FAILED
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("nibux-engine-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn put(dir: &Path) -> PathBuf {
        let file = dir.join(NAMES[0]);
        std::fs::write(&file, "").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        file
    }

    #[test]
    fn a_machine_the_engine_does_not_run_on_is_refused_in_one_neutral_sentence_and_the_others_go_on() {
        assert_eq!(no_local_engine("macos", Some(false)).as_deref(), Some("This application does not run on this machine"));
        assert_eq!(no_local_engine("macos", Some(true)), None, "arm64, even translated");
        assert_eq!(no_local_engine("macos", None), None, "not known: neurobrix setup decides");
        assert_eq!(no_local_engine("linux", None), None);
        assert_eq!(no_local_engine("windows", None), None);
    }

    #[test]
    fn the_one_next_to_nibux_comes_first_then_path_and_a_relative_path_entry_is_passed_over() {
        let (own, on_path, empty) = (folder("own"), folder("path"), folder("empty"));
        let there = put(&on_path);
        let path = std::env::join_paths([empty.clone(), on_path.clone()]).unwrap();
        assert_eq!(found(Some(&empty), Some(&path)), Some(there.clone()), "PATH, when none is next to nibux");
        let here = put(&own);
        assert_eq!(found(Some(&own), Some(&path)), Some(here), "next to nibux first");
        assert_eq!(found(Some(&empty), None), None);
        let relative = std::env::join_paths([PathBuf::from("."), PathBuf::from("bin")]).unwrap();
        assert_eq!(found(None, Some(&relative)), None, "never a relative PATH entry");
    }

    #[cfg(unix)]
    #[test]
    fn the_python_is_the_one_next_to_neurobrix_else_the_python_its_first_line_names_never_a_shell() {
        use std::os::unix::fs::PermissionsExt;
        let (venv, user, elsewhere) = (folder("venv"), folder("user"), folder("elsewhere"));
        let python = elsewhere.join("python3.12");
        std::fs::write(&python, "").unwrap();
        std::fs::set_permissions(&python, std::fs::Permissions::from_mode(0o755)).unwrap();
        let next = put(&venv);
        std::fs::write(venv.join("python3"), "").unwrap();
        std::fs::set_permissions(venv.join("python3"), std::fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(python_of(&next), Some(venv.join("python3")), "a virtual environment's own Python");
        let script = user.join("neurobrix");
        for (first, found) in [(format!("#!{}\n", python.display()), Some(python.clone())), ("#!/bin/sh\n".to_string(), None),
                               ("#!python3\n".to_string(), None), ("import sys\n".to_string(), None)] {
            std::fs::write(&script, format!("{first}rest\n")).unwrap();
            assert_eq!(python_of(&script), found, "{first:?}");
        }
    }

    #[test]
    fn the_engine_path_line_is_read_and_no_other() {
        assert_eq!(path_named(b"NBX-ENGINE-PATH /opt/e nv/bin/neurobrix\r").as_deref(), Some("/opt/e nv/bin/neurobrix"));
        for other in [&b"NBX-ENGINE-PATH "[..], b"the NBX-ENGINE-PATH /x", b"NBX-ENGINE-PATHS /x", b"", b"\xff"] {
            assert_eq!(path_named(other), None);
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_file_that_cannot_be_run_is_not_taken() {
        let dir = folder("plain");
        std::fs::write(dir.join("neurobrix"), "").unwrap();
        assert_eq!(in_folder(&dir), None);
    }
}
