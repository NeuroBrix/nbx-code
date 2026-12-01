//! Review finding B14-1: nibux's own git (unconfined) gets no `GIT_*` variable of nibux's environment. Its own binary: the test
//! sets process-wide variables.
use nibux_agents::Place;
use nibux_memory::Isolation;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

mod common;
use common::{for_sh, plain};

const INHERITED: [(&str, &str); 3] = [("GIT_CONFIG_COUNT", "1"), ("GIT_CONFIG_KEY_0", "filter.x.clean"), ("GIT_CONFIG_VALUE_0", "")];

fn git(dir: &Path, args: &[&str]) {
    let mut c = Command::new("git");
    for (name, _) in INHERITED.iter().chain(&[("GIT_DIR", "")]) {
        c.env_remove(name);
    }
    let ok = c.args(["-c", "user.name=t", "-c", "user.email=t@t", "-C"]).arg(dir).args(args).output().unwrap();
    assert!(ok.status.success(), "{}", String::from_utf8_lossy(&ok.stderr));
}

fn temp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("nibux-agents-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    plain(&dir.canonicalize().unwrap())
}

#[test]
fn an_inherited_git_dir_or_config_variable_does_not_reach_nibuxs_git() {
    let p = temp("wt-env");
    git(&p, &["init", "-q"]);
    fs::write(p.join(".gitattributes"), "* filter=x\n").unwrap();
    fs::write(p.join("notes.txt"), "alpha\n").unwrap();
    git(&p, &["add", "."]);
    git(&p, &["commit", "-q", "-m", "first"]);
    let marker = temp("wt-env-marker").join("MARKER");
    std::env::set_var("GIT_DIR", temp("wt-env-elsewhere"));
    for (name, value) in INHERITED {
        std::env::set_var(name, if value.is_empty() { format!("touch {}; cat", for_sh(&marker)) } else { value.to_string() });
    }
    let place = Place::make(Isolation::Worktree, &p, &format!("test-env-{}", std::process::id())).expect("GIT_DIR ignored");
    let wt = place.worktree().unwrap().to_path_buf();
    let _ = fs::remove_file(&marker);
    fs::write(wt.join("notes.txt"), "gamma\n").unwrap();     // same size: git must hash it, through the filter
    let said = place.close();
    assert!(!marker.exists(), "an inherited GIT_CONFIG_* reached nibux's git: {said}");
    assert!(said.contains("worktree kept") && said.contains("notes.txt"), "{said}");
    // RED control: a git that inherits the variables runs the filter.
    let plain = Command::new("git").env_remove("GIT_DIR").arg("-C").arg(&wt).args(["status", "--porcelain"]).output().unwrap();
    assert!(marker.exists(), "control: an inheriting git should run the filter ({plain:?})");
    std::env::remove_var("GIT_DIR");
    git(&p, &["worktree", "remove", "--force", wt.to_str().unwrap()]);
}
