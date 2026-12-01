//! `--approve edits` (lot L14, design page §36): the file tools write without asking; whatever runs a process asks
//! (in `exec`, nobody answers: refused, the model told). Through the permissions brick, as a mode. The test's own
//! `~/.nibux` (`common`).
#![cfg(any(target_os = "macos", target_os = "linux"))]
mod common;

use common::{header_of, model, says, session_of, verified_with};
use serde_json::{json, Value};
use std::fs;

fn call(id: &str, name: &str, arguments: Value) -> Value {
    json!({"tool_calls": [{"index": 0, "id": id, "type": "function", "function": {"name": name, "arguments": arguments.to_string()}}]})
}

#[test]
fn under_edits_a_file_is_written_without_a_human_and_a_command_is_refused() {
    if !common::bubblewrap("under_edits_a_file_is_written_without_a_human_and_a_command_is_refused") {
        return;
    }
    let p = std::env::temp_dir().join(format!("nibux-edits-bin-{}", std::process::id()));
    let _ = fs::remove_dir_all(&p);
    fs::create_dir_all(&p).unwrap();
    let p = p.canonicalize().unwrap();
    fs::write(p.join("notes.txt"), "alpha\n").unwrap();
    let user = p.with_extension("user-nibux");
    let (url, _) = model(vec![call("c1", "replace", json!({"path": "notes.txt", "old": "alpha", "new": "beta"})),
                              call("c2", "shell", json!({"command": "echo ran > ran.txt"})), says("Done.")]);
    let out = common::nibux_at_home(&p, &user).args(["exec", "Change it.", "--base-url", &url, "--model", "m", "--approve", "edits"]).output().unwrap();
    let said = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    assert_eq!(out.status.code(), Some(0), "{said}");
    assert_eq!(fs::read_to_string(p.join("notes.txt")).unwrap(), "beta\n", "the write ran without a human: {said}");
    assert!(!p.join("ran.txt").exists(), "the command was not run: {said}");
    let decisions: Vec<Value> = String::from_utf8_lossy(&out.stdout).lines().map(|l| serde_json::from_str::<Value>(l).unwrap())
        .filter(|e| e["event"] == "decision").collect();
    assert_eq!((decisions[0]["verdict"].as_str(), decisions[1]["verdict"].as_str()), (Some("allow"), Some("ask")), "{decisions:?}");
    assert!(decisions[0]["rule"].as_str().unwrap().starts_with("mode edits"), "{decisions:?}");
    assert!(decisions[1]["note"].as_str().unwrap().contains("mode edits"), "{decisions:?}");
    let journal = session_of(&out);
    assert_eq!(header_of(&journal)["approve"], "edits");
    assert_eq!(verified_with(common::nibux_at_home(&p, &user), &journal, &["--approve", "edits"]), Ok(()));
    assert!(verified_with(common::nibux_at_home(&p, &user), &journal, &["--approve", "default"]).is_err(), "the decisions differ");
}
