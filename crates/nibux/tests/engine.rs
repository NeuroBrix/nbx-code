//! `nibux engine setup`: NeuroBrix's own `neurobrix setup` run and reported (the command, its output, its exit code),
//! the one installed next to nibux before the one on PATH. A fake `neurobrix` stands for it: a POSIX sh script on
//! Unix, a `.cmd` on Windows. Each run has the test's own `~/.nibux` (`common`).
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

/// `nibux engine setup` from the copy `exe`, with `path` as the only folder of PATH.
fn setup(dir: &Path, exe: &Path) -> Output {
    let mut command: Command = common::nibux_exe_at_home(exe, &dir.join("project"), &dir.join("user-nibux"));
    command.env("PATH", dir.join("path")).args(["engine", "setup"]).output().unwrap()
}

fn said(out: &Output) -> String {
    format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr))
}

#[test]
fn engine_setup_runs_the_neurobrix_installed_next_to_nibux_first_and_exits_with_its_code() {
    if !common::test_home("engine_setup_runs_the_neurobrix_installed_next_to_nibux_first_and_exits_with_its_code") { return; }
    let dir = project("next");
    let exe = copied(&dir);
    let next = fake_neurobrix(&dir.join("bin"), "neurobrix next to nibux", 3);
    fake_neurobrix(&dir.join("path"), "neurobrix on PATH", 0);
    let out = setup(&dir, &exe);
    let shown = said(&out);
    assert_eq!(out.status.code(), Some(3), "neurobrix's own exit code: {shown}");
    let stdout = String::from_utf8_lossy(&out.stdout);
    let first = stdout.lines().next().unwrap_or_default();
    assert!(first.contains(&next.display().to_string()) && first.contains("setup") && first.contains("outside the sandbox"),
            "the first line says the command and that it runs outside the sandbox: {shown}");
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
    let out = setup(&dir, &exe);
    let shown = said(&out);
    assert_eq!(out.status.code(), Some(0), "{shown}");
    assert!(shown.contains(&on_path.display().to_string()), "the command run is named: {shown}");
    assert!(shown.contains("neurobrix on PATH: setup") && shown.contains("exited with code 0"), "{shown}");
}

#[test]
fn engine_setup_without_neurobrix_is_refused_by_name_with_the_pip_line() {
    if !common::test_home("engine_setup_without_neurobrix_is_refused_by_name_with_the_pip_line") { return; }
    let dir = project("none");
    let exe = copied(&dir);
    let out = setup(&dir, &exe);
    let shown = said(&out);
    assert_eq!(out.status.code(), Some(64), "{shown}");
    assert!(shown.contains("neurobrix") && shown.contains(r#"pip install "neurobrix>=0.7.6""#), "{shown}");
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
    let passed = ["--torch", "cu128", "two words", "-v", "--", "--model"];
    let mut command = common::nibux_exe_at_home(&exe, &dir.join("project"), &dir.join("user-nibux"));
    let out = command.env("PATH", dir.join("path")).args(["engine", "setup", "--"]).args(passed).output().unwrap();
    let shown = said(&out);
    assert_eq!(out.status.code(), Some(0), "{shown}");
    let got = fs::read_to_string(&record).unwrap_or_else(|e| panic!("neurobrix was not run ({e}): {shown}"));
    #[cfg(unix)]
    assert_eq!(got.lines().collect::<Vec<_>>(), [&["setup"][..], &passed].concat(), "{shown}");
    #[cfg(windows)]
    assert_eq!(got.trim_end(), r#"setup --torch cu128 "two words" -v -- --model"#, "{shown}");
    let first = String::from_utf8_lossy(&out.stdout).lines().next().unwrap_or_default().to_string();
    let program = next.display().to_string();
    #[cfg(unix)]
    let exact = format!("{program} setup --torch cu128 'two words' -v -- --model");
    #[cfg(windows)]
    let exact = format!("{program} setup --torch cu128 \"two words\" -v -- --model");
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
    for words in [&["engine", "setup", "--torch", "cu128"][..], &["engine", "setup", "-v"], &["engine", "--", "setup"],
                  &["engine", "setup", "extra", "--", "-v"], &["whoami", "--", "x"]] {
        let mut command = common::nibux_exe_at_home(&exe, &dir.join("project"), &dir.join("user-nibux"));
        let out = command.args(words).output().unwrap();
        assert_eq!(out.status.code(), Some(64), "{words:?}: {}", said(&out));
        assert!(!said(&out).contains("never run"), "{words:?}: {}", said(&out));
    }
    let mut command = common::nibux_exe_at_home(&exe, &dir.join("project"), &dir.join("user-nibux"));
    let out = command.args(["engine", "setup", "--torch", "cu128"]).output().unwrap();
    assert!(said(&out).contains("nibux engine setup -- --torch"), "where a neurobrix flag goes is said: {}", said(&out));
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
