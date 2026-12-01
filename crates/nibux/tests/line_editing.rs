//! The chat's line editor on a real terminal (a pseudo-terminal the test holds, design page §19): keys move and edit
//! the line, Up recalls the project's history, a y/N answer is never recorded in it, Ctrl-D on an empty line quits.
#![cfg(target_os = "linux")]
mod common;

use serde_json::{json, Value};
use std::fs::{self, File};
use std::io::{Read, Write};
use std::os::fd::{FromRawFd, OwnedFd};
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

fn project(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("nibux-editing-{}-{}", name, std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir.canonicalize().unwrap()
}

/// A pseudo-terminal: (the test's side, nibux's side).
fn pty() -> (File, OwnedFd) {
    let (mut master, mut slave) = (0, 0);
    // SAFETY: two out-parameters; no name, settings or size asked
    let made = unsafe { libc::openpty(&mut master, &mut slave, std::ptr::null_mut(), std::ptr::null(), std::ptr::null()) };
    assert_eq!(made, 0, "openpty");
    // SAFETY: both descriptors were just opened and are owned here only
    unsafe { (File::from_raw_fd(master), OwnedFd::from_raw_fd(slave)) }
}

/// Everything the terminal showed so far, read by a thread.
fn shown(mut master: File) -> Arc<Mutex<Vec<u8>>> {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let kept = seen.clone();
    std::thread::spawn(move || {
        let mut buffer = [0u8; 4096];
        while let Ok(n) = master.read(&mut buffer) {
            if n == 0 {
                break;
            }
            kept.lock().unwrap().extend_from_slice(&buffer[..n]);
        }
    });
    seen
}

/// Waits until `needle` was shown `times` times.
fn wait_for(seen: &Mutex<Vec<u8>>, needle: &str, times: usize) {
    let started = Instant::now();
    loop {
        let text = String::from_utf8_lossy(&seen.lock().unwrap()).into_owned();
        if text.matches(needle).count() >= times {
            return;
        }
        assert!(started.elapsed() < Duration::from_secs(20), "never shown {times}× {needle:?}: {text:?}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn call(id: &str, name: &str, arguments: Value) -> Value {
    json!({"tool_calls": [{"index": 0, "id": id, "type": "function", "function": {"name": name, "arguments": arguments.to_string()}}]})
}

fn user_texts(requests: &[Value]) -> Vec<String> {
    let last = requests.last().cloned().unwrap_or_default();
    last["messages"].as_array().into_iter().flatten().filter(|m| m["role"] == "user")
        .filter_map(|m| m["content"].as_str().map(str::to_string)).collect()
}

#[test]
fn keys_edit_the_line_up_recalls_the_history_a_yes_is_not_recorded_and_ctrl_d_quits() {
    if !common::bubblewrap("keys_edit_the_line_up_recalls_the_history_a_yes_is_not_recorded_and_ctrl_d_quits") { return; }
    let p = project("keys");
    let (url, requests) = common::model(vec![call("c1", "create", json!({"path": "x.txt", "content": "x"})),
                                             common::says("Created."), common::says("Bye.")]);
    let (mut master, slave) = pty();
    let seen = shown(master.try_clone().unwrap());
    let mut child = common::nibux_in(&p).args(["chat", "--base-url", &url, "--model", "m"]).env("NO_COLOR", "1")
        .stdin(Stdio::from(slave.try_clone().unwrap())).stdout(Stdio::from(slave.try_clone().unwrap())).stderr(Stdio::from(slave))
        .spawn().unwrap();
    let ready = "\r› \x1b[K";                                           // an empty line drawn: the editor waits
    wait_for(&seen, ready, 1);
    // "make helo", ← then "l", Home then "please ", Ctrl-E then "!": "please make hello!"
    master.write_all(b"make helo\x1b[Dl\x1b[Hplease \x05!\r").unwrap();
    wait_for(&seen, "[y/N]", 1);
    master.write_all(b"y\n").unwrap();                                   // the question reads a plain line
    wait_for(&seen, ready, 2);
    // ↑ recalls it, Ctrl-W takes "hello!" away, then "bye": "please make bye"
    master.write_all(b"\x1b[A\x17bye\r").unwrap();
    wait_for(&seen, ready, 3);
    master.write_all(b"\x04").unwrap();                                  // Ctrl-D on an empty line: the chat ends
    let status = child.wait().unwrap();
    wait_for(&seen, "session: ", 1);
    assert!(status.success(), "{status:?}");
    let all: Vec<Value> = requests.try_iter().collect();
    assert_eq!(user_texts(&all), ["please make hello!", "please make bye"]);
    assert_eq!(fs::read_to_string(p.join(".nibux/history")).unwrap(), "please make hello!\nplease make bye\n",
               "the lines typed, never the y answering the question");
    assert!(fs::read_to_string(p.join(".nibux/.gitignore")).unwrap().contains("history"));
}

#[test]
fn a_chat_whose_input_is_no_terminal_reads_plain_lines_and_keeps_no_history() {
    if !common::bubblewrap("a_chat_whose_input_is_no_terminal_reads_plain_lines_and_keeps_no_history") { return; }
    let p = project("piped");
    let (url, _requests) = common::model(vec![common::says("Hi.")]);
    let mut child = common::nibux_in(&p).args(["chat", "--base-url", &url, "--model", "m"])
        .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
    child.stdin.take().unwrap().write_all(b"Hello \x1b[D there.\n/quit\n").unwrap();
    let out = child.wait_with_output().unwrap();
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(out.status.success() && text.contains("Hello \x1b[D there."), "taken as typed: {text:?}");
    assert!(!p.join(".nibux/history").exists(), "no history from a pipe");
}
