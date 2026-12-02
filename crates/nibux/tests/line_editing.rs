//! The chat's line editor on a real terminal (a pseudo-terminal the test holds, design page §19): keys move and edit
//! the line, Up recalls the project's history, a y/N answer is never recorded in it, Ctrl-D on an empty line quits.
//! The same keys on each system; the terminal differs (`terminal`): a Unix pseudo-terminal, or a Windows pseudo-console
//! (ConPTY), which draws the screen again its own way, so there the test waits for what was said, not for how it was
//! drawn.
#![cfg(any(target_os = "linux", target_os = "macos", windows))]
mod common;

use common::terminal::{self, wait_for};
use serde_json::{json, Value};
use std::fs;
use std::io::Write;
use std::path::PathBuf;
use std::process::Stdio;

fn project(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("nibux-editing-{}-{}", name, std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    common::real(&dir)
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
    if !common::test_home("keys_edit_the_line_up_recalls_the_history_a_yes_is_not_recorded_and_ctrl_d_quits") { return; }
    let p = project("keys");
    let (url, requests) = common::model(vec![call("c1", "create", json!({"path": "x.txt", "content": "x"})),
                                             common::says("Created."), common::says("Bye.")]);
    let mut command = common::nibux_in(&p);
    command.args(["chat", "--base-url", &url, "--model", "m"]).env("NO_COLOR", "1");
    let mut term = terminal::start(command);
    term.wait_ready(1, "›");                                             // an empty line drawn: the editor waits
    // "make helo", ← then "l", Home then "please ", Ctrl-E then "!": "please make hello!"
    term.keys.write_all(b"make helo\x1b[Dl\x1b[Hplease \x05!\r").unwrap();
    wait_for(&term.seen, "[y/N]", 1);
    term.keys.write_all(format!("y{}", terminal::ANSWER_END).as_bytes()).unwrap();   // the question reads a plain line
    term.wait_ready(2, "Created.");
    // ↑ recalls it, Ctrl-W takes "hello!" away, then "bye": "please make bye"
    term.keys.write_all(b"\x1b[A\x17bye\r").unwrap();
    term.wait_ready(3, "Bye.");
    term.keys.write_all(b"\x04").unwrap();                                  // Ctrl-D on an empty line: the chat ends
    let ended = term.wait();
    wait_for(&term.seen, "session: ", 1);
    assert!(ended, "{}", String::from_utf8_lossy(&term.seen.lock().unwrap()));
    let all: Vec<Value> = requests.try_iter().collect();
    assert_eq!(user_texts(&all), ["please make hello!", "please make bye"]);
    assert_eq!(fs::read_to_string(p.join(".nibux/history")).unwrap(), "please make hello!\nplease make bye\n",
               "the lines typed, never the y answering the question");
    assert!(fs::read_to_string(p.join(".nibux/.gitignore")).unwrap().contains("history"));
}

#[test]
fn a_chat_whose_input_is_no_terminal_reads_plain_lines_and_keeps_no_history() {
    if !common::test_home("a_chat_whose_input_is_no_terminal_reads_plain_lines_and_keeps_no_history") { return; }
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
