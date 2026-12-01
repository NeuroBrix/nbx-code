//! What the binary's tests share: a test's own `~/.nibux` (review finding M13-4). nibux reads the home from the user
//! database, never from a variable a test could set, so a test folder is bound over the person's `~/.nibux` with
//! bubblewrap: the person's real files (`trusted.json`, `mcp.json`, `hooks.json`) are never read or written.
#![allow(dead_code)]                                                    // each test file uses part of it
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc;
use std::thread;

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
pub fn home() -> PathBuf {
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

/// `nibux` started in `project` with its own test home beside it (`<project>.user-nibux`) bound over `~/.nibux`.
pub fn nibux_in(project: &Path) -> Command {
    nibux_at_home(project, &project.with_extension("user-nibux"))
}

/// The nibux process under a bubblewrap started by `nibux_at_home` (bubblewrap forwards no signal: a Ctrl-C is sent
/// to nibux itself). Waits up to 5 s for it to appear.
pub fn nibux_pid(bwrap: u32) -> u32 {
    for _ in 0..100 {
        if let Some(pid) = descendant_named(bwrap, "nibux") {
            return pid;
        }
        thread::sleep(std::time::Duration::from_millis(50));
    }
    panic!("no nibux process under bubblewrap {bwrap}");
}

fn descendant_named(pid: u32, name: &str) -> Option<u32> {
    let children = std::fs::read_to_string(format!("/proc/{pid}/task/{pid}/children")).ok()?;
    children.split_whitespace().filter_map(|c| c.parse().ok()).find_map(|child: u32| {
        let comm = std::fs::read_to_string(format!("/proc/{child}/comm")).unwrap_or_default();
        if comm.trim() == name { Some(child) } else { descendant_named(child, name) }
    })
}

/// A model answering each completion with the next scripted answer; each request's body goes to the receiver. A GET
/// (`/v1/models`) is answered with `models` and is not an answer of the script.
pub fn model_with(answers: Vec<Value>, models: Value) -> (String, mpsc::Receiver<Value>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://127.0.0.1:{}/v1", listener.local_addr().unwrap().port());
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let mut answers = answers.into_iter();
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let (first, body) = read_request(&mut stream);
            if first.starts_with("GET") {
                let text = models.to_string();
                let out = format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{text}", text.len());
                stream.write_all(out.as_bytes()).unwrap();
                continue;
            }
            let _ = tx.send(body);
            let Some(answer) = answers.next() else { return };
            let finish = if answer["tool_calls"].is_array() { "tool_calls" } else { "stop" };
            let chunk = json!({"choices": [{"index": 0, "delta": answer, "finish_reason": finish}]});
            let usage = json!({"choices": [], "usage": {"prompt_tokens": 50, "completion_tokens": 10}});
            let out = format!("HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\ndata: {chunk}\n\ndata: {usage}\n\ndata: [DONE]\n\n");
            stream.write_all(out.as_bytes()).unwrap();
        }
    });
    (url, rx)
}

pub fn model(answers: Vec<Value>) -> (String, mpsc::Receiver<Value>) {
    model_with(answers, json!({"object": "list", "data": []}))
}

/// The request line and the JSON body (null when there is none).
pub fn read_request(stream: &mut std::net::TcpStream) -> (String, Value) {
    let mut reader = BufReader::new(stream.try_clone().unwrap());
    let (mut first, mut length) = (String::new(), 0usize);
    reader.read_line(&mut first).unwrap();
    loop {
        let mut line = String::new();
        reader.read_line(&mut line).unwrap();
        if line == "\r\n" || line.is_empty() { break; }
        if let Some(v) = line.to_ascii_lowercase().strip_prefix("content-length:") { length = v.trim().parse().unwrap(); }
    }
    let mut body = vec![0u8; length];
    reader.read_exact(&mut body).unwrap();
    (first, serde_json::from_slice(&body).unwrap_or(Value::Null))
}

/// The session journal an `exec`'s last JSON line names.
pub fn session_of(out: &std::process::Output) -> PathBuf {
    let stdout = String::from_utf8_lossy(&out.stdout);
    let last: Value = serde_json::from_str(stdout.lines().last().unwrap_or("{}")).unwrap();
    PathBuf::from(last["session"].as_str().unwrap_or_else(|| panic!("no session in {stdout}")))
}

/// A journal's header.
pub fn header_of(journal: &Path) -> Value {
    let text = std::fs::read_to_string(journal).unwrap();
    serde_json::from_str::<Value>(text.lines().next().unwrap()).unwrap()["data"]["header"].clone()
}

/// The journal with its header changed by `change` (an older nibux's header, say): written beside it, its path returned.
pub fn with_header(journal: &Path, name: &str, change: impl FnOnce(&mut serde_json::Map<String, Value>)) -> PathBuf {
    let text = std::fs::read_to_string(journal).unwrap();
    let mut lines: Vec<String> = text.lines().map(str::to_string).collect();
    let mut first: Value = serde_json::from_str(&lines[0]).unwrap();
    change(first["data"]["header"].as_object_mut().unwrap());
    lines[0] = first.to_string();
    let path = journal.with_file_name(format!("{name}.jsonl"));
    std::fs::write(&path, lines.join("\n") + "\n").unwrap();
    path
}

/// Whether `nibux verify` (with this command's home) says the journal verifies; its output when not.
pub fn verified(verify: Command, journal: &Path) -> Result<(), String> {
    verified_with(verify, journal, &[])
}

/// The same with options after the journal (those `verify` takes from the command line, as `--max-tokens`).
pub fn verified_with(mut verify: Command, journal: &Path, more: &[&str]) -> Result<(), String> {
    let out = verify.arg("verify").arg(journal).args(more).output().unwrap();
    let said = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    if out.status.code() == Some(0) { Ok(()) } else { Err(said) }
}

/// The text answer a scripted model gives.
pub fn says(text: &str) -> Value {
    json!({"content": text})
}
