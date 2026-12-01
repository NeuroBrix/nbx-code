//! A `.git` or `.nibux` that is a link to nothing yet (review finding B9-1, open point 1). The sandbox lays these
//! read-only only where they exist; a link to a missing target does not, so a confined command could create the target
//! (inside the writable project) and plant a git hook that the person's own git then runs. At the project level such a
//! link is refused by name, for a one-shot command and for a long-lived program alike.
#![cfg(any(target_os = "macos", target_os = "linux"))]
use nibux_sandbox::{run, start, Level, Network, Policy};
use std::fs;
use std::os::unix::fs::symlink;
use std::path::PathBuf;
use std::time::Duration;

/// A scratch project whose `name` (`.git` or `.nibux`) is a link to `<project>/target`, which does not exist; the home.
fn world(test: &str, name: &str) -> (PathBuf, PathBuf) {
    let root = std::env::temp_dir().join(format!("nibux-dangling-{test}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let (project, home) = (root.join("project"), root.join("home"));
    fs::create_dir_all(&project).unwrap();
    fs::create_dir_all(&home).unwrap();
    let project = project.canonicalize().unwrap();
    symlink(project.join("target"), project.join(name)).unwrap();
    (project, home.canonicalize().unwrap())
}

const PLANT: &str = "mkdir -p target/hooks && echo planted > target/hooks/pre-commit";

fn env() -> Vec<(String, String)> {
    vec![("PATH".to_string(), "/usr/bin:/bin".to_string())]
}

#[test]
fn control_without_the_sandbox_a_dangling_git_link_becomes_a_live_hooks_folder() {
    let (project, _) = world("control", ".git");
    let ok = std::process::Command::new("/bin/sh").arg("-c").arg(PLANT).current_dir(&project).status().unwrap();
    assert!(ok.success() && project.join(".git/hooks/pre-commit").exists(), "RED control: the escape must be real");
}

#[test]
fn a_dangling_read_only_link_refuses_a_command_by_name_and_nothing_is_planted() {
    for name in [".git", ".nibux"] {
        let (project, home) = world(&format!("run{name}"), name);
        let policy = Policy::new(&project, &home, Level::Project, Network::Isolated);
        let refused = run(PLANT, &policy, &env(), Duration::from_secs(30)).err().map(|e| e.to_string());
        assert!(!project.join("target").exists(), "{name}: the command ran and created the link's target");
        let why = refused.unwrap_or_default();
        assert!(why.contains(name) && why.contains("link"), "{name}: refused by name: {why}");
    }
}

#[test]
fn a_dangling_read_only_link_refuses_a_long_lived_program_by_name() {
    let (project, home) = world("start", ".git");
    let policy = Policy::new(&project, &home, Level::Project, Network::Isolated);
    let argv = ["/bin/sh".to_string(), "-c".to_string(), PLANT.to_string()];
    let refused = start(&argv, &policy, &env()).err().map(|e| e.to_string());
    std::thread::sleep(Duration::from_millis(300));
    assert!(!project.join("target").exists(), "the program ran and created the link's target");
    assert!(refused.unwrap_or_default().contains(".git"), "refused by name");
}

#[test]
fn control_a_read_only_level_command_still_runs_with_such_a_link() {
    let (project, home) = world("readonly", ".git");
    let policy = Policy::new(&project, &home, Level::ReadOnly, Network::Isolated);
    let out = run("echo fine", &policy, &env(), Duration::from_secs(30)).expect("the read-only level writes nothing in the project");
    assert!(out.output.contains("fine"), "{}", out.output);
}
