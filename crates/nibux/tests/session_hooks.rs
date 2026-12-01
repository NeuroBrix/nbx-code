//! SessionStart and Stop hooks (design page §31), through the `nibux` command against a scripted model: what they
//! said is recorded, `verify` replays the record and runs no hook. The same contract on every system.
mod common;
use serde_json::{json, Value};
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::process::Output;
use std::thread;

/// A Stop hook that sends the model back the first time only (a file it leaves says it did), in the language of the
/// sandbox's shell (hooks run there). The other hooks here are portable as written.
#[cfg(unix)]
const STOPS_ONCE: &str = "test -f stopped_once && exit 0; touch stopped_once; echo 'run the tests first'; exit 2";
#[cfg(windows)]
const STOPS_ONCE: &str = "if (Test-Path stopped_once) { exit 0 }; Set-Content stopped_once x; 'run the tests first'; exit 2";

/// A model that answers each connection with the next scripted completion (as an event stream).
fn model(answers: Vec<Value>) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://127.0.0.1:{}/v1", listener.local_addr().unwrap().port());
    thread::spawn(move || {
        for answer in answers {
            let (mut stream, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut length = 0usize;
            loop {
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                if line == "\r\n" || line.is_empty() { break; }
                if let Some(v) = line.to_ascii_lowercase().strip_prefix("content-length:") { length = v.trim().parse().unwrap(); }
            }
            let mut body = vec![0u8; length];
            reader.read_exact(&mut body).unwrap();
            let finish = if answer["tool_calls"].is_array() { "tool_calls" } else { "stop" };
            let chunk = json!({"choices": [{"index": 0, "delta": answer, "finish_reason": finish}]});
            let out = format!("HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\ndata: {chunk}\n\ndata: [DONE]\n\n");
            stream.write_all(out.as_bytes()).unwrap();
        }
    });
    url
}

fn project(name: &str, hooks: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("nibux-session-hooks-{}-{}", name, std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join(".nibux")).unwrap();
    fs::write(dir.join(".nibux/hooks.json"), hooks).unwrap();
    common::real(&dir)
}

/// `nibux` in a test project. These projects are the person's own: an `exec` trusts their `.nibux/` for its run
/// (design page §29); the trust itself is tested in `tests/trust.rs`.
fn nibux(project: &std::path::Path, args: &[&str]) -> Output {
    let trust: &[&str] = if args.first() == Some(&"exec") { &["--trust-project"] } else { &[] };
    common::nibux_in(project).args(args).args(trust).output().unwrap()
}

fn lines(out: &Output) -> Vec<Value> {
    String::from_utf8_lossy(&out.stdout).lines().map(|l| serde_json::from_str(l).unwrap_or_else(|e| panic!("not a JSON line ({e}): {l}"))).collect()
}

fn journal(p: &std::path::Path) -> (PathBuf, Vec<Value>) {
    let session = p.join(".nibux/sessions").read_dir().unwrap().next().unwrap().unwrap().path();
    let events = fs::read_to_string(&session).unwrap().lines().map(|l| serde_json::from_str(l).unwrap()).collect();
    (session, events)
}

fn verifies(p: &std::path::Path, session: &std::path::Path) {
    let out = nibux(p, &["verify", session.to_str().unwrap()]);
    assert_eq!(out.status.code(), Some(0), "{}", String::from_utf8_lossy(&out.stdout));
}

#[test]
fn a_session_start_hooks_words_are_in_the_system_message_and_the_header_and_the_session_verifies() {
    if !common::test_home("a_session_start_hooks_words_are_in_the_system_message_and_the_header_and_the_session_verifies") { return; }
    let p = project("start", r#"{"hooks": {"SessionStart": [{"command": "echo 'Branch: main; test with make check'"}]}}"#);
    let url = model(vec![json!({"content": "Done."})]);
    let out = nibux(&p, &["exec", "Do it.", "--base-url", &url, "--model", "scripted"]);
    assert_eq!(out.status.code(), Some(0), "{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    let (session, events) = journal(&p);
    assert!(events[0]["data"]["header"]["session_start"][0].as_str().unwrap().contains("Branch: main"), "{}", events[0]);
    let request = events.iter().find(|e| e["kind"] == "request").unwrap();
    let system = request["data"]["messages"][0]["content"].as_str().unwrap();
    assert!(system.contains("SessionStart hooks said:") && system.contains("Branch: main; test with make check"), "{system}");
    verifies(&p, &session);
}

#[test]
fn a_session_start_hook_that_exits_2_refuses_the_session_by_name() {
    if !common::test_home("a_session_start_hook_that_exits_2_refuses_the_session_by_name") { return; }
    let p = project("refused", r#"{"hooks": {"SessionStart": [{"command": "echo 'the repository is frozen'; exit 2"}]}}"#);
    let out = nibux(&p, &["exec", "Do it.", "--base-url", "http://127.0.0.1:9/v1", "--model", "scripted"]);
    assert_eq!(out.status.code(), Some(64));
    assert!(String::from_utf8_lossy(&out.stderr).contains("the repository is frozen"), "{}", String::from_utf8_lossy(&out.stderr));
}

#[test]
fn a_stop_hook_sends_the_model_back_once_then_lets_it_end_and_the_session_verifies() {
    if !common::test_home("a_stop_hook_sends_the_model_back_once_then_lets_it_end_and_the_session_verifies") { return; }
    let p = project("stop", &json!({"hooks": {"Stop": [{"command": STOPS_ONCE}]}}).to_string());
    let url = model(vec![json!({"content": "Done."}), json!({"content": "Tests run, all green."})]);
    let out = nibux(&p, &["exec", "Do it.", "--base-url", &url, "--model", "scripted"]);
    assert_eq!(out.status.code(), Some(0), "{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    let end = lines(&out).last().unwrap().clone();
    assert_eq!(end["answer"], "Tests run, all green.", "{end}");
    let (session, events) = journal(&p);
    let users: Vec<&Value> = events.iter().filter(|e| e["kind"] == "user").collect();
    assert_eq!(users.len(), 2);
    assert!(users[1]["data"]["text"].as_str().unwrap().contains("A Stop hook says the task is not finished:\nrun the tests first"), "{}", users[1]);
    assert_eq!(users[1]["data"]["invoked"]["stop_round"], 1, "{}", users[1]);
    verifies(&p, &session);
}

#[test]
fn a_stop_hook_that_never_lets_go_ends_the_task_by_name_after_three_rounds() {
    if !common::test_home("a_stop_hook_that_never_lets_go_ends_the_task_by_name_after_three_rounds") { return; }
    let p = project("never", r#"{"hooks": {"Stop": [{"command": "echo 'not yet'; exit 2"}]}}"#);
    let url = model(vec![json!({"content": "Done."}), json!({"content": "Done."}), json!({"content": "Done."}), json!({"content": "Done."})]);
    let out = nibux(&p, &["exec", "Do it.", "--base-url", &url, "--model", "scripted"]);
    assert_eq!(out.status.code(), Some(4), "{}", String::from_utf8_lossy(&out.stdout));
    let end = lines(&out).last().unwrap().clone();
    assert!(end["why"].as_str().unwrap().contains("Stop hook") && end["why"].as_str().unwrap().contains("3"), "{end}");
}
