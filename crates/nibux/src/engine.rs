//! `nibux engine setup`: the latest NeuroBrix installed (`python -m pip install --upgrade neurobrix nbxtensor
//! nbxgrammar`, with the Python of the environment `neurobrix` belongs to), then NeuroBrix's own `neurobrix setup`, run and reported — never done again
//! here: the engine knows which torch build each driver needs, nibux does not. What follows `--` on nibux's line is passed to it as typed
//! (`nibux engine setup -- --help`). `nibux models get` hands the file it fetched to `neurobrix import` the same way
//! (`run`).
//! - The `neurobrix` run is the one installed next to `nibux` (the same environment's scripts folder: pip puts both
//!   there), else the first on PATH (absolute folders only); none found is refused by name with the pip line.
//! - The Python is the one next to `neurobrix` (a virtual environment's `bin/` or `Scripts\`), else, on Unix, the
//!   interpreter its `#!` line names; none found is refused by name with the pip line. pip runs from that Python's own
//!   folder: `-m` puts the current folder on the import path, and the project's folder never chooses the program. A pip
//!   that fails ends the command with pip's code: an older engine is not set up in silence.
//! - Both run OUTSIDE the sandbox, with the person's own rights, standard streams and environment: it installs into
//!   the person's Python environment. The first line says so, with the exact command (`command_line`: each argument
//!   quoted when it has to be); the output is passed through as it comes; the last line says the exit code, which is
//!   nibux's own.
//! - On an Intel Mac it is refused by name before anything runs: the local engine needs Apple Silicon on macOS
//!   (`sysctl hw.optional.arm64`); nibux itself runs there against a model served elsewhere (`--base-url`).
//! - Exit codes: neurobrix's own (4 when it could not be started, or was ended without one); 64 a refusal (none
//!   found, an Intel Mac).
use std::io::Write;
use std::path::{Path, PathBuf};

/// What a person runs to install the engine.
const PIP_LINE: &str = "python -m pip install --upgrade neurobrix";

/// What nibux runs with the engine's Python before `neurobrix setup`: the latest NeuroBrix and the two libraries it is
/// built on, named so a floor the installed ones already meet does not keep them old. nbxgrammar is asked for where the
/// engine itself installs it (its own environment marker, evaluated by pip: false elsewhere, so no build from source
/// where it has no wheel). pip's own settings in the environment apply as usual: `PIP_FIND_LINKS` and `PIP_PRE`
/// install a release candidate from a folder.
const UPGRADE: [&str; 7] = ["-m", "pip", "install", "--upgrade", "neurobrix", "nbxtensor", NBXGRAMMAR];

/// nbxgrammar, with the environment marker of NeuroBrix's own requirement of it.
const NBXGRAMMAR: &str = "nbxgrammar; (sys_platform == \"darwin\" and (platform_machine == \"arm64\" or platform_machine == \"x86_64\")) \
    or (sys_platform == \"linux\" and (platform_machine == \"x86_64\" or platform_machine == \"aarch64\")) \
    or (sys_platform == \"win32\" and platform_machine == \"AMD64\")";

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
    let folder = neurobrix.parent()?;
    PYTHONS.iter().map(|name| folder.join(name)).find(|path| runnable(path)).or_else(|| shebang(neurobrix))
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

/// The `neurobrix` nibux runs, or why there is none: where it looked, and the pip line; `then` is what to run after
/// installing it.
pub(crate) fn neurobrix(then: &str) -> Result<PathBuf, String> {
    let own = own_folder();
    found(own.as_deref(), std::env::var_os("PATH").as_deref()).ok_or_else(|| {
        let next_to = own.map_or_else(|| "nibux's folder".to_string(), |dir| dir.display().to_string());
        format!("neurobrix was found neither next to nibux ({next_to}) nor on PATH: install NeuroBrix in the Python \
                 environment nibux is installed in, with {PIP_LINE}, then {then}")
    })
}

/// Why the local engine cannot run on this machine, or `None`: `os` is the system nibux runs on, `apple_silicon` the
/// answer of `sysctl hw.optional.arm64` on macOS (`None` when it could not be read: the engine's own setup decides).
fn no_local_engine(os: &str, apple_silicon: Option<bool>) -> Option<String> {
    (os == "macos" && apple_silicon == Some(false)).then(|| {
        "the local NeuroBrix engine needs Apple Silicon on macOS, and this Mac has an Intel processor: nothing is \
         installed. nibux itself runs here against a model served elsewhere (neurobrix serve on another machine, \
         llama.cpp, Ollama, any OpenAI-compatible server): give its address with --base-url URL"
            .to_string()
    })
}

/// macOS: whether the processor is Apple Silicon (`hw.optional.arm64` is 1 there, a translated nibux included; an
/// Intel Mac says 0 or does not know the name); `None` elsewhere, or when `sysctl` could not be run.
fn apple_silicon() -> Option<bool> {
    if !cfg!(target_os = "macos") {
        return None;
    }
    let out = std::process::Command::new("/usr/sbin/sysctl").args(["-n", "hw.optional.arm64"]).output().ok()?;
    Some(out.status.success() && String::from_utf8_lossy(&out.stdout).trim() == "1")
}

/// `nibux engine setup [-- ARG...]`: the latest NeuroBrix installed, then `neurobrix setup ARG...`.
pub(crate) fn setup(passed: &[String]) -> Result<u8, String> {
    const SAID_BY: &str = "nibux engine setup";
    if let Some(why) = no_local_engine(std::env::consts::OS, apple_silicon()) {
        return Err(why);
    }
    let neurobrix = neurobrix("run nibux engine setup again")?;
    let python = python_of(&neurobrix).ok_or_else(|| {
        format!("the Python that {} belongs to was found neither next to it nor in its first line: run {PIP_LINE} with \
                 that Python, then neurobrix setup", neurobrix.display())
    })?;
    let upgrade: Vec<String> = UPGRADE.iter().map(|a| a.to_string()).collect();
    let installed = launched(&python, &upgrade, python.parent(), "pip install", SAID_BY,
                             "it installs the latest NeuroBrix into the Python environment neurobrix belongs to");
    if installed != 0 {
        println!("{SAID_BY}: the latest NeuroBrix could not be installed: neurobrix setup was not run");
        return Ok(installed);
    }
    let args: Vec<String> = std::iter::once("setup".to_string()).chain(passed.iter().cloned()).collect();
    Ok(run(&neurobrix, &args, SAID_BY, "it installs into the Python environment it belongs to"))
}

/// `neurobrix` run with `args` outside the sandbox, with the person's rights and standard streams, said first as the
/// exact command (`said_by` names the nibux command, `what_it_does` why it runs outside); its exit code, said last.
pub(crate) fn run(neurobrix: &Path, args: &[String], said_by: &str, what_it_does: &str) -> u8 {
    let name = format!("neurobrix {}", args.first().map_or("", String::as_str));
    launched(neurobrix, args, None, &name, said_by, what_it_does)
}

/// `program` run with `args` (from the folder `from` when given) as `run` says it: the command first, its output as it
/// comes, `name` and its exit code last.
fn launched(program: &Path, args: &[String], from: Option<&Path>, name: &str, said_by: &str, what_it_does: &str) -> u8 {
    let command = crate::command_line::shown(program, args);
    println!("{said_by}: running {command}, outside the sandbox, with your rights: {what_it_does}");
    let _ = std::io::stdout().flush();
    let mut started = std::process::Command::new(program);
    if let Some(folder) = from {
        started.current_dir(folder);
    }
    let status = match started.args(args).status() {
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
    fn an_intel_mac_is_refused_by_name_and_apple_silicon_and_other_systems_go_on() {
        let intel = no_local_engine("macos", Some(false)).expect("an Intel Mac has no local engine");
        for words in ["Apple Silicon", "Intel", "--base-url", "OpenAI-compatible"] {
            assert!(intel.contains(words), "{words}: {intel}");
        }
        assert_eq!(no_local_engine("macos", Some(true)), None, "Apple Silicon, even under Rosetta");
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

    #[cfg(unix)]
    #[test]
    fn a_file_that_cannot_be_run_is_not_taken() {
        let dir = folder("plain");
        std::fs::write(dir.join("neurobrix"), "").unwrap();
        assert_eq!(in_folder(&dir), None);
    }
}
