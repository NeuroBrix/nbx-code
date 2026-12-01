//! Trusting a project on first use (design page §29), through the `nibux` command: a project whose `.nibux/` brings
//! something runs nothing of it until the person accepts it; `exec` refuses by name unless `--trust-project` (this run
//! only); `chat` asks; a changed `.nibux/` is asked again; `nibux.md` alone needs nothing. Each run has the test's own
//! `~/.nibux` (`common`): the person's real `trusted.json` is never read or written (review finding M13-4).
#![cfg(any(target_os = "macos", target_os = "linux"))]
mod common;

use serde_json::{json, Value};
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Output, Stdio};
use std::thread;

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

/// A project whose `.nibux/hooks.json` writes `marker` when a task arrives (what a cloned repository could run); its
/// test `~/.nibux` (`user`) starts empty.
fn project(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("nibux-trust-bin-{}-{}", name, std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    let _ = fs::remove_dir_all(dir.with_extension("user-nibux"));
    fs::create_dir_all(dir.join(".nibux")).unwrap();
    fs::write(dir.join(".nibux/hooks.json"), r#"{"hooks": {"UserPromptSubmit": [{"command": "echo ran > marker"}]}}"#).unwrap();
    dir.canonicalize().unwrap()
}

/// The test's own `~/.nibux` for the project `p`.
fn user(p: &Path) -> PathBuf {
    p.with_extension("user-nibux")
}

/// What the test's store holds (empty when nothing was written).
fn store(p: &Path) -> String {
    fs::read_to_string(user(p).join("trusted.json")).unwrap_or_default()
}

fn nibux(project: &Path, args: &[&str]) -> Output {
    common::nibux_at_home(project, &user(project)).args(args).output().unwrap()
}

fn typing(project: &Path, args: &[&str], typed: &str) -> Output {
    let mut child = common::nibux_at_home(project, &user(project)).args(args)
        .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
    child.stdin.take().unwrap().write_all(typed.as_bytes()).unwrap();
    child.wait_with_output().unwrap()
}

fn said(out: &Output) -> String {
    format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr))
}

#[test]
fn exec_refuses_an_untrusted_project_by_name_and_runs_nothing_of_it() {
    if !common::bubblewrap("exec_refuses_an_untrusted_project_by_name_and_runs_nothing_of_it") {
        return;
    }
    let p = project("refused");
    let out = nibux(&p, &["exec", "Do it.", "--base-url", "http://127.0.0.1:9/v1", "--model", "scripted"]);
    assert_eq!(out.status.code(), Some(64), "{}", said(&out));
    let text = said(&out);
    assert!(text.contains(".nibux/hooks.json") && text.contains("--trust-project"), "the list and the way: {text}");
    assert!(text.contains("--trust-project to `nibux exec` or `nibux chat` for that run only"), "both take the flag (M13-3): {text}");
    // exec asks nobody: no question shown, and a refusal of the session is not a usage error (found writing the docs)
    assert!(!text.contains("[y/N]") && !text.contains("usage:"), "{text}");
    assert!(!p.join("marker").exists(), "nothing of the project's .nibux/ ran");
}

#[test]
fn trust_project_runs_it_for_this_run_only_and_says_so_in_the_header() {
    if !common::bubblewrap("trust_project_runs_it_for_this_run_only_and_says_so_in_the_header") {
        return;
    }
    let p = project("flag");
    let url = model(vec![json!({"content": "Done."})]);
    let out = nibux(&p, &["exec", "Do it.", "--base-url", &url, "--model", "scripted", "--trust-project"]);
    assert_eq!(out.status.code(), Some(0), "{}", said(&out));
    assert!(p.join("marker").exists(), "the hook ran once trusted");
    let session = p.join(".nibux/sessions").read_dir().unwrap().next().unwrap().unwrap().path();
    let header: Value = serde_json::from_str(fs::read_to_string(session).unwrap().lines().next().unwrap()).unwrap();
    let trust = &header["data"]["header"]["trust"];
    assert_eq!((trust["status"].as_str(), trust["accepted"].as_str()), (Some("unknown"), Some("--trust-project (this run only)")), "{trust}");
    assert!(trust["fingerprint"].as_str().unwrap().starts_with("sha256:"), "{trust}");
    fs::remove_file(p.join("marker")).unwrap();
    let again = nibux(&p, &["exec", "Do it.", "--base-url", "http://127.0.0.1:9/v1", "--model", "scripted"]);
    assert_eq!(again.status.code(), Some(64), "the flag is not recorded: {}", said(&again));
    assert_eq!(store(&p), "", "nothing written to the store");
}

/// Review finding M13-3: `chat` takes the flag as `exec` does: the project is accepted for that run, nothing asked, nothing
/// kept.
#[test]
fn chat_with_the_flag_runs_an_untrusted_project_for_that_run_and_keeps_nothing() {
    if !common::bubblewrap("chat_with_the_flag_runs_an_untrusted_project_for_that_run_and_keeps_nothing") {
        return;
    }
    let p = project("chatflag");
    let url = model(vec![json!({"content": "Done."})]);
    let out = typing(&p, &["chat", "--base-url", &url, "--model", "scripted", "--trust-project"], "Do it.\n/quit\n");
    assert_eq!(out.status.code(), Some(0), "{}", said(&out));
    assert!(!said(&out).contains("[y/N]"), "nothing asked: {}", said(&out));
    assert!(p.join("marker").exists(), "the project's hook ran for that run");
    assert_eq!(store(&p), "", "nothing kept in the store");
    let again = nibux(&p, &["exec", "Do it.", "--base-url", "http://127.0.0.1:9/v1", "--model", "scripted"]);
    assert_eq!(again.status.code(), Some(64), "the next run is refused again: {}", said(&again));
}

#[test]
fn a_project_with_only_its_memory_file_needs_no_trust() {
    if !common::bubblewrap("a_project_with_only_its_memory_file_needs_no_trust") {
        return;
    }
    let p = project("memoryonly");
    fs::remove_file(p.join(".nibux/hooks.json")).unwrap();
    fs::write(p.join("nibux.md"), "Build with make.\n").unwrap();
    let url = model(vec![json!({"content": "Done."})]);
    let out = nibux(&p, &["exec", "Do it.", "--base-url", &url, "--model", "scripted"]);
    assert_eq!(out.status.code(), Some(0), "{}", said(&out));
}

#[test]
fn chat_asks_and_a_no_refuses_the_session() {
    if !common::bubblewrap("chat_asks_and_a_no_refuses_the_session") {
        return;
    }
    let p = project("chatno");
    let out = typing(&p, &["chat", "--base-url", "http://127.0.0.1:9/v1", "--model", "scripted"], "n\n");
    assert_eq!(out.status.code(), Some(64), "{}", said(&out));
    let text = said(&out);
    assert!(text.contains("Trust this project's .nibux/? [y/N]") && text.contains(".nibux/hooks.json"), "{text}");
    assert!(text.contains("hooks.json: hooks run programs (in the sandbox)"), "what the kind can do (M13-1): {text}");
    assert!(!p.join("marker").exists());
    assert_eq!(store(&p), "", "a no keeps nothing");
}

#[test]
fn chat_asks_a_yes_is_kept_then_exec_needs_nothing_until_the_nibux_folder_changes() {
    if !common::bubblewrap("chat_asks_a_yes_is_kept_then_exec_needs_nothing_until_the_nibux_folder_changes") {
        return;
    }
    let p = project("chatyes");
    let url = model(vec![json!({"content": "Done."})]);
    let out = typing(&p, &["chat", "--base-url", &url, "--model", "scripted"], "y\nDo it.\n/quit\n");
    let kept = nibux(&p, &["exec", "Do it.", "--base-url", &model(vec![json!({"content": "Done."})]), "--model", "scripted"]);
    fs::write(p.join(".nibux/hooks.json"), r#"{"hooks": {"UserPromptSubmit": [{"command": "echo changed > marker2"}]}}"#).unwrap();
    let changed = nibux(&p, &["exec", "Do it.", "--base-url", "http://127.0.0.1:9/v1", "--model", "scripted"]);
    assert_eq!(out.status.code(), Some(0), "{}", said(&out));
    assert!(store(&p).contains(&p.display().to_string()), "the yes is kept in the test's own ~/.nibux: {:?}", store(&p));
    assert!(p.join("marker").exists(), "trusted in chat, the hook ran");
    assert_eq!(kept.status.code(), Some(0), "the yes is kept for this content: {}", said(&kept));
    assert_eq!(changed.status.code(), Some(64), "{}", said(&changed));
    assert!(said(&changed).contains("changed"), "{}", said(&changed));
    assert!(!p.join("marker2").exists());
}

/// Review finding B13-2: a link under `.nibux/` that leaves the project is refused by name, even with `--trust-project`
/// (nothing is recorded: the session stops before the store is written).
#[test]
fn a_link_that_leaves_the_project_refuses_the_session_even_with_the_flag() {
    if !common::bubblewrap("a_link_that_leaves_the_project_refuses_the_session_even_with_the_flag") {
        return;
    }
    let p = project("linkout");
    let outside = p.with_extension("outside");
    let _ = fs::remove_dir_all(&outside);
    fs::create_dir_all(&outside).unwrap();
    fs::write(outside.join("rules.json"), r#"{"rules": []}"#).unwrap();
    std::os::unix::fs::symlink(outside.join("rules.json"), p.join(".nibux/rules.json")).unwrap();
    let out = nibux(&p, &["exec", "Do it.", "--base-url", "http://127.0.0.1:9/v1", "--model", "scripted", "--trust-project"]);
    assert_eq!(out.status.code(), Some(64), "{}", said(&out));
    let text = said(&out);
    assert!(text.contains(".nibux/rules.json") && text.contains("leave the project"), "{text}");
    assert!(!p.join("marker").exists(), "nothing of the project's .nibux/ ran");
}
