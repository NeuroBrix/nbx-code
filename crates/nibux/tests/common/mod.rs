//! What the binary's tests share: a test's own `~/.nibux` (review finding M13-4). nibux reads the home from the user
//! database, never from a variable a test could set, so a test folder is bound over the person's `~/.nibux` with
//! bubblewrap: the person's real files (`trusted.json`, `mcp.json`, `hooks.json`) are never read or written.
#![allow(dead_code)]                                                    // each test file uses part of it
use std::path::{Path, PathBuf};
use std::process::Command;

#[path = "../../../../testing/skip.rs"]
mod skip;
pub use skip::skipped;

const BWRAP: &str = "/usr/bin/bwrap";

/// Whether a test's `~/.nibux` can be bound here; when not, the test is said skipped by name.
pub fn bubblewrap(test: &str) -> bool {
    let present = Path::new(BWRAP).exists();
    if !present {
        skipped(test, "bubblewrap", "the test's ~/.nibux is bound by bubblewrap, absent here");
    }
    present
}

/// The person's home, as the shell names it.
fn home() -> PathBuf {
    let out = Command::new("/bin/sh").arg("-c").arg("echo ~").output().unwrap();
    PathBuf::from(String::from_utf8(out.stdout).unwrap().trim())
}

/// `nibux` started in `project` with `user` (a test folder) bound over the person's `~/.nibux`; arguments follow.
pub fn nibux_at_home(project: &Path, user: &Path) -> Command {
    let nibux = home().join(".nibux");
    std::fs::create_dir_all(&nibux).unwrap();                            // the mount point
    std::fs::create_dir_all(user).unwrap();
    let mut command = Command::new(BWRAP);
    command.args(["--dev-bind", "/", "/", "--bind"]).arg(user).arg(&nibux)
        .arg("--chdir").arg(project).arg(env!("CARGO_BIN_EXE_nibux"));
    command
}
