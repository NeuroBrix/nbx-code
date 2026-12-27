//! `nibux engine setup`: the latest NeuroBrix installed with the Python next to `neurobrix` (`-m pip install --upgrade
//! --upgrade-strategy eager neurobrix`), then NeuroBrix's own `neurobrix setup` run and reported (the command, its output, its exit code), the
//! one installed next to nibux before the one on PATH. A fake `neurobrix` stands for it: a POSIX sh script on Unix, a
//! `.cmd` on Windows; a fake Python beside it: a sh script on Unix, on Windows a `python.exe` compiled once by `rustc`
//! (pip's environment has a real `.exe` there, and a `.cmd` cannot stand in for one). Each run has the test's own `~/.nibux` (`common`).
mod common;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn project(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("nibux-engine-bin-{}-{}", name, std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    for sub in ["project", "bin", "path", "user-nibux"] {
        fs::create_dir_all(dir.join(sub)).unwrap();
    }
    common::real(&dir)
}

/// A copy of the binary in `dir/bin`, as pip installs it in an environment's scripts folder.
fn copied(dir: &Path) -> PathBuf {
    let exe = dir.join("bin").join(format!("nibux{}", std::env::consts::EXE_SUFFIX));
    fs::copy(env!("CARGO_BIN_EXE_nibux"), &exe).unwrap();
    exe
}

/// A fake `neurobrix` in `folder`: it says `said` and its arguments, then exits with `code`.
#[cfg(unix)]
fn fake_neurobrix(folder: &Path, said: &str, code: u8) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let script = folder.join("neurobrix");
    fs::write(&script, format!("#!/bin/sh\necho \"{said}: $*\"\nexit {code}\n")).unwrap();
    fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
    script
}

#[cfg(windows)]
fn fake_neurobrix(folder: &Path, said: &str, code: u8) -> PathBuf {
    let script = folder.join("neurobrix.cmd");
    fs::write(&script, format!("@echo {said}: %*\r\n@exit /b {code}\r\n")).unwrap();
    script
}

/// A fake Python in `folder`: it says `python:`, its arguments and the folder it was started from, then exits `code`.
#[cfg(unix)]
fn fake_python(folder: &Path, code: u8) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let script = folder.join("python3");
    fs::write(&script, format!("#!/bin/sh\necho \"python: $* (from $(pwd -P))\"\necho \"find-links: $PIP_FIND_LINKS\"\nexit {code}\n")).unwrap();
    fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
    script
}

#[cfg(windows)]
fn fake_python(folder: &Path, code: u8) -> PathBuf {
    // The tests run in parallel threads: one builds each fake at a time (the linker cannot write a file another
    // thread is writing or running), to a name of its own, moved into place once whole.
    static BUILDING: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _one_at_a_time = BUILDING.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let built = std::env::temp_dir().join(format!("nibux-fake-python-{}-{code}.exe", std::process::id()));
    if !built.exists() {
        let source = built.with_extension("rs");
        fs::write(&source, format!("fn main() {{ let args: Vec<String> = std::env::args().skip(1).collect(); \
            println!(\"python: {{}} (from {{}})\", args.join(\" \"), std::env::current_dir().unwrap().display()); \
            println!(\"find-links: {{}}\", std::env::var(\"PIP_FIND_LINKS\").unwrap_or_default()); \
            std::process::exit({code}) }}")).unwrap();
        let rustc = std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into());
        let partial = built.with_extension("partial.exe");
        let out = Command::new(rustc).arg(&source).arg("-o").arg(&partial).output().unwrap();
        assert!(out.status.success(), "the fake python.exe: {}", String::from_utf8_lossy(&out.stderr));
        fs::rename(&partial, &built).unwrap();
    }
    let exe = folder.join("python.exe");
    fs::copy(&built, &exe).unwrap();
    exe
}

/// `nibux engine setup` from the copy `exe`, with `path` as the only folder of PATH.
fn setup(dir: &Path, exe: &Path) -> Output {
    let mut command: Command = common::nibux_exe_at_home(exe, &dir.join("project"), &dir.join("user-nibux"));
    command.env("PATH", dir.join("path")).args(["engine", "setup"]).output().unwrap()
}

fn said(out: &Output) -> String {
    format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr))
}

/// The line of standard output that says `program` is being run.
fn running(out: &Output, program: &Path) -> String {
    let wanted = format!("running {}", program.display());
    String::from_utf8_lossy(&out.stdout).lines().find(|l| l.contains(&wanted)).unwrap_or_default().to_string()
}

#[test]
fn engine_setup_runs_the_neurobrix_installed_next_to_nibux_first_and_exits_with_its_code() {
    if !common::test_home("engine_setup_runs_the_neurobrix_installed_next_to_nibux_first_and_exits_with_its_code") { return; }
    let dir = project("next");
    let exe = copied(&dir);
    let next = fake_neurobrix(&dir.join("bin"), "neurobrix next to nibux", 3);
    let python = fake_python(&dir.join("bin"), 0);
    fake_neurobrix(&dir.join("path"), "neurobrix on PATH", 0);
    let out = setup(&dir, &exe);
    let shown = said(&out);
    assert_eq!(out.status.code(), Some(3), "neurobrix's own exit code: {shown}");
    let stdout = String::from_utf8_lossy(&out.stdout);
    let first = stdout.lines().next().unwrap_or_default();
    assert!(first.contains(&format!("running {} -m pip install --upgrade --upgrade-strategy eager neurobrix, outside the sandbox",
                                    python.display())), "the first line is the latest engine's install, said exactly: {shown}");
    let bin = fs::canonicalize(dir.join("bin")).unwrap();
    let pip_ran = shown.lines().find(|l| l.starts_with("python: ")).unwrap_or_default();
    assert!(pip_ran.starts_with("python: -m pip install --upgrade --upgrade-strategy eager neurobrix (from "),
            "the engine, its libraries brought by its own requirements: {shown}");
    assert!(pip_ran.contains(&bin.display().to_string().trim_start_matches(r"\\?\").to_string()),
            "pip runs from the Python's own folder, never the project's: {shown}");
    assert!(shown.find("python: -m pip") < shown.find("neurobrix next to nibux: setup"), "pip first, then setup: {shown}");
    let line = running(&out, &next);
    assert!(line.contains("setup") && line.contains("outside the sandbox"), "the setup line says the command: {shown}");
    assert!(shown.contains("neurobrix next to nibux: setup"), "its output passed through: {shown}");
    assert!(!shown.contains("neurobrix on PATH"), "the one next to nibux comes first: {shown}");
    assert!(stdout.trim_end().lines().last().unwrap_or_default().contains("exited with code 3"), "{shown}");
}

#[test]
fn engine_setup_runs_the_neurobrix_on_path_when_none_is_next_to_nibux() {
    if !common::test_home("engine_setup_runs_the_neurobrix_on_path_when_none_is_next_to_nibux") { return; }
    let dir = project("path");
    let exe = copied(&dir);
    let on_path = fake_neurobrix(&dir.join("path"), "neurobrix on PATH", 0);
    let python = fake_python(&dir.join("path"), 0);
    let out = setup(&dir, &exe);
    let shown = said(&out);
    assert_eq!(out.status.code(), Some(0), "{shown}");
    assert!(shown.contains(&on_path.display().to_string()), "the command run is named: {shown}");
    assert!(shown.contains("neurobrix on PATH: setup") && shown.contains("exited with code 0"), "{shown}");
    assert!(!running(&out, &python).is_empty(), "the Python beside the neurobrix on PATH installs the latest: {shown}");
}

/// pip's own settings reach it unchanged: a release candidate is installed from a folder with `PIP_FIND_LINKS` (and
/// `PIP_PRE`), the default being the latest on PyPI.
#[test]
fn engine_setup_leaves_pips_own_settings_to_pip_so_a_release_candidate_installs_from_a_folder() {
    if !common::test_home("engine_setup_leaves_pips_own_settings_to_pip_so_a_release_candidate_installs_from_a_folder") { return; }
    let dir = project("find-links");
    let exe = copied(&dir);
    fake_neurobrix(&dir.join("bin"), "neurobrix", 0);
    fake_python(&dir.join("bin"), 0);
    let mut command: Command = common::nibux_exe_at_home(&exe, &dir.join("project"), &dir.join("user-nibux"));
    let out = command.env("PATH", dir.join("path")).env("PIP_FIND_LINKS", "/srv/rc").args(["engine", "setup"]).output().unwrap();
    assert!(said(&out).contains("find-links: /srv/rc"), "{}", said(&out));
}

#[test]
fn engine_setup_stops_when_the_latest_engine_cannot_be_installed_and_says_so() {
    if !common::test_home("engine_setup_stops_when_the_latest_engine_cannot_be_installed_and_says_so") { return; }
    let dir = project("pip-fails");
    let exe = copied(&dir);
    fake_neurobrix(&dir.join("bin"), "never run", 0);
    fake_python(&dir.join("bin"), 7);
    let out = setup(&dir, &exe);
    let shown = said(&out);
    assert_eq!(out.status.code(), Some(7), "pip's own exit code: {shown}");
    assert!(!shown.contains("never run"), "an older engine is not set up in silence: {shown}");
    assert!(shown.contains("could not be installed") && shown.contains("neurobrix setup was not run"), "{shown}");
}

#[test]
fn engine_setup_without_the_engines_python_is_refused_by_name_with_the_pip_line() {
    if !common::test_home("engine_setup_without_the_engines_python_is_refused_by_name_with_the_pip_line") { return; }
    let dir = project("no-python");
    let exe = copied(&dir);
    fake_neurobrix(&dir.join("bin"), "never run", 0);
    let out = setup(&dir, &exe);
    let shown = said(&out);
    assert_eq!(out.status.code(), Some(64), "{shown}");
    assert!(shown.contains("python -m pip install --upgrade --upgrade-strategy eager neurobrix") && !shown.contains("never run"), "{shown}");
}

#[test]
fn engine_setup_without_neurobrix_is_refused_by_name_with_the_pip_line() {
    if !common::test_home("engine_setup_without_neurobrix_is_refused_by_name_with_the_pip_line") { return; }
    let dir = project("none");
    let exe = copied(&dir);
    let out = setup(&dir, &exe);
    let shown = said(&out);
    assert_eq!(out.status.code(), Some(64), "{shown}");
    assert!(shown.contains("neurobrix") && shown.contains("python -m pip install --upgrade --upgrade-strategy eager neurobrix"), "{shown}");
    assert!(shown.contains(&dir.join("bin").display().to_string()), "where it looked is said: {shown}");
}

/// A fake `neurobrix` in `folder` that writes each argument it was given on a line of `record`, then exits 0. On
/// Windows a `.cmd` sees its command line whole (`%*`): the line is written as cmd.exe received it.
#[cfg(unix)]
fn recording_neurobrix(folder: &Path, record: &Path) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let script = folder.join("neurobrix");
    fs::write(&script, format!("#!/bin/sh\nfor a in \"$@\"; do printf '%s\\n' \"$a\"; done > '{}'\nexit 0\n", record.display())).unwrap();
    fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
    script
}

#[cfg(windows)]
fn recording_neurobrix(folder: &Path, record: &Path) -> PathBuf {
    let script = folder.join("neurobrix.cmd");
    fs::write(&script, format!("@> \"{}\" echo %*\r\n@exit /b 0\r\n", record.display())).unwrap();
    script
}

/// Everything after `--` reaches `neurobrix setup` as it was typed: one argument per word given, a space inside one
/// kept, one starting with `-` passed (never read as nibux's). The first line is the exact command, each argument
/// quoted when it needs to be.
#[test]
fn engine_setup_passes_everything_after_the_double_dash_to_neurobrix_setup_unchanged_and_shows_the_exact_command() {
    if !common::test_home("engine_setup_passes_everything_after_the_double_dash_to_neurobrix_setup_unchanged_and_shows_the_exact_command") { return; }
    let dir = project("passed");
    let exe = copied(&dir);
    let record = dir.join("argv.txt");
    let next = recording_neurobrix(&dir.join("bin"), &record);
    fake_python(&dir.join("bin"), 0);
    let passed = ["--branch", "pytorch", "two words", "-v", "--", "--model"];
    let mut command = common::nibux_exe_at_home(&exe, &dir.join("project"), &dir.join("user-nibux"));
    let out = command.env("PATH", dir.join("path")).args(["engine", "setup", "--"]).args(passed).output().unwrap();
    let shown = said(&out);
    assert_eq!(out.status.code(), Some(0), "{shown}");
    let got = fs::read_to_string(&record).unwrap_or_else(|e| panic!("neurobrix was not run ({e}): {shown}"));
    #[cfg(unix)]
    assert_eq!(got.lines().collect::<Vec<_>>(), [&["setup"][..], &passed].concat(), "{shown}");
    #[cfg(windows)]
    assert_eq!(got.trim_end(), r#"setup --branch pytorch "two words" -v -- --model"#, "{shown}");
    let first = running(&out, &next);
    let program = next.display().to_string();
    #[cfg(unix)]
    let exact = format!("{program} setup --branch pytorch 'two words' -v -- --model");
    #[cfg(windows)]
    let exact = format!("{program} setup --branch pytorch \"two words\" -v -- --model");
    assert!(first.contains(&format!("running {exact}, outside the sandbox")), "the first line is the exact command: {first}");
}

/// Before `--`, only nibux's own words: `setup` and no option (engine setup takes none); a flag meant for neurobrix
/// given there is refused by name, with where it goes. No other command takes `--`.
#[test]
fn engine_setup_refuses_a_neurobrix_flag_given_before_the_double_dash() {
    if !common::test_home("engine_setup_refuses_a_neurobrix_flag_given_before_the_double_dash") { return; }
    let dir = project("before");
    let exe = copied(&dir);
    fake_neurobrix(&dir.join("bin"), "never run", 0);
    for words in [&["engine", "setup", "--branch", "pytorch"][..], &["engine", "setup", "-v"], &["engine", "--", "setup"],
                  &["engine", "setup", "extra", "--", "-v"], &["whoami", "--", "x"]] {
        let mut command = common::nibux_exe_at_home(&exe, &dir.join("project"), &dir.join("user-nibux"));
        let out = command.args(words).output().unwrap();
        assert_eq!(out.status.code(), Some(64), "{words:?}: {}", said(&out));
        assert!(!said(&out).contains("never run"), "{words:?}: {}", said(&out));
    }
    let mut command = common::nibux_exe_at_home(&exe, &dir.join("project"), &dir.join("user-nibux"));
    let out = command.args(["engine", "setup", "--branch", "pytorch"]).output().unwrap();
    assert!(said(&out).contains("nibux engine setup -- --branch"), "where a neurobrix flag goes is said: {}", said(&out));
}

#[test]
fn engine_takes_setup_and_nothing_else() {
    if !common::test_home("engine_takes_setup_and_nothing_else") { return; }
    let dir = project("words");
    let exe = copied(&dir);
    fake_neurobrix(&dir.join("bin"), "never run", 0);
    for words in [&["engine"][..], &["engine", "install"], &["engine", "setup", "--model", "m"], &["engine", "setup", "more"]] {
        let mut command = common::nibux_exe_at_home(&exe, &dir.join("project"), &dir.join("user-nibux"));
        let out = command.args(words).output().unwrap();
        assert_eq!(out.status.code(), Some(64), "{words:?}: {}", said(&out));
        assert!(!said(&out).contains("never run"), "{words:?}: {}", said(&out));
    }
}

/// No `neurobrix` anywhere yet: the Python next to nibux installs it, then the one it installed is set up.
#[cfg(unix)]
#[test]
fn engine_setup_with_no_engine_yet_installs_it_with_the_python_next_to_nibux_then_sets_it_up() {
    if !common::test_home("engine_setup_with_no_engine_yet_installs_it_with_the_python_next_to_nibux_then_sets_it_up") { return; }
    use std::os::unix::fs::PermissionsExt;
    let dir = project("first");
    let exe = copied(&dir);
    let python = dir.join("bin").join("python3");
    let put = |body: &str| {
        fs::write(&python, format!("#!/bin/sh\necho \"python: $*\"\n{body}")).unwrap();
        fs::set_permissions(&python, fs::Permissions::from_mode(0o755)).unwrap();
    };
    put("printf '#!/bin/sh\\necho \"installed: $*\"\\n' > neurobrix\n/bin/chmod 755 neurobrix\n");
    let out = setup(&dir, &exe);
    let shown = said(&out);
    assert_eq!(out.status.code(), Some(0), "{shown}");
    assert!(shown.contains("the Python environment nibux is installed in"), "{shown}");
    assert!(shown.find("python: -m pip install").is_some_and(|pip| Some(pip) < shown.find("installed: ")), "pip first, then setup: {shown}");
    assert!(!running(&out, &dir.join("bin").join("neurobrix")).is_empty(), "{shown}");
    fs::remove_file(dir.join("bin").join("neurobrix")).unwrap();
    put("");
    let out = setup(&dir, &exe);
    assert_eq!(out.status.code(), Some(4), "pip left no neurobrix: {}", said(&out));
    assert!(said(&out).contains("neither next to nibux nor on PATH"), "{}", said(&out));
}

/// The engine may set up another environment than its own: the `neurobrix` its last line names is said and kept; a
/// failed setup keeps nothing, and a later one that names none forgets it.
#[test]
fn engine_setup_keeps_the_engine_path_setup_names_and_forgets_it_when_a_later_one_names_none() {
    if !common::test_home("engine_setup_keeps_the_engine_path_setup_names_and_forgets_it_when_a_later_one_names_none") { return; }
    let dir = project("engine-path");
    let exe = copied(&dir);
    fake_python(&dir.join("bin"), 0);
    fs::create_dir_all(dir.join("other env")).unwrap();
    let other = fake_neurobrix(&dir.join("other env"), "the engine set up", 0);
    let kept = dir.join("user-nibux").join("engine");
    let naming = |path: &Path, code: u8| {
        #[cfg(unix)]
        {
            let script = fake_neurobrix(&dir.join("bin"), "neurobrix", code);
            fs::write(script, format!("#!/bin/sh\necho 'setting up'\necho 'NBX-ENGINE-PATH {}'\nexit {code}\n", path.display())).unwrap();
        }
        #[cfg(windows)]
        fs::write(dir.join("bin").join("neurobrix.cmd"),
                  format!("@echo setting up\r\n@echo NBX-ENGINE-PATH {}\r\n@exit /b {code}\r\n", path.display())).unwrap();
    };
    naming(&other, 5);
    assert_eq!(setup(&dir, &exe).status.code(), Some(5));
    assert!(!kept.exists(), "a setup that failed names no engine");
    naming(&other, 0);
    let out = setup(&dir, &exe);
    let shown = said(&out);
    assert_eq!(out.status.code(), Some(0), "{shown}");
    assert!(shown.contains("setting up") && shown.contains(&format!("the engine now runs from {}", other.display())), "{shown}");
    assert_eq!(fs::read_to_string(&kept).unwrap().trim(), other.display().to_string(), "{shown}");
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.trim_end().lines().last().unwrap_or_default().contains("exited with code 0"), "the exit code last: {shown}");
    naming(&dir.join("nowhere"), 0);
    let out = setup(&dir, &exe);
    assert!(said(&out).contains("cannot be run, and is not kept"), "{}", said(&out));
    assert_eq!(fs::read_to_string(&kept).unwrap().trim(), other.display().to_string(), "the one kept stays");
    fake_neurobrix(&dir.join("bin"), "in place", 0);
    let mut command = common::nibux_exe_at_home(&exe, &dir.join("project"), &dir.join("user-nibux"));
    command.env("PATH", dir.join("path")).args(["engine", "setup", "--", "--plan-only"]).output().unwrap();
    assert!(kept.exists(), "a plan sets nothing up");
    let out = setup(&dir, &exe);
    assert!(said(&out).contains("in place: setup") && !kept.exists(), "the usual engine again: {}", said(&out));
}

/// A setup that names two engines keeps the last one, and reads a last line that has no line end.
#[test]
fn the_last_engine_path_line_wins_and_is_read_without_a_line_end() {
    if !common::test_home("the_last_engine_path_line_wins_and_is_read_without_a_line_end") { return; }
    let dir = project("engine-path-last");
    let exe = copied(&dir);
    fake_python(&dir.join("bin"), 0);
    let [first, last] = ["first env", "last env"].map(|name| {
        fs::create_dir_all(dir.join(name)).unwrap();
        fake_neurobrix(&dir.join(name), name, 0)
    });
    let script = fake_neurobrix(&dir.join("bin"), "neurobrix", 0);
    for ended in [true, false] {
        #[cfg(unix)]
        fs::write(&script, format!("#!/bin/sh\necho 'NBX-ENGINE-PATH {}'\nprintf '%s{}' 'NBX-ENGINE-PATH {}'\n",
                                   first.display(), if ended { "\\n" } else { "" }, last.display())).unwrap();
        #[cfg(windows)]
        fs::write(&script, format!("@echo NBX-ENGINE-PATH {}\r\n{}\r\n@exit /b 0\r\n", first.display(),
                                   if ended { format!("@echo NBX-ENGINE-PATH {}", last.display()) }
                                   else { format!("@<nul set /p \"=NBX-ENGINE-PATH {}\"", last.display()) })).unwrap();
        let _ = fs::remove_file(dir.join("user-nibux").join("engine"));
        let out = setup(&dir, &exe);
        assert_eq!(out.status.code(), Some(0), "{}", said(&out));
        let kept = fs::read_to_string(dir.join("user-nibux").join("engine")).unwrap_or_default();
        assert_eq!(kept.trim(), last.display().to_string(), "line end: {ended}: {}", said(&out));
    }
}
