//! A NeuroBrix server that will only run a very slow plan (CPU offload or the CPU alone on a machine with an
//! accelerator, or an estimate of an hour or more) answers 409 `slow_plan_consent_required` until the request carries
//! `X-NeuroBrix-Accept-Slow: 1`. `exec` has nobody to ask: without `--accept-slow` it starts nothing, says why on
//! standard error and exits 75 (the engine's own code); with it, the consent travels from the first request. `chat`
//! asks, `[y/N]`, no by default.
mod common;
use serde_json::{json, Value};
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Output, Stdio};
use std::sync::mpsc;
use std::thread;

/// The server: 409 to a request without the consent header, the answer `Done.` to one with it. Each request's
/// consent goes to the receiver.
fn server() -> (String, mpsc::Receiver<bool>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://127.0.0.1:{}/v1", listener.local_addr().unwrap().port());
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let (consent, first) = read_whole(&mut stream);
            if common::answered_models_list(&mut stream, &first, &common::no_models()) {
                continue;
            }
            let _ = tx.send(consent);
            let out = if consent {
                let chunk = json!({"choices": [{"index": 0, "delta": {"content": "Done."}, "finish_reason": "stop"}]});
                format!("HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\ndata: {chunk}\n\ndata: [DONE]\n\n")
            } else {
                let body = json!({"error": "slow_plan_consent_required", "model": "acme/big-32b", "strategy": "cpu_offload",
                                  "strategy_label": "CPU offload (weights streamed from system RAM)", "estimate_s": 7200,
                                  "estimate_display": "~2h 00m (~0.4 tok/s)", "estimate_rate": {"value": 0.4, "unit": "tok/s"},
                                  "message": "Loading acme/big-32b requires CPU offload."}).to_string();
                format!("HTTP/1.1 409 Conflict\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len())
            };
            stream.write_all(out.as_bytes()).unwrap();
        }
    });
    (url, rx)
}

/// The whole request read (unread bytes reset the answer on Windows): whether it carried the consent header, and its
/// request line.
fn read_whole(stream: &mut std::net::TcpStream) -> (bool, String) {
    let mut reader = BufReader::new(stream.try_clone().unwrap());
    let (mut consent, mut length, mut first) = (false, 0usize, String::new());
    loop {
        let mut line = String::new();
        reader.read_line(&mut line).unwrap();
        if line == "\r\n" || line.is_empty() {
            break;
        }
        if first.is_empty() {
            first = line.clone();
        }
        let lower = line.to_ascii_lowercase();
        consent |= lower.trim_end() == "x-neurobrix-accept-slow: 1";
        if let Some(v) = lower.strip_prefix("content-length:") {
            length = v.trim().parse().unwrap();
        }
    }
    let mut body = vec![0u8; length];
    reader.read_exact(&mut body).unwrap();
    (consent, first)
}

fn project(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("nibux-slow-bin-{}-{}", name, std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    common::real(&dir)
}

fn exec(project: &Path, url: &str, more: &[&str]) -> Output {
    common::nibux_in(project).args(["exec", "Do the task.", "--base-url", url, "--model", "acme/big-32b", "--trust-project"])
        .args(more).output().unwrap()
}

fn last_line(out: &Output) -> Value {
    let stdout = String::from_utf8_lossy(&out.stdout);
    serde_json::from_str(stdout.lines().last().unwrap_or("{}")).unwrap()
}

fn kinds(journal: &Path) -> Vec<String> {
    fs::read_to_string(journal).unwrap().lines().map(|l| serde_json::from_str::<Value>(l).unwrap()["kind"].as_str().unwrap().to_string()).collect()
}

#[test]
fn exec_without_the_consent_starts_nothing_says_why_and_exits_75() {
    if !common::test_home("exec_without_the_consent_starts_nothing_says_why_and_exits_75") { return; }
    let p = project("none");
    let (url, consents) = server();
    let out = exec(&p, &url, &[]);
    assert_eq!(out.status.code(), Some(75), "{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("~2h 00m (~0.4 tok/s)") && stderr.contains("Re-run with --accept-slow to proceed."), "{stderr}");
    let last = last_line(&out);
    assert_eq!(last["outcome"], "needs_consent", "{last}");
    assert_eq!(consents.try_iter().collect::<Vec<_>>(), [false], "one request, never resent");
    let journal = PathBuf::from(last["session"].as_str().unwrap());
    assert!(kinds(&journal).ends_with(&["request".to_string(), "error".to_string(), "consent".to_string()]), "{:?}", kinds(&journal));
    assert!(common::verified(common::nibux_in(&p), &journal).is_ok());
}

#[test]
fn exec_with_accept_slow_sends_the_consent_from_the_first_request_and_the_session_verifies() {
    if !common::test_home("exec_with_accept_slow_sends_the_consent_from_the_first_request_and_the_session_verifies") { return; }
    let p = project("given");
    let (url, consents) = server();
    let out = exec(&p, &url, &["--accept-slow"]);
    assert_eq!(out.status.code(), Some(0), "{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    assert_eq!(last_line(&out)["answer"], "Done.");
    assert_eq!(consents.try_iter().collect::<Vec<_>>(), [true]);
    let journal = PathBuf::from(last_line(&out)["session"].as_str().unwrap());
    assert_eq!(common::header_of(&journal)["accept_slow"], true, "the header records the consent given before");
    common::verified(common::nibux_in(&p), &journal).unwrap();
}

#[test]
fn a_project_cannot_consent_for_the_person() {
    if !common::test_home("a_project_cannot_consent_for_the_person") { return; }
    let p = project("project");
    fs::create_dir_all(p.join(".nibux")).unwrap();
    fs::write(p.join(".nibux/settings.json"), r#"{"accept_slow": true}"#).unwrap();
    let (url, _) = server();
    let out = exec(&p, &url, &[]);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_ne!(out.status.code(), Some(0), "{stderr}");
    assert!(stderr.contains("accept_slow"), "the refusal names the key: {stderr}");
}

#[test]
fn chat_asks_and_a_yes_resends_with_the_consent_a_no_starts_nothing() {
    if !common::test_home("chat_asks_and_a_yes_resends_with_the_consent_a_no_starts_nothing") { return; }
    for (typed, sent, said) in [("yes\n", vec![false, true], "Done."), ("\n", vec![false], "Re-run with --accept-slow")] {
        let p = project(if typed == "\n" { "chat-no" } else { "chat-yes" });
        let (url, consents) = server();
        let mut child = common::nibux_in(&p).args(["chat", "--base-url", &url, "--model", "acme/big-32b", "--trust-project"])
            .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
        child.stdin.take().unwrap().write_all(format!("Do the task.\n{typed}").as_bytes()).unwrap();
        let out = child.wait_with_output().unwrap();
        let screen = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
        assert!(screen.contains("very slow plan") && screen.contains("~2h 00m (~0.4 tok/s)") && screen.contains("Continue? [y/N]"), "{screen}");
        assert!(screen.contains(said), "{typed:?}: {screen}");
        assert_eq!(consents.try_iter().collect::<Vec<_>>(), sent, "{typed:?}");
    }
}

#[test]
fn after_a_model_switch_the_other_model_is_asked_again() {
    if !common::test_home("after_a_model_switch_the_other_model_is_asked_again") { return; }
    let p = project("chat-switch");
    let (url, consents) = server();
    let mut child = common::nibux_in(&p).args(["chat", "--base-url", &url, "--model", "acme/big-32b", "--trust-project"])
        .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
    child.stdin.take().unwrap().write_all(b"Do the task.\nyes\n/model acme/other-70b\nAgain.\n\n").unwrap();
    let out = child.wait_with_output().unwrap();
    let screen = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    assert_eq!(screen.matches("Continue? [y/N]").count(), 2, "the yes for acme/big-32b does not cover acme/other-70b: {screen}");
    assert_eq!(consents.try_iter().collect::<Vec<_>>(), [false, true, false], "{screen}");
}
