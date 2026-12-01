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
