//! Subagents in a session (design page §30), through the `nibux` command against a scripted model that serves the
//! parent's and the child's turns in order: the child's own turns, tools and journal; one result back; both journals
//! verifying; a worktree kept with the child's change, an unchanged one removed, one outside a repository refused; the
//! `agent` call asking in the default mode; a child under the parent's level and network.
//! The same contract on every system: the commands the model runs are in the language of the sandbox's shell (`system`).
mod common;
use serde_json::{json, Value};
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::thread;
use system::{write_then_connect, MADE, WRITE_MADE};

/// The commands this contract runs, in POSIX `sh`.
#[cfg(unix)]
mod system {
    /// Writes made.txt holding `made` and a line end.
    pub const WRITE_MADE: &str = "echo made > made.txt";
    /// What `WRITE_MADE` writes.
    pub const MADE: &str = "made\n";

    /// Writes `file`, then tries to connect to 127.0.0.1:`port`.
    pub fn write_then_connect(file: &str, port: u16) -> String {
        format!("echo x > {file}; /usr/bin/nc -z -w 2 127.0.0.1 {port}")
    }

    /// Whether the probe of `write_then_connect` connects, run by the test itself (nothing confines it).
    pub fn connects_unconfined(port: u16) -> bool {
        let probe = std::process::Command::new("/usr/bin/nc").args(["-z", "-w", "2", "127.0.0.1", &port.to_string()]).status();
        probe.unwrap().success()
    }
}

/// The same in Windows PowerShell 5.1 (docs/sandbox.md), whose `>` would write UTF-16: `Set-Content` writes the text,
/// its line ended as Windows ends one.
#[cfg(windows)]
mod system {
    pub const WRITE_MADE: &str = "Set-Content made.txt made";
    pub const MADE: &str = "made\r\n";

    pub fn write_then_connect(file: &str, port: u16) -> String {
        format!("Set-Content {file} x; \
                 try {{ {PROBE} }} catch {{ 'not connected' }}", PROBE = probe(port))
    }

    fn probe(port: u16) -> String {
        format!("$c = New-Object Net.Sockets.TcpClient; if (-not $c.ConnectAsync('127.0.0.1', {port}).Wait(2000)) {{ exit 1 }}")
    }

    pub fn connects_unconfined(port: u16) -> bool {
        let root = std::env::var("SystemRoot").unwrap();
        let powershell = format!(r"{root}\System32\WindowsPowerShell\v1.0\powershell.exe");
        let probe = std::process::Command::new(powershell).args(["-NoLogo", "-NoProfile", "-NonInteractive", "-Command", &probe(port)]).status();
        probe.unwrap().success()
    }
}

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

fn call(id: &str, name: &str, arguments: Value) -> Value {
    json!({"tool_calls": [{"index": 0, "id": id, "type": "function", "function": {"name": name, "arguments": arguments.to_string()}}]})
}

fn says(text: &str) -> Value {
    json!({"content": text})
}

/// A project holding `notes.txt` and one subagent definition.
fn project(name: &str, agent: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("nibux-agents-bin-{}-{}", name, std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join(".nibux/agents")).unwrap();
    fs::write(dir.join("notes.txt"), "alpha\n").unwrap();
    fs::write(dir.join(".nibux/agents/helper.md"), agent).unwrap();
    common::real(&dir)
}

/// The same, as a git repository with one commit (the subagent's definition stays out of it).
fn repository(name: &str, agent: &str) -> PathBuf {
    let dir = project(name, agent);
    git(&dir, &["init", "-q"]);
    git(&dir, &["add", "notes.txt"]);
    git(&dir, &["commit", "-q", "-m", "first"]);
    dir
}

fn git(dir: &Path, args: &[&str]) {
    let out = Command::new("git").args(["-c", "user.name=t", "-c", "user.email=t@t", "-C"]).arg(dir).args(args).output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
}

/// `nibux` in a test project; an `exec` trusts its `.nibux/` for its run (design page §29).
fn nibux(project: &Path, args: &[&str]) -> Output {
    let trust: &[&str] = if args.first() == Some(&"exec") { &["--trust-project"] } else { &[] };
    common::nibux_in(project).args(args).args(trust).output().unwrap()
}

fn lines(out: &Output) -> Vec<Value> {
    String::from_utf8_lossy(&out.stdout).lines().map(|l| serde_json::from_str(l).unwrap_or_else(|e| panic!("not a JSON line ({e}): {l}"))).collect()
}

fn said(out: &Output) -> String {
    format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr))
}

/// The one result the parent got for its `agent` call.
fn agent_result(out: &Output) -> Value {
    lines(out).into_iter().find(|e| e["event"] == "result" && e["tool"] == "agent").unwrap_or_else(|| panic!("no agent result: {}", said(out)))
}

fn run(p: &Path, url: &str, approve: &str) -> Output {
    nibux(p, &["exec", "Ask the helper.", "--base-url", url, "--model", "scripted", "--approve", approve, "--tools", "minimal"])
}

const READER: &str = "---\nname: helper\ndescription: Reads files\ntools: edit\nmodel: small\n---\nYou read files and say what they hold.\n";

#[test]
fn a_subagent_runs_its_own_turns_with_only_its_tools_one_result_comes_back_and_both_journals_verify() {
    if !common::test_home("a_subagent_runs_its_own_turns_with_only_its_tools_one_result_comes_back_and_both_journals_verify") { return; }
    let p = project("run", READER);
    let url = model(vec![call("c1", "agent", json!({"name": "helper", "task": "Read notes.txt."})),
                         call("k1", "edit", json!({"action": "view", "path": "notes.txt"})),
                         call("k2", "shell", json!({"command": "echo x > x.txt"})),
                         says("notes.txt says alpha."),
                         says("The helper read alpha.")]);
    let out = run(&p, &url, "free");
    assert_eq!(out.status.code(), Some(0), "{}", said(&out));
    let result = agent_result(&out);
    let text = result["output"].as_str().unwrap();
    assert_eq!(result["is_error"], false, "{text}");
    assert!(text.starts_with("notes.txt says alpha.\n[subagent helper: done, journal .nibux/sessions/"), "{text}");
    assert!(!p.join("x.txt").exists(), "shell is not one of the helper's tools: nothing ran");
    let child = text.split("journal ").nth(1).unwrap().trim_end_matches(']').to_string();
    let events: Vec<Value> = fs::read_to_string(p.join(&child)).unwrap().lines().map(|l| serde_json::from_str(l).unwrap()).collect();
    let header = &events[0]["data"]["header"];
    assert_eq!((header["subagent"]["name"].as_str(), header["subagent"]["call"].as_str(), header["model"].as_str()),
               (Some("helper"), Some("c1"), Some("small")), "{header}");
    assert_eq!(header["subagent"]["tools"], json!(["edit"]));
    let refused = events.iter().find(|e| e["data"]["call"] == "k2" && e["kind"] == "tool_result").unwrap();
    assert!(refused["data"]["output"].as_str().unwrap().contains("not one of this subagent's tools"), "{refused}");
    let parent = lines(&out).last().unwrap()["session"].as_str().unwrap().to_string();
    for journal in [parent, p.join(&child).display().to_string()] {
        let verified = nibux(&p, &["verify", &journal, "--approve", "free"]);
        assert_eq!(verified.status.code(), Some(0), "{journal}: {}", said(&verified));
    }
}

const WRITER: &str = "---\nname: helper\ndescription: Writes files\ntools: shell\nisolation: worktree\n---\nYou write files.\n";

#[test]
fn a_worktree_subagent_writes_in_its_kept_worktree_never_in_the_project_and_the_result_names_it() {
    if !common::test_home("a_worktree_subagent_writes_in_its_kept_worktree_never_in_the_project_and_the_result_names_it") { return; }
    let p = repository("kept", WRITER);
    let url = model(vec![call("c1", "agent", json!({"name": "helper", "task": "Write made.txt."})),
                         call("k1", "shell", json!({"command": WRITE_MADE})),
                         says("made.txt written."), says("Done.")]);
    let out = run(&p, &url, "free");
    assert_eq!(out.status.code(), Some(0), "{}", said(&out));
    let text = agent_result(&out)["output"].as_str().unwrap().to_string();
    assert!(text.contains("[worktree kept: ") && text.contains("made.txt"), "{text}");
    let worktree = PathBuf::from(text.split("[worktree kept: ").nth(1).unwrap().split(' ').next().unwrap());
    assert_eq!(fs::read_to_string(worktree.join("made.txt")).unwrap(), MADE);
    assert!(!p.join("made.txt").exists(), "the project is untouched");
    git(&p, &["worktree", "remove", "--force", worktree.to_str().unwrap()]);
}

#[test]
fn an_unchanged_worktree_is_removed_after_the_child() {
    if !common::test_home("an_unchanged_worktree_is_removed_after_the_child") { return; }
    let p = repository("removed", WRITER);
    let url = model(vec![call("c1", "agent", json!({"name": "helper", "task": "Look only."})), says("Nothing to do."), says("Done.")]);
    let out = run(&p, &url, "free");
    assert_eq!(out.status.code(), Some(0), "{}", said(&out));
    let text = agent_result(&out)["output"].as_str().unwrap().to_string();
    assert!(text.contains("[worktree removed: "), "{text}");
}

#[test]
fn a_worktree_in_a_project_that_is_not_a_repository_is_refused_by_name_and_no_child_runs() {
    if !common::test_home("a_worktree_in_a_project_that_is_not_a_repository_is_refused_by_name_and_no_child_runs") { return; }
    let p = project("not-git", WRITER);
    let url = model(vec![call("c1", "agent", json!({"name": "helper", "task": "Write."})), says("It could not run.")]);
    let out = run(&p, &url, "free");
    assert_eq!(out.status.code(), Some(0), "{}", said(&out));
    let result = agent_result(&out);
    assert_eq!(result["is_error"], true);
    assert!(result["output"].as_str().unwrap().contains("isolation: worktree needs a git repository"), "{result}");
    assert_eq!(fs::read_dir(p.join(".nibux/sessions")).unwrap().count(), 1, "the parent's journal only");
}

#[test]
fn in_the_default_mode_without_a_human_the_agent_call_asks_is_refused_and_says_how_to_allow_it() {
    if !common::test_home("in_the_default_mode_without_a_human_the_agent_call_asks_is_refused_and_says_how_to_allow_it") { return; }
    let p = project("ask", READER);
    let url = model(vec![call("c1", "agent", json!({"name": "helper", "task": "Read."})), says("I could not ask the helper.")]);
    let out = run(&p, &url, "default");
    assert_eq!(out.status.code(), Some(0), "{}", said(&out));
    let decision = lines(&out).into_iter().find(|e| e["event"] == "decision").unwrap();
    assert_eq!(decision["verdict"], "ask");
    assert!(decision["note"].as_str().unwrap().contains("--approve free would allow it"), "{decision}");
    assert!(agent_result(&out)["output"].as_str().unwrap().contains("refused"));
    assert_eq!(fs::read_dir(p.join(".nibux/sessions")).unwrap().count(), 1, "no child ran");
}

const SHELLER: &str = "---\nname: helper\ndescription: Runs commands\ntools: shell\n---\nYou run commands.\n";

/// Parent and child each try to write a file and to reach `port`, at `level`; which files were written.
fn write_and_connect(name: &str, level: &str, port: u16) -> (PathBuf, Vec<&'static str>) {
    let p = project(name, SHELLER);
    let attempt = |file: &str| json!({"command": write_then_connect(file, port)});
    let url = model(vec![call("c0", "shell", attempt("parent.txt")),
                         call("c1", "agent", json!({"name": "helper", "task": "Write and connect."})),
                         call("k1", "shell", attempt("child.txt")),
                         says("Tried."), says("Done.")]);
    let user = std::env::temp_dir().join(format!("nibux-agents-bin-{name}-home-{}", std::process::id()));
    let out = common::nibux_at_home(&p, &user).args(["exec", "Try.", "--base-url", &url, "--model", "scripted", "--approve", "free",
                                                     "--tools", "minimal", "--level", level, "--trust-project"]).output().unwrap();
    assert_eq!(out.status.code(), Some(0), "{}", said(&out));
    assert!(agent_result(&out)["output"].as_str().unwrap().contains("[subagent helper: done"), "{}", said(&out));
    let written = ["parent.txt", "child.txt"].into_iter().filter(|f| p.join(f).exists()).collect();
    (p, written)
}

/// A child runs under the parent's sandbox level and network, never a looser one.
#[test]
fn a_child_keeps_the_parents_read_only_level_and_isolated_network() {
    if !common::test_home("a_child_keeps_the_parents_read_only_level_and_isolated_network") {
        return;
    }
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let port = listener.local_addr().unwrap().port();
    let (_, written) = write_and_connect("level-ro", "read-only", port);
    assert!(written.is_empty(), "a write at the read-only level: {written:?}");
    assert!(listener.accept().is_err(), "a command reached 127.0.0.1:{port} with the network isolated");
    // RED control: at the project level, parent and child both write; the probe connects when nothing confines it.
    let (_, written) = write_and_connect("level-project", "project", port);
    assert_eq!(written, ["parent.txt", "child.txt"], "control: the project level writes in the project");
    assert!(system::connects_unconfined(port) && listener.accept().is_ok(), "control: unconfined, the probe connects");
}
