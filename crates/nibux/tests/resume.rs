//! A session continued (lot L14, design page §14): `--continue` (the project's most recent session) and `--resume
//! <journal>` go on ON THE SAME journal, with the settings its header recorded; a model or an effort given on the
//! command line is a switch recorded in each task's event, so `verify` still replays the whole journal. Each run has
//! the test's own `~/.nibux` (`common`).
#![cfg(any(target_os = "macos", target_os = "linux"))]
mod common;

use common::{header_of, model, model_with, says, session_of, verified, verified_with};
use serde_json::{json, Value};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Output, Stdio};

fn project(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("nibux-resume-bin-{}-{}", name, std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    let _ = fs::remove_dir_all(dir.with_extension("user-nibux"));
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("notes.txt"), "alpha\n").unwrap();
    dir.canonicalize().unwrap()
}

fn said(out: &Output) -> String {
    format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr))
}

fn exec(p: &Path, task: &str, more: &[&str]) -> Output {
    common::nibux_in(p).arg("exec").arg(task).args(more).output().unwrap()
}

fn events(journal: &Path) -> Vec<Value> {
    fs::read_to_string(journal).unwrap().lines().map(|l| serde_json::from_str(l).unwrap()).collect()
}

fn users(journal: &Path) -> Vec<Value> {
    events(journal).into_iter().filter(|e| e["kind"] == "user").map(|e| e["data"].clone()).collect()
}

fn shell(id: &str, command: &str) -> Value {
    json!({"tool_calls": [{"index": 0, "id": id, "type": "function",
                           "function": {"name": "shell", "arguments": json!({"command": command}).to_string()}}]})
}

/// qa 1430 B1: a journal may come with the project (a clone, an archive), so its header never widens what the person's
/// own layers give nor changes the server by itself: `--continue` alone is refused by name, key by key, and nothing
/// runs; the same flags given again (the person's confirmation for this run) continue it, on the same journal.
#[test]
fn exec_continue_appends_one_task_to_the_last_session_with_its_recorded_settings_and_it_verifies() {
    if !common::bubblewrap("exec_continue_appends_one_task_to_the_last_session_with_its_recorded_settings_and_it_verifies") {
        return;
    }
    let p = project("continue");
    let (url, bodies) = model(vec![says("First done."), shell("c1", "echo made > made.txt"), says("Second done.")]);
    let first = exec(&p, "First task.", &["--base-url", &url, "--model", "m", "--approve", "free", "--context-tokens", "9000"]);
    assert_eq!(first.status.code(), Some(0), "{}", said(&first));
    let journal = session_of(&first);
    let _ = bodies.recv().unwrap();
    let before = fs::read_to_string(&journal).unwrap();
    let alone = exec(&p, "Second task.", &["--continue"]);
    assert_eq!(alone.status.code(), Some(64), "{}", said(&alone));
    let why = said(&alone);
    assert!(why.contains("--approve free") && why.contains("--base-url") && why.contains(&url), "named, with the way: {why}");
    assert_eq!(fs::read_to_string(&journal).unwrap(), before, "nothing appended");
    assert!(!p.join("made.txt").exists(), "nothing ran");
    let again = exec(&p, "Second task.", &["--continue", "--approve", "free", "--base-url", &url]);
    assert_eq!(again.status.code(), Some(0), "the person's flags confirm the header's: {}", said(&again));
    assert_eq!(session_of(&again), journal, "the same journal, appended");
    assert!(p.join("made.txt").exists(), "the recorded --approve free holds: the call ran without a human");
    let body = bodies.recv().unwrap();
    let asked: Vec<&str> = body["messages"].as_array().unwrap().iter().filter_map(|m| m["content"].as_str()).collect();
    assert!(asked.contains(&"First task.") && asked.contains(&"First done."), "the conversation goes on: {asked:?}");
    assert_eq!(users(&journal).len(), 2);
    assert_eq!(fs::read_dir(p.join(".nibux/sessions")).unwrap().count(), 1, "no new journal");
    assert_eq!(verified_with(common::nibux_in(&p), &journal, &["--approve", "free", "--context-tokens", "9000"]), Ok(()));
}

#[test]
fn a_model_or_an_effort_given_on_resume_is_a_switch_recorded_per_task_and_replayed() {
    if !common::bubblewrap("a_model_or_an_effort_given_on_resume_is_a_switch_recorded_per_task_and_replayed") {
        return;
    }
    let p = project("switch");
    let models = json!({"object": "list", "data": [{"id": "m", "owned_by": "openai"}]});
    let (url, bodies) = model_with(vec![says("One."), says("Two.")], models);
    let first = exec(&p, "One.", &["--base-url", &url, "--model", "m"]);
    let journal = session_of(&first);
    let _ = bodies.recv().unwrap();
    let again = exec(&p, "Two.", &["--resume", journal.to_str().unwrap(), "--base-url", &url, "--model", "bigger", "--effort", "low"]);
    assert_eq!(again.status.code(), Some(0), "{}", said(&again));
    let body = bodies.recv().unwrap();
    assert_eq!((body["model"].as_str(), body["reasoning_effort"].as_str()), (Some("bigger"), Some("low")), "{body}");
    let second = &users(&journal)[1];
    assert_eq!(second["invoked"]["model"], "bigger", "{second}");
    assert_eq!((second["invoked"]["effort"].as_str(), second["invoked"]["effort_param"].as_str()), (Some("low"), Some("reasoning_effort")), "{second}");
    assert_eq!(header_of(&journal)["model"], "m", "the header is never rewritten");
    assert_eq!(verified(common::nibux_in(&p), &journal), Ok(()), "each task replays with its own model and effort");
}

#[test]
fn a_recorded_setting_given_again_on_resume_is_refused_by_name() {
    if !common::bubblewrap("a_recorded_setting_given_again_on_resume_is_refused_by_name") {
        return;
    }
    let p = project("fixed");
    let (url, _bodies) = model(vec![says("One.")]);
    let first = exec(&p, "One.", &["--base-url", &url, "--model", "m"]);
    assert_eq!(first.status.code(), Some(0), "{}", said(&first));
    let out = exec(&p, "Two.", &["--continue", "--level", "read-only"]);
    assert_eq!(out.status.code(), Some(64), "{}", said(&out));
    assert!(said(&out).contains("--level") && said(&out).contains("recorded"), "{}", said(&out));
    let out = exec(&p, "Two.", &["--continue", "--resume", "x"]);
    assert_eq!(out.status.code(), Some(64), "{}", said(&out));
}

#[test]
fn chat_resume_goes_on_on_the_same_journal_and_it_verifies() {
    if !common::bubblewrap("chat_resume_goes_on_on_the_same_journal_and_it_verifies") {
        return;
    }
    let p = project("chat");
    let (url, _bodies) = model(vec![says("One."), says("Two.")]);
    let first = exec(&p, "One.", &["--base-url", &url, "--model", "m"]);
    let journal = session_of(&first);
    let mut chat = common::nibux_in(&p).args(["chat", "--resume"]).arg(&journal).args(["--base-url", &url])
        .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
    chat.stdin.take().unwrap().write_all(b"Two.\n/quit\n").unwrap();
    let out = chat.wait_with_output().unwrap();
    assert_eq!(out.status.code(), Some(0), "{}", said(&out));
    assert!(said(&out).contains(&format!("session: {}", journal.display())), "{}", said(&out));
    assert_eq!(users(&journal).len(), 2);
    assert_eq!(verified(common::nibux_in(&p), &journal), Ok(()));
}

#[test]
fn a_torn_journal_or_no_session_at_all_is_refused_by_name_and_nothing_is_appended() {
    if !common::bubblewrap("a_torn_journal_or_no_session_at_all_is_refused_by_name_and_nothing_is_appended") {
        return;
    }
    let p = project("torn");
    let out = exec(&p, "One.", &["--continue", "--base-url", "http://127.0.0.1:9/v1", "--model", "m"]);
    assert_eq!(out.status.code(), Some(64), "{}", said(&out));
    assert!(said(&out).contains("no session"), "{}", said(&out));
    let (url, _bodies) = model(vec![says("One.")]);
    let journal = session_of(&exec(&p, "One.", &["--base-url", &url, "--model", "m"]));
    let mut file = fs::OpenOptions::new().append(true).open(&journal).unwrap();
    file.write_all(b"{\"seq\": 9, \"kin").unwrap();
    let before = fs::read(&journal).unwrap();
    let out = exec(&p, "Two.", &["--continue"]);
    assert_eq!(out.status.code(), Some(64), "{}", said(&out));
    assert!(said(&out).contains("torn"), "{}", said(&out));
    assert_eq!(fs::read(&journal).unwrap(), before, "nothing appended");
}

#[test]
fn trust_is_checked_again_when_a_session_is_continued() {
    if !common::bubblewrap("trust_is_checked_again_when_a_session_is_continued") {
        return;
    }
    let p = project("trust");
    fs::create_dir_all(p.join(".nibux")).unwrap();
    fs::write(p.join(".nibux/rules.json"), r#"{"rules": []}"#).unwrap();
    let (url, _bodies) = model(vec![says("One."), says("Two.")]);
    let first = exec(&p, "One.", &["--base-url", &url, "--model", "m", "--trust-project"]);
    assert_eq!(first.status.code(), Some(0), "{}", said(&first));
    let out = exec(&p, "Two.", &["--continue", "--base-url", &url]);
    assert_eq!(out.status.code(), Some(64), "{}", said(&out));
    assert!(said(&out).contains("not trusted"), "{}", said(&out));
    let out = exec(&p, "Two.", &["--continue", "--base-url", &url, "--trust-project"]);
    assert_eq!(out.status.code(), Some(0), "{}", said(&out));
}

/// Review finding C1, on the way a session is continued: a header whose `repeat_cycle` no build writes is refused by name
/// (exit 64) before anything is asked, and the journal gets nothing.
#[test]
fn a_header_with_a_repeat_cycle_no_build_writes_is_not_continued() {
    if !common::bubblewrap("a_header_with_a_repeat_cycle_no_build_writes_is_not_continued") {
        return;
    }
    let p = project("badcycle");
    let (url, _bodies) = model(vec![says("One."), says("Two.")]);
    let first = exec(&p, "One.", &["--base-url", &url, "--model", "m"]);
    assert_eq!(first.status.code(), Some(0), "{}", said(&first));
    let journal = session_of(&first);
    let text = fs::read_to_string(&journal).unwrap();
    let mut header: Value = serde_json::from_str(text.lines().next().unwrap()).unwrap();
    header["data"]["header"]["repeat_cycle"] = json!(0);
    let rest: Vec<&str> = text.lines().skip(1).collect();
    fs::write(&journal, format!("{header}\n{}\n", rest.join("\n"))).unwrap();
    let before = fs::read_to_string(&journal).unwrap();
    let out = exec(&p, "Two.", &["--resume", journal.to_str().unwrap()]);
    assert_eq!(out.status.code(), Some(64), "{}", said(&out));
    assert!(said(&out).contains("repeat_cycle 0"), "refused by name: {}", said(&out));
    assert_eq!(fs::read_to_string(&journal).unwrap(), before, "nothing appended");
}
