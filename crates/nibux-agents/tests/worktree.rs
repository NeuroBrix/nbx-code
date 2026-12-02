//! Where nibux makes a worktree (design page §30): a folder of its own that no other user made or can guess.
use nibux_agents::Place;
use nibux_memory::Isolation;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

mod common;
use common::{for_sh, plain, sh};

fn git(dir: &Path, args: &[&str]) {
    let out = Command::new("git").args(["-c", "user.name=t", "-c", "user.email=t@t", "-C"]).arg(dir).args(args).output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
}

fn temp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("nibux-agents-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    plain(&dir.canonicalize().unwrap())
}

/// A repository with one commit.
fn repository(name: &str) -> PathBuf {
    let p = temp(name);
    git(&p, &["init", "-q"]);
    fs::write(p.join("notes.txt"), "alpha\n").unwrap();
    git(&p, &["add", "."]);
    git(&p, &["commit", "-q", "-m", "first"]);
    p
}

/// Unix: mode 0700 and this user's.
#[cfg(unix)]
fn assert_private(path: &Path, project: &Path) {
    use std::os::unix::fs::{MetadataExt, PermissionsExt};
    let meta = fs::symlink_metadata(path).unwrap();
    assert_eq!(meta.permissions().mode() & 0o777, 0o700, "{} is not private", path.display());
    assert_eq!(meta.uid(), fs::metadata(project).unwrap().uid(), "{} is not this user's", path.display());
}

/// Windows: in the person's own temporary folder (`%TEMP%`, closed to other users by its profile's rights).
#[cfg(windows)]
fn assert_private(path: &Path, _project: &Path) {
    let temp = plain(&std::env::temp_dir().canonicalize().unwrap());
    assert!(plain(&path.canonicalize().unwrap()).starts_with(&temp), "{} is not in {}", path.display(), temp.display());
}

#[test]
fn each_worktree_is_a_private_folder_of_its_own_whose_name_cannot_be_guessed() {
    let p = repository("wt-private");
    let label = format!("test-private-{}", std::process::id());
    let first = Place::make(Isolation::Worktree, &p, &label).expect("the first worktree");
    let second = Place::make(Isolation::Worktree, &p, &label).expect("the same label again: a folder of its own");
    let (a, b) = (first.worktree().unwrap().to_path_buf(), second.worktree().unwrap().to_path_buf());
    assert_ne!(a, b, "two worktrees of one label share a folder");
    for path in [&a, &b] {
        assert!(fs::symlink_metadata(path).unwrap().is_dir(), "{}", path.display());
        assert_private(path, &p);
        assert!(path.file_name().unwrap().to_string_lossy().contains(&label), "the label still names it: {}", path.display());
        assert!(!path.to_string_lossy().starts_with(r"\\?\"), "named as the person names it: {}", path.display());
        assert_eq!(fs::read_to_string(path.join("notes.txt")).unwrap(), "alpha\n");
    }
    for place in [first, second] {
        let said = place.close();
        assert!(said.contains("[worktree removed: "), "{said}");
    }
    assert!(!a.exists() && !b.exists(), "an unchanged worktree is removed, its folder with it");
}

/// A repository whose own hooks write `marker` when git runs them. A child shell writes them: an executable written
/// by this process could be held open by another test's fork, and its exec then fails (ETXTBSY).
fn hooked(name: &str, marker: &Path) -> PathBuf {
    let p = repository(name);
    for hook in ["post-checkout", "reference-transaction"] {
        let script = format!("printf '#!/bin/sh\\necho {hook} >> %s\\n' \"$1\" > \"$2\" && chmod 755 \"$2\"");
        let ok = Command::new(sh()).args(["-c", &script, "sh"]).arg(for_sh(marker).trim_matches('\'')).arg(p.join(".git/hooks").join(hook))
            .status().unwrap();
        assert!(ok.success());
    }
    p
}

#[test]
fn making_and_removing_a_worktree_runs_none_of_the_repositorys_hooks() {
    let marker = temp("wt-hook-marker").join("MARKER");
    let p = hooked("wt-hook", &marker);
    let place = Place::make(Isolation::Worktree, &p, &format!("test-hook-{}", std::process::id())).expect("the worktree");
    let said = place.close();
    assert!(said.contains("[worktree removed: "), "{said}");
    assert!(!marker.exists(), "nibux's git ran a hook: {}", fs::read_to_string(&marker).unwrap_or_default());
    // RED control: the same `git worktree add` without nibux's hardening runs the repository's hooks.
    let plain = temp("wt-hook-plain").join("wt");
    git(&p, &["worktree", "add", "--detach", plain.to_str().unwrap(), "HEAD"]);
    let ran = fs::read_to_string(&marker).unwrap_or_default();
    assert!(ran.contains("post-checkout"), "control: a plain git worktree add should run post-checkout ({ran:?})");
    git(&p, &["worktree", "remove", "--force", plain.to_str().unwrap()]);
}
