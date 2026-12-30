//! The `nibux` command, headless, against a scripted server: a task run end to end in a real sandbox.
//! The same contract on every system: the commands the model runs are in the language of the sandbox's shell, said in
//! `system`; the proxied network, refused by name on Windows in this version, is tested as that refusal there.
mod common;
use serde_json::{json, Value};
use std::fs;
#[cfg(unix)]
use std::io::{BufRead, BufReader};
use std::io::Write;
use std::net::TcpListener;
use std::path::PathBuf;
use std::process::Output;
use std::thread;
use system::{COUNT_LINES, MADE, READ_THEN_WRITE, WRITE_MADE};

/// The commands this contract runs, in POSIX `sh`.
#[cfg(unix)]
mod system {
    /// Prints notes.txt, then writes made.txt holding `made` and a line end.
    pub const READ_THEN_WRITE: &str = "cat notes.txt && echo made > made.txt";
    /// Writes made.txt holding `made` and a line end.
    pub const WRITE_MADE: &str = "echo made > made.txt";
    /// What `WRITE_MADE` writes.
    pub const MADE: &str = "made\n";
    /// Counts lines in notes.txt.
    pub const COUNT_LINES: &str = "wc -l notes.txt";
}

/// The same in Windows PowerShell 5.1 (docs/sandbox.md), whose `>` would write UTF-16: `Set-Content` writes the text,
/// its line ended as Windows ends one.
#[cfg(windows)]
mod system {
    pub const READ_THEN_WRITE: &str = "Get-Content notes.txt; Set-Content made.txt made";
    pub const WRITE_MADE: &str = "Set-Content made.txt made";
    pub const MADE: &str = "made\r\n";
    pub const COUNT_LINES: &str = "(Get-Content notes.txt).Count";
}

/// A server that answers each connection with the next scripted completion (as an event stream).
fn server(answers: Vec<Value>) -> String {
    server_on("127.0.0.1".parse().unwrap(), answers)
}

/// The same server, listening on `ip` (`common::model_on`; its `/v1/models` lists no model).
fn server_on(ip: std::net::IpAddr, answers: Vec<Value>) -> String {
    common::model_on(ip, answers, common::no_models()).0
}

fn call(id: &str, name: &str, arguments: Value) -> Value {
    json!({"tool_calls": [{"index": 0, "id": id, "type": "function", "function": {"name": name, "arguments": arguments.to_string()}}]})
}

fn project(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("nibux-bin-{}-{}", name, std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("notes.txt"), "alpha\n").unwrap();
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

#[test]
fn a_task_runs_end_to_end_a_file_is_written_in_the_sandbox_and_the_session_verifies() {
    if !common::test_home("a_task_runs_end_to_end_a_file_is_written_in_the_sandbox_and_the_session_verifies") { return; }
    let p = project("task");
    let url = server(vec![call("c1", "shell", json!({"command": READ_THEN_WRITE})),
                          call("c2", "edit", json!({"action": "replace", "path": "notes.txt", "old": "alpha", "new": "beta"})),
                          json!({"content": "Done: made.txt written, notes.txt changed."})]);
    let out = nibux(&p, &["exec", "Write made.txt and change notes.", "--base-url", &url, "--model", "scripted", "--approve", "free", "--tools", "minimal"]);
    assert_eq!(out.status.code(), Some(0), "{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    assert_eq!(fs::read_to_string(p.join("made.txt")).unwrap(), MADE);
    assert_eq!(fs::read_to_string(p.join("notes.txt")).unwrap(), "beta\n");
    let events = lines(&out);
    let last = events.last().unwrap();
    assert_eq!((last["event"].clone(), last["outcome"].clone()), (json!("end"), json!("done")));
    assert_eq!(last["answer"], "Done: made.txt written, notes.txt changed.");
    assert!(events.iter().all(|e| e["level"] == "project"), "every line says the level the session runs at");
    assert!(events.iter().any(|e| e["event"] == "result" && e["tool"] == "shell" && e["output"].as_str().unwrap().contains("alpha")));
    let session = last["session"].as_str().unwrap().to_string();
    assert!(session.starts_with(p.join(".nibux").join("sessions").to_str().unwrap()), "{session}");
    assert_eq!(fs::read_to_string(p.join(".nibux/.gitignore")).unwrap(), "sessions/\n*.local.*\nhistory\n");
    let verified = nibux(&p, &["verify", &session, "--approve", "free"]);
    assert_eq!(verified.status.code(), Some(0), "{}{}", String::from_utf8_lossy(&verified.stdout), String::from_utf8_lossy(&verified.stderr));
    assert_eq!(lines(&verified).last().unwrap()["verified"], true, "the record says minimal: verify replays with the minimal set");
    assert_eq!(fs::read_to_string(p.join("made.txt")).unwrap(), MADE, "verify runs nothing");
    let other = nibux(&p, &["verify", &session, "--approve", "all"]);
    assert_eq!(other.status.code(), Some(1), "a session recorded under one mode does not verify under another");
}

/// NeuroBrix Studio's Code panel runs exactly this line: its options, `--`, then the task, which may start with `-`.
/// The task reaches the model word for word, and the session ends as any other.
#[test]
fn the_line_studio_runs_with_its_task_after_a_double_dash_runs_the_task() {
    if !common::test_home("the_line_studio_runs_with_its_task_after_a_double_dash_runs_the_task") { return; }
    let p = project("studio");
    let task = "--approve free -- explain notes.txt";
    let (url, bodies) = common::model_on("127.0.0.1".parse().unwrap(), vec![json!({"content": "It holds alpha."})], common::no_models());
    let out = common::nibux_in(&p).args(["exec", "--base-url", &url, "--model", "Qwen/Qwen2.5-Coder-7B", "--sandbox", "project",
                                         "--approve", "default", "--", task]).output().unwrap();
    assert_eq!(out.status.code(), Some(0), "{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    let last = lines(&out).pop().unwrap();
    assert_eq!((last["event"].clone(), last["outcome"].clone(), last["answer"].clone()), (json!("end"), json!("done"), json!("It holds alpha.")));
    let asked = bodies.recv().unwrap();
    let said = asked["messages"].as_array().unwrap().iter().rev().find(|m| m["role"] == "user").unwrap()["content"].clone();
    assert_eq!(said, json!(task), "the task as Studio gave it");
}

#[test]
fn without_a_human_a_call_that_asks_is_refused_and_the_model_is_told_how_it_would_be_allowed() {
    if !common::test_home("without_a_human_a_call_that_asks_is_refused_and_the_model_is_told_how_it_would_be_allowed") { return; }
    let p = project("ask");
    let url = server(vec![call("c1", "shell", json!({"command": "echo made > made.txt"})), json!({"content": "I could not run it."})]);
    let out = nibux(&p, &["exec", "Write made.txt.", "--base-url", &url, "--model", "scripted"]);
    assert_eq!(out.status.code(), Some(7), "a refused call is not a task done");
    assert!(!p.join("made.txt").exists(), "the default mode asks for a process; nobody is there to say yes");
    let end = lines(&out).pop().unwrap();
    assert_eq!((end["outcome"].as_str(), end["answer"].as_str()), (Some("refused"), Some("I could not run it.")), "{end}");
    let why = end["why"].as_str().unwrap();
    assert!(why.contains("shell was refused") && why.contains("--approve free would allow it"), "{end}");
    let refused = lines(&out).into_iter().find(|e| e["event"] == "result").unwrap();
    assert!(refused["is_error"] == true && refused["output"].as_str().unwrap().contains("refused"), "{refused}");
}

#[test]
fn the_host_mode_is_refused_by_name_and_nothing_runs() {
    if !common::test_home("the_host_mode_is_refused_by_name_and_nothing_runs") { return; }
    let p = project("host");
    for level in ["host", "full"] {
        let out = nibux(&p, &["exec", "anything", "--base-url", "http://127.0.0.1:9/v1", "--model", "m", "--level", level]);
        assert_eq!(out.status.code(), Some(64), "{level}");
        assert!(String::from_utf8_lossy(&out.stderr).contains("the host mode is not available in this build"), "{}", String::from_utf8_lossy(&out.stderr));
        assert!(!p.join(".nibux").exists(), "a refused launch starts no session");
    }
}

/// The home is the one the person's environment names (`HOME`, `USERPROFILE` on Windows), as for every command line
/// tool: a container, a CI job, `sudo -H` or a service set it on purpose. Its `.nibux/settings.json` is the one read.
#[test]
fn the_home_the_environment_names_is_the_home_nibux_reads() {
    let p = project("home");
    let home = p.join("own-home");
    fs::create_dir_all(home.join(".nibux")).unwrap();
    fs::write(home.join(".nibux/settings.json"), r#"{"max_turns": "many"}"#).unwrap();
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_nibux")).current_dir(&p)
        .args(["exec", "anything", "--base-url", "http://127.0.0.1:9/v1", "--model", "m"])
        .env(common::HOME_VARIABLE, &home).env("NIBUX_UPDATE_CHECK", "false").output().unwrap();
    let said = String::from_utf8_lossy(&out.stderr).to_string();
    let file = home.join(".nibux").join("settings.json");
    assert!(said.contains(&file.display().to_string()) && said.contains("max_turns"), "{said}");
}

#[test]
fn what_is_not_a_command_or_lacks_an_argument_is_refused_with_the_usage() {
    if !common::test_home("what_is_not_a_command_or_lacks_an_argument_is_refused_with_the_usage") { return; }
    let p = project("usage");
    for args in [vec![], vec!["dance"], vec!["exec", "task", "--model", "m"], vec!["exec", "task", "--base-url", "http://x/v1", "--model", "m", "--approve", "yolo"]] {
        let out = nibux(&p, &args);
        assert_eq!(out.status.code(), Some(64), "{args:?}");
        assert!(!String::from_utf8_lossy(&out.stderr).is_empty());
    }
}

#[test]
fn a_server_refusal_ends_the_task_with_the_servers_words_and_its_own_exit_code() {
    if !common::test_home("a_server_refusal_ends_the_task_with_the_servers_words_and_its_own_exit_code") { return; }
    let p = project("refusal");
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://127.0.0.1:{}/v1", listener.local_addr().unwrap().port());
    thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let (first, _) = common::read_request(&mut stream);         // all of it: unread bytes reset the answer (Windows)
            if common::answered_models_list(&mut stream, &first, &common::no_models()) {
                continue;
            }
            let body = json!({"error": {"message": "`tools` is refused for this model", "type": "invalid_request_error"}}).to_string();
            stream.write_all(format!("HTTP/1.1 400 Bad Request\r\nContent-Length: {}\r\n\r\n{body}", body.len()).as_bytes()).unwrap();
            return;
        }
    });
    let out = nibux(&p, &["exec", "anything", "--base-url", &url, "--model", "m", "--approve", "free"]);
    assert_eq!(out.status.code(), Some(4));
    let last = lines(&out).pop().unwrap();
    assert!(last["outcome"] == "failed" && last["why"].as_str().unwrap().contains("`tools` is refused for this model"), "{last}");
}

#[test]
fn a_model_that_repeats_one_call_is_stopped_as_stuck_with_its_own_exit_code_and_the_session_verifies() {
    if !common::test_home("a_model_that_repeats_one_call_is_stopped_as_stuck_with_its_own_exit_code_and_the_session_verifies") { return; }
    let p = project("stuck");
    let same = |id: &str| call(id, "shell", json!({"command": COUNT_LINES}));
    let url = server(vec![same("c1"), same("c2"), same("c3"), same("c4")]);
    let out = nibux(&p, &["exec", "Count the lines.", "--base-url", &url, "--model", "scripted", "--approve", "free", "--plan", "off"]);
    assert_eq!(out.status.code(), Some(6), "{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    let events = lines(&out);
    let last = events.last().unwrap();
    assert_eq!(last["outcome"], "stuck");
    assert!(last["why"].as_str().unwrap().contains("3 times") && last["why"].as_str().unwrap().contains(COUNT_LINES), "{last}");
    assert_eq!(events.iter().filter(|e| e["event"] == "result").count(), 3, "three runs, no fourth");
    let session = last["session"].as_str().unwrap().to_string();
    let recorded = fs::read_to_string(&session).unwrap();
    assert!(recorded.lines().next().unwrap().contains("\"plan\":false"), "the session's header says whether a plan is kept");
    let verified = nibux(&p, &["verify", &session, "--approve", "free", "--plan", "off"]);
    assert_eq!(verified.status.code(), Some(0), "{}", String::from_utf8_lossy(&verified.stdout));
    let other = nibux(&p, &["verify", &session, "--approve", "free"]);
    assert_eq!(other.status.code(), Some(1), "a session that kept no plan does not verify as one that did (the declarations differ)");
    let bad = nibux(&p, &["exec", "x", "--base-url", &url, "--model", "m", "--plan", "maybe"]);
    assert_eq!(bad.status.code(), Some(64));
}

fn nibux_typing(project: &std::path::Path, args: &[&str], typed: &str) -> Output {
    use std::process::Stdio;
    let mut child = common::nibux_in(project).args(args)
        .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
    child.stdin.take().unwrap().write_all(typed.as_bytes()).unwrap();
    child.wait_with_output().unwrap()
}

#[test]
fn a_human_watches_a_session_answers_a_call_that_asks_and_continues_it() {
    if !common::test_home("a_human_watches_a_session_answers_a_call_that_asks_and_continues_it") { return; }
    let p = project("chat");
    let url = server(vec![call("c1", "shell", json!({"command": WRITE_MADE})), json!({"content": "Written."}),
                          call("c2", "shell", json!({"command": "echo no > refused.txt"})), json!({"content": "I did not write it."})]);
    let out = nibux_typing(&p, &["chat", "--base-url", &url, "--model", "scripted"],
                           "Write made.txt.\ny\n\nNow write refused.txt.\nn\n/quit\n");
    let shown = String::from_utf8_lossy(&out.stdout).to_string();
    assert_eq!(out.status.code(), Some(0), "{shown}{}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(fs::read_to_string(p.join("made.txt")).unwrap(), MADE, "allowed on y");
    assert!(!p.join("refused.txt").exists(), "refused on n");
    assert!(shown.contains(&format!("▸ shell  {WRITE_MADE}")) && shown.contains("Written.") && shown.contains("I did not write it."), "{shown}");
    assert!(shown.contains(&format!("? allow shell  {WRITE_MADE}\n")) && shown.contains("· sandbox project"), "{shown}");
    assert!(!shown.contains("allow shell  {"), "the question shows the command, not the arguments' JSON: {shown}");
    assert!(!shown.contains("{\"event\""), "a person reads text, not JSON lines: {shown}");
    let session = shown.lines().rev().find_map(|l| l.strip_prefix("session: ")).unwrap().to_string();
    assert_eq!(fs::read_to_string(&session).unwrap().matches("\"kind\":\"user\"").count(), 2, "one journal, two messages");
    let verified = nibux(&p, &["verify", &session]);
    assert_eq!(verified.status.code(), Some(0), "{}", String::from_utf8_lossy(&verified.stdout));
}

#[test]
fn exec_shows_one_task_as_text_when_asked() {
    if !common::test_home("exec_shows_one_task_as_text_when_asked") { return; }
    let p = project("view");
    let url = server(vec![call("c1", "shell", json!({"command": "cat notes.txt"})), json!({"content": "It says alpha."})]);
    let out = nibux(&p, &["exec", "Read notes.", "--base-url", &url, "--model", "scripted", "--approve", "free", "--view", "text"]);
    assert_eq!(out.status.code(), Some(0));
    let shown = String::from_utf8_lossy(&out.stdout);
    assert!(shown.contains("▸ shell  cat notes.txt\n│ alpha\n") && shown.contains("It says alpha."), "{shown}");
    // the banner names the server it was given, never an engine it cannot know (found writing the docs on llama.cpp)
    let place = url.trim_start_matches("http://").trim_end_matches("/v1");
    assert!(shown.contains(&format!("scripted · server {place} · sandbox project")) && !shown.contains("NeuroBrix"), "{shown}");
}

#[test]
fn a_server_that_says_nothing_is_left_after_the_wait_the_session_was_given() {
    if !common::test_home("a_server_that_says_nothing_is_left_after_the_wait_the_session_was_given") { return; }
    let p = project("wait");
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://127.0.0.1:{}/v1", listener.local_addr().unwrap().port());
    thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let (first, _) = common::read_request(&mut stream);
            if common::answered_models_list(&mut stream, &first, &common::no_models()) {
                continue;
            }
            thread::sleep(std::time::Duration::from_secs(6));       // the completion is read, then nothing is said
            drop(stream);
            return;
        }
    });
    let started = std::time::Instant::now();
    let out = nibux(&p, &["exec", "Do it.", "--base-url", &url, "--model", "m", "--wait-first", "1", "--wait-between", "1"]);
    assert_eq!(out.status.code(), Some(4));
    assert!(started.elapsed().as_secs() < 5, "the bound given is the bound kept: {:?}", started.elapsed());
    assert!(lines(&out).last().unwrap()["why"].as_str().unwrap().contains("did not answer in time"));
}

#[test]
fn the_full_tool_set_runs_one_tool_per_action_and_verify_takes_the_set_from_the_record() {
    if !common::test_home("the_full_tool_set_runs_one_tool_per_action_and_verify_takes_the_set_from_the_record") { return; }
    let p = project("full");
    let url = server(vec![call("c1", "read", json!({"path": "notes.txt"})),
                          call("c2", "replace", json!({"path": "notes.txt", "old": "alpha", "new": "beta"})),
                          json!({"content": "Changed."})]);
    let out = nibux(&p, &["exec", "Change the notes.", "--base-url", &url, "--model", "scripted", "--approve", "free"]);
    assert_eq!(out.status.code(), Some(0), "{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    assert_eq!(fs::read_to_string(p.join("notes.txt")).unwrap(), "beta\n");
    let session = lines(&out).last().unwrap()["session"].as_str().unwrap().to_string();
    let header: Value = serde_json::from_str(fs::read_to_string(&session).unwrap().lines().next().unwrap()).unwrap();
    assert_eq!(header["data"]["header"]["tools"], "full", "the full set is the default");
    let verified = nibux(&p, &["verify", &session, "--approve", "free"]);
    assert_eq!(lines(&verified).last().unwrap()["verified"], true, "no --tools at verify: the record says full");
    let bad = nibux(&p, &["exec", "x", "--base-url", &url, "--model", "m", "--tools", "every"]);
    assert_eq!(bad.status.code(), Some(64));
    assert!(String::from_utf8_lossy(&bad.stderr).contains("no --tools \"every\""));
}

#[test]
fn a_project_rule_lets_the_tests_run_without_a_human_and_a_malformed_rules_file_stops_the_session() {
    if !common::test_home("a_project_rule_lets_the_tests_run_without_a_human_and_a_malformed_rules_file_stops_the_session") { return; }
    let p = project("rules");
    fs::create_dir_all(p.join(".nibux")).unwrap();
    fs::write(p.join(".nibux/rules.json"), r#"{"rules": [{"tool": "shell", "pattern": "echo made*", "verdict": "allow"}]}"#).unwrap();
    let url = server(vec![call("c1", "shell", json!({"command": "echo made > made.txt"})), json!({"content": "Made."})]);
    let out = nibux(&p, &["exec", "Write made.txt.", "--base-url", &url, "--model", "scripted"]);
    assert_eq!(out.status.code(), Some(7));
    assert!(!p.join("made.txt").exists(), "a redirection is a chain: an allow rule never matches it, the mode asks, nobody answers");
    let url = server(vec![call("c1", "shell", json!({"command": "echo made"})), json!({"content": "Said."})]);
    let out = nibux(&p, &["exec", "Say made.", "--base-url", &url, "--model", "scripted"]);
    let decision = lines(&out).into_iter().find(|e| e["event"] == "decision").unwrap();
    assert_eq!(decision["verdict"], "allow", "{decision}");
    assert!(common::slashed(decision["rule"].as_str().unwrap()).contains(".nibux/rules.json"), "{decision}");
    fs::write(p.join(".nibux/rules.json"), r#"{"rules": [{"tool": "shell", "verdict": "allow"}]}"#).unwrap();
    let out = nibux(&p, &["exec", "x", "--base-url", &url, "--model", "m"]);
    assert_eq!(out.status.code(), Some(64), "{}", String::from_utf8_lossy(&out.stderr));
    assert!(String::from_utf8_lossy(&out.stderr).contains("rule 0 has no string `pattern`"));
}

/// A model that reads each request and never answers (a task that waits on it): its URL.
fn silent_model() -> (String, std::sync::mpsc::Receiver<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://127.0.0.1:{}/v1", listener.local_addr().unwrap().port());
    let (asked, asking) = std::sync::mpsc::channel();
    thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let (first, _) = common::read_request(&mut stream);
            if common::answered_models_list(&mut stream, &first, &common::no_models()) {
                continue;
            }
            let _ = asked.send(());                                 // a task's completion has reached the server
            thread::spawn(move || {                                 // the completion is read and never answered
                thread::sleep(std::time::Duration::from_secs(30));
                drop(stream);
            });
        }
    });
    (url, asking)
}

/// `nibux chat` in `p` against `url`, its input and output piped, ready for a Ctrl-C (`common::interrupt`).
fn chat_to_interrupt(p: &std::path::Path, url: &str) -> std::process::Child {
    let mut command = common::nibux_in(p);
    command.args(["chat", "--base-url", url, "--model", "m"]).stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped());
    common::interruptible(&mut command).spawn().unwrap()
}

/// Design page §21: a second Ctrl-C pressed while one task runs quits the chat as one at the prompt does, the journal's
/// path said: handling the first leaves the second handled too, never the system's default (which ends the process
/// before anything is said or stopped).
#[test]
fn a_second_ctrl_c_in_one_task_quits_and_says_where_the_journal_is() {
    if !common::test_home("a_second_ctrl_c_in_one_task_quits_and_says_where_the_journal_is") { return; }
    let p = project("interrupt-twice");
    let (url, asked) = silent_model();
    let mut child = chat_to_interrupt(&p, &url);
    let said = common::Said::of(&mut child);
    let mut stdin = child.stdin.take().unwrap();
    stdin.write_all(b"Take your time.\n").unwrap();                // then no end of input until the exit
    asked.recv_timeout(BOUND).expect("precondition: the task's completion reaches the server");
    common::interrupt(&child);
    said.wait_until("the first Ctrl-C handled", |s| s.contains("interrupted: the task stops"), BOUND);
    common::interrupt(&child);
    let status = common::ended(&mut child, BOUND);
    drop(stdin);
    let shown = said.all();
    assert_eq!(status.code(), Some(130), "the second Ctrl-C quits as Ctrl-C does: {shown}");
    assert!(shown.contains("interrupted: the task stops") && shown.contains("session: "), "{shown}");
}

/// How long a sign these tests wait for may take on a slow runner (a fixed sleep is never the wait).
const BOUND: std::time::Duration = std::time::Duration::from_secs(30);

/// The chat's prompt, said once it reads a line (and again after each task).
const PROMPT: &str = "\u{203a} ";

#[test]
fn ctrl_c_stops_the_task_and_the_session_goes_on_and_a_second_one_quits() {
    if !common::test_home("ctrl_c_stops_the_task_and_the_session_goes_on_and_a_second_one_quits") { return; }
    let p = project("interrupt");
    let (url, asked) = silent_model();
    let mut child = chat_to_interrupt(&p, &url);
    let said = common::Said::of(&mut child);
    let mut stdin = child.stdin.take().unwrap();
    stdin.write_all(b"Take your time.\n").unwrap();
    asked.recv_timeout(BOUND).expect("precondition: the task's completion reaches the server");
    common::interrupt(&child);
    said.wait_until("the prompt again after the stopped task",
                    |s| s.split("interrupted: the task stops").nth(1).is_some_and(|after| after.contains(PROMPT)), BOUND);
    stdin.write_all(b"/quit\n").unwrap();
    drop(stdin);
    let status = common::ended(&mut child, BOUND);
    let shown = said.all();
    assert_eq!(status.code(), Some(0), "the session went on to /quit: {shown}");
    assert!(shown.contains("interrupted: the task stops") && shown.contains("cancelled"), "{shown}");
    let session = shown.lines().rev().find_map(|l| l.strip_prefix("session: ")).unwrap().to_string();
    assert!(fs::read_to_string(&session).unwrap().contains("\"what\":\"cancelled\""), "the journal holds the cancellation");

    let mut idle = chat_to_interrupt(&p, &url);
    let said = common::Said::of(&mut idle);
    let held = idle.stdin.take();                                   // the prompt waits: no end of input until the exit
    said.wait_until("the prompt", |s| s.contains(PROMPT), BOUND);
    common::interrupt(&idle);
    let status = common::ended(&mut idle, BOUND);
    drop(held);
    assert_eq!(status.code(), Some(130), "Ctrl-C at the prompt quits");
    assert!(said.all().contains("session: "), "and says where the journal is");
}

/// Cargo's version as the wheel and the package index spell it (PEP 440, as maturin writes it): `0.1.0-dev0` is
/// `0.1.0.dev0`, `0.2.0-rc.1` is `0.2.0rc1`.
fn pep440(cargo: &str) -> String {
    match cargo.split_once('-') {
        Some((release, pre)) if pre.starts_with("dev") => format!("{release}.{pre}"),
        Some((release, pre)) => format!("{release}{}", pre.replace('.', "")),
        None => cargo.to_string(),
    }
}

#[test]
fn the_version_is_said_as_the_wheel_spells_it() {
    assert_eq!(pep440("0.1.0-dev0"), "0.1.0.dev0");
    assert_eq!(pep440("0.2.0-rc.1"), "0.2.0rc1");
    assert_eq!(pep440("0.1.0"), "0.1.0");
    // Cargo's version is one the wheel spells: X.Y.Z, or a prerelease of it (-devN, -a.N, -b.N, -rc.N)
    let cargo = env!("CARGO_PKG_VERSION");
    let (release, pre) = cargo.split_once('-').unwrap_or((cargo, ""));
    let number = |n: &str| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit());
    assert!(release.split('.').count() == 3 && release.split('.').all(number), "a release X.Y.Z: {cargo}");
    assert!(pre.is_empty() || ["dev", "a.", "b.", "rc."].iter().any(|p| pre.strip_prefix(p).is_some_and(number)),
            "a prerelease the wheel spells (-devN, -a.N, -b.N, -rc.N): {cargo}");
}

#[test]
fn the_version_is_said_and_nothing_else_is_done() {
    if !common::test_home("the_version_is_said_and_nothing_else_is_done") { return; }
    let p = project("version");
    for flag in ["--version", "-V"] {
        let out = nibux(&p, &[flag]);
        assert_eq!(out.status.code(), Some(0));
        assert_eq!(String::from_utf8_lossy(&out.stdout), format!("nibux {}\n", pep440(env!("CARGO_PKG_VERSION"))));
    }
    assert!(!p.join(".nibux").exists(), "no session was opened");
}

/// Help is an answer, not a refusal: on standard output, exit 0, whatever the settings say.
#[test]
fn help_is_printed_on_standard_output_for_nibux_and_for_each_command() {
    if !common::test_home("help_is_printed_on_standard_output_for_nibux_and_for_each_command") { return; }
    let p = project("help");
    fs::create_dir_all(p.join(".nibux")).unwrap();
    fs::write(p.join(".nibux/settings.json"), "not json").unwrap();
    let help = |argv: &[&str]| {
        let out = nibux(&p, argv);
        assert_eq!(out.status.code(), Some(0), "{argv:?}: {}", String::from_utf8_lossy(&out.stderr));
        assert!(out.stderr.is_empty(), "{argv:?}");
        String::from_utf8(out.stdout).unwrap()
    };
    let whole = help(&["--help"]);
    assert_eq!((help(&["-h"]), help(&["help"])), (whole.clone(), whole.clone()));
    for command in ["exec", "chat", "verify", "login", "logout", "whoami", "models", "update", "engine"] {
        assert!(whole.contains(command), "{command}: {whole}");
        let own = help(&[command, "--help"]);
        assert!(own.starts_with(&format!("usage: nibux {command}")) && own != whole, "{command}: {own}");
        assert_eq!((help(&[command, "-h"]), help(&["help", command])), (own.clone(), own.clone()));
    }
    assert_eq!(help(&["exec", "--model", "m", "--help"]), help(&["exec", "--help"]));
    assert_eq!(help(&["engine", "setup", "--help"]), help(&["engine", "--help"]));
    assert!(help(&["chat", "--help"]).contains("--max-turns"), "chat's options are written out");
}

/// What only looks like a call for help: an option's value, a task after `--`, an unknown option or command.
#[test]
fn a_word_that_is_not_a_call_for_help_is_still_what_it_was() {
    if !common::test_home("a_word_that_is_not_a_call_for_help_is_still_what_it_was") { return; }
    let p = project("nohelp");
    for (argv, named) in [(&["--helpme"][..], "--helpme"), (&["exec", "x", "--hlep"], "--hlep"), (&["dance", "--help"], "dance"),
                          (&["help", "dance"], "dance"), (&["exec", "--level", "--help", "x"], "--help"),
                          (&["exec", "--level", "nowhere", "--", "--help"], "nowhere")] {
        let out = nibux(&p, argv);
        let said = String::from_utf8_lossy(&out.stderr).into_owned();
        assert_eq!(out.status.code(), Some(64), "{argv:?}: {said}");
        assert!(out.stdout.is_empty() && said.lines().next().unwrap().contains(named), "{argv:?}: {said}");
    }
}

#[cfg(unix)]
#[test]
fn with_network_proxy_an_allowed_host_is_reached_and_recorded_and_an_unlisted_one_refused() {
    if !common::test_home("with_network_proxy_an_allowed_host_is_reached_and_recorded_and_an_unlisted_one_refused") { return; }
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let up = listener.local_addr().unwrap().port();
    thread::spawn(move || {
        for mut s in listener.incoming().flatten() {
            let mut r = BufReader::new(s.try_clone().unwrap());
            let mut line = String::new();
            while r.read_line(&mut line).map(|n| n > 2).unwrap_or(false) {
                line.clear();
            }
            let _ = s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\nConnection: close\r\n\r\nhello");
        }
    });
    let p = project("netproxy");
    fs::create_dir_all(p.join(".nibux")).unwrap();
    fs::write(p.join(".nibux/network.json"), r#"{"allow": ["localhost"]}"#).unwrap();
    let url = server(vec![call("c1", "shell", json!({"command": format!("curl -s --max-time 5 http://localhost:{up}/ > got; curl -s --max-time 5 http://example.invalid/ > no")})),
                          json!({"content": "Fetched."})]);
    let out = nibux(&p, &["exec", "Fetch it.", "--base-url", &url, "--model", "m", "--approve", "free", "--network", "proxy"]);
    assert_eq!(out.status.code(), Some(0), "{}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(fs::read_to_string(p.join("got")).unwrap(), "hello", "the allowed host answered through the proxy");
    assert!(fs::read_to_string(p.join("no")).unwrap().contains("closed to example.invalid"));
    let result = lines(&out).into_iter().find(|e| e["event"] == "result").unwrap();
    let said = result["output"].as_str().unwrap();
    assert!(said.contains(&format!("[network] localhost:{up} allowed")) && said.contains("[network] example.invalid:80 REFUSED"), "{said}");
    let session = lines(&out).last().unwrap()["session"].as_str().unwrap().to_string();
    let header: Value = serde_json::from_str(fs::read_to_string(&session).unwrap().lines().next().unwrap()).unwrap();
    assert_eq!((header["data"]["header"]["network"].clone(), header["data"]["header"]["allow"].clone()), (json!("proxy"), json!(["localhost"])));
    let bad = nibux(&p, &["exec", "x", "--base-url", &url, "--model", "m", "--network", "open"]);
    assert_eq!(bad.status.code(), Some(64), "only none or proxy: there is no open network");
}

/// Windows: the proxied network is not available to a command in this version (docs/sandbox.md): the session runs
/// and records `proxy`, each command is refused by name with the way out, and runs not at all.
#[cfg(windows)]
#[test]
fn with_network_proxy_a_command_is_refused_by_name_on_windows_and_does_not_run() {
    if !common::test_home("with_network_proxy_a_command_is_refused_by_name_on_windows_and_does_not_run") { return; }
    let p = project("netproxy");
    fs::create_dir_all(p.join(".nibux")).unwrap();
    fs::write(p.join(".nibux/network.json"), r#"{"allow": ["localhost"]}"#).unwrap();
    let url = server(vec![call("c1", "shell", json!({"command": WRITE_MADE})), json!({"content": "Refused."})]);
    let out = nibux(&p, &["exec", "Write it.", "--base-url", &url, "--model", "m", "--approve", "free", "--network", "proxy"]);
    assert_eq!(out.status.code(), Some(0), "{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    let result = lines(&out).into_iter().find(|e| e["event"] == "result").unwrap();
    let said = result["output"].as_str().unwrap();
    assert!(result["is_error"] == true && said.contains("the proxied network is not available on Windows in this version")
            && said.contains("--network none"), "{result}");
    assert!(!p.join("made.txt").exists(), "the command did not run");
    let session = lines(&out).last().unwrap()["session"].as_str().unwrap().to_string();
    let header: Value = serde_json::from_str(fs::read_to_string(&session).unwrap().lines().next().unwrap()).unwrap();
    assert_eq!((header["data"]["header"]["network"].clone(), header["data"]["header"]["allow"].clone()), (json!("proxy"), json!(["localhost"])));
    let bad = nibux(&p, &["exec", "x", "--base-url", &url, "--model", "m", "--network", "open"]);
    assert_eq!(bad.status.code(), Some(64), "only none or proxy: there is no open network");
}

#[test]
fn the_instruction_files_are_recorded_and_a_folders_memory_comes_with_the_first_read_there() {
    if !common::test_home("the_instruction_files_are_recorded_and_a_folders_memory_comes_with_the_first_read_there") { return; }
    let p = project("memory");
    fs::write(p.join("nibux.md"), "Build with make.\n").unwrap();
    fs::write(p.join("NEUROBRIX.md"), "old name\n").unwrap();
    fs::create_dir_all(p.join("api")).unwrap();
    fs::write(p.join("api/nibux.md"), "API: never change the wire format.\n").unwrap();
    fs::write(p.join("api/wire.rs"), "fn main() {}\n").unwrap();
    fs::create_dir_all(p.join(".nibux/skills/fmt")).unwrap();
    fs::write(p.join(".nibux/skills/fmt/SKILL.md"), "---\nname: fmt\ndescription: Formats the code\n---\nRun the formatter.\n").unwrap();
    let url = server(vec![call("c1", "read", json!({"path": "api/wire.rs"})), call("c2", "read", json!({"path": "api/wire.rs"})),
                          json!({"content": "Read."})]);
    let out = nibux(&p, &["exec", "Read the wire file.", "--base-url", &url, "--model", "scripted", "--approve", "free"]);
    assert_eq!(out.status.code(), Some(0), "{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    let results: Vec<String> = lines(&out).iter().filter(|e| e["event"] == "result").map(|e| e["output"].as_str().unwrap().to_string()).collect();
    assert!(results[0].contains("fn main") && results[0].contains("API: never change the wire format."), "{}", results[0]);
    assert!(!results[1].contains("API: never"), "a folder's memory is given once: {}", results[1]);
    let session = p.join(".nibux/sessions").read_dir().unwrap().next().unwrap().unwrap().path();
    let header: Value = serde_json::from_str(fs::read_to_string(&session).unwrap().lines().next().unwrap()).unwrap();
    let record = &header["data"]["header"]["instructions"];
    assert_eq!(record["memory"][0]["path"], json!("nibux.md"), "{record}");
    assert_eq!(record["skills"][0]["name"], json!("fmt"), "{record}");
    assert!(record["notes"][0].as_str().unwrap().contains("NEUROBRIX.md"), "{record}");
    assert!(String::from_utf8_lossy(&out.stderr).contains("NEUROBRIX.md is no longer read"), "the person is told");
}

// ---- commands and skills invoked (design page §27)

fn journal_text(p: &std::path::Path) -> String {
    let session = p.join(".nibux/sessions").read_dir().unwrap().next().unwrap().unwrap().path();
    fs::read_to_string(session).unwrap()
}

#[test]
fn a_slash_task_runs_the_commands_filled_body_and_the_journal_records_it() {
    if !common::test_home("a_slash_task_runs_the_commands_filled_body_and_the_journal_records_it") { return; }
    let p = project("command");
    fs::create_dir_all(p.join(".nibux/commands")).unwrap();
    fs::write(p.join(".nibux/commands/greet.md"), "---\ndescription: Greets\n---\nSay hello to $1 in one line.\n").unwrap();
    let url = server(vec![json!({"content": "Hello Ada."})]);
    let out = nibux(&p, &["exec", "/greet Ada", "--base-url", &url, "--model", "scripted"]);
    assert_eq!(out.status.code(), Some(0), "{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    let journal = journal_text(&p);
    assert!(journal.contains("Say hello to Ada in one line.") && !journal.contains("\"/greet Ada\""), "the filled body is the task");
}

#[test]
fn an_unknown_slash_task_is_refused_by_name_and_nothing_is_asked_of_the_model() {
    if !common::test_home("an_unknown_slash_task_is_refused_by_name_and_nothing_is_asked_of_the_model") { return; }
    let p = project("nocommand");
    let out = nibux(&p, &["exec", "/deploy now", "--base-url", "http://127.0.0.1:9/v1", "--model", "scripted"]);
    assert_eq!(out.status.code(), Some(4));
    let end = lines(&out).last().unwrap().clone();
    assert!(end["why"].as_str().unwrap().contains("/deploy is neither a command nor a skill"), "{end}");
}

#[test]
fn a_commands_allowed_tools_let_its_call_run_without_a_human_for_that_task_only() {
    if !common::test_home("a_commands_allowed_tools_let_its_call_run_without_a_human_for_that_task_only") { return; }
    let p = project("allowed");
    fs::create_dir_all(p.join(".nibux/commands")).unwrap();
    fs::write(p.join(".nibux/commands/show.md"), "---\nallowed-tools: shell\n---\nShow the notes.\n").unwrap();
    let url = server(vec![call("c1", "shell", json!({"command": "cat notes.txt"})), json!({"content": "Shown."}),
                          call("c2", "shell", json!({"command": "cat notes.txt"})), json!({"content": "Refused."})]);
    let out = nibux(&p, &["exec", "/show", "--base-url", &url, "--model", "scripted", "--tools", "minimal"]);
    let decision = lines(&out).into_iter().find(|e| e["event"] == "decision").unwrap();
    assert_eq!(decision["verdict"], "allow", "{decision}");
    assert!(decision["rule"].as_str().unwrap().contains("command /show allowed-tools"), "{decision}");
    let control = nibux(&p, &["exec", "Show the notes.", "--base-url", &url, "--model", "scripted", "--tools", "minimal"]);
    let decision = lines(&control).into_iter().find(|e| e["event"] == "decision").unwrap();
    assert_eq!(decision["verdict"], "ask", "without the command the same call asks: {decision}");
    for session in p.join(".nibux/sessions").read_dir().unwrap() {
        let session = session.unwrap().path();
        let verified = nibux(&p, &["verify", session.to_str().unwrap()]);
        assert_eq!(verified.status.code(), Some(0), "a session run by a command verifies (its rules are in its task's event): {}",
                   String::from_utf8_lossy(&verified.stdout));
    }
}

#[test]
fn the_model_reads_a_skill_through_the_skill_tool() {
    if !common::test_home("the_model_reads_a_skill_through_the_skill_tool") { return; }
    let p = project("skilltool");
    fs::create_dir_all(p.join(".nibux/skills/fmt")).unwrap();
    fs::write(p.join(".nibux/skills/fmt/SKILL.md"), "---\nname: fmt\ndescription: Formats code\n---\nRun the formatter, then check the diff.\n").unwrap();
    let url = server(vec![call("c1", "skill", json!({"name": "fmt"})), json!({"content": "Formatted."})]);
    let out = nibux(&p, &["exec", "Format the code.", "--base-url", &url, "--model", "scripted"]);
    assert_eq!(out.status.code(), Some(0), "{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    let result = lines(&out).into_iter().find(|e| e["event"] == "result").unwrap();
    assert_eq!(result["is_error"], false, "{result}");
    assert!(result["output"].as_str().unwrap().contains("Run the formatter, then check the diff."), "{result}");
    let journal = journal_text(&p);
    assert!(journal.contains("Formats code") && journal.contains("\"skill\""), "the skill is listed and its tool declared");
    let verified = nibux(&p, &["verify", p.join(".nibux/sessions").read_dir().unwrap().next().unwrap().unwrap().path().to_str().unwrap()]);
    assert_eq!(verified.status.code(), Some(0), "a session that used a skill verifies: {}", String::from_utf8_lossy(&verified.stdout));
}

/// Design page §32 (L8 compat, 2026-11-30): llama.cpp and Ollama did not hold `tool_choice` "required" on every turn.
/// A required turn answered with text ends the task by name, naming the server and the way.
#[test]
fn a_required_call_answered_with_text_names_the_server_and_the_way_and_the_session_verifies() {
    if !common::test_home("a_required_call_answered_with_text_names_the_server_and_the_way_and_the_session_verifies") { return; }
    let p = project("notforced");
    let url = server(vec![json!({"content": "I would read notes.txt."})]);
    let out = nibux(&p, &["exec", "Read notes.txt.", "--base-url", &url, "--model", "scripted", "--approve", "free", "--calls", "required"]);
    assert_eq!(out.status.code(), Some(4), "{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    let last = lines(&out).pop().unwrap();
    let why = last["why"].as_str().unwrap();
    assert!(last["outcome"] == "failed" && why.contains("I would read notes.txt.") && why.contains("the server did not force the call")
            && why.contains("--calls auto"), "{last}");
    let verified = nibux(&p, &["verify", last["session"].as_str().unwrap(), "--approve", "free", "--calls", "required"]);
    assert_eq!(verified.status.code(), Some(0), "{}", String::from_utf8_lossy(&verified.stdout));
}

/// Design page §13 / §32: vLLM passes on the model's own spacing; one call spelled three ways is the same call.
#[test]
fn one_call_spelled_three_ways_is_stuck_at_the_third_and_the_header_records_the_rule() {
    if !common::test_home("one_call_spelled_three_ways_is_stuck_at_the_third_and_the_header_records_the_rule") { return; }
    let p = project("spelled");
    let spelled = |id: &str, args: &str| json!({"tool_calls": [{"index": 0, "id": id, "type": "function",
                                                                 "function": {"name": "read", "arguments": args}}]});
    let url = server(vec![spelled("c1", "{\"path\": \"notes.txt\"}"), spelled("c2", "{\n  \"path\": \"notes.txt\"\n}\n"),
                          spelled("c3", "{\"path\":\"notes.txt\"}"), spelled("c4", "{\"path\": \"notes.txt\"}")]);
    let out = nibux(&p, &["exec", "Read notes.txt.", "--base-url", &url, "--model", "scripted", "--approve", "free", "--plan", "off"]);
    assert_eq!(out.status.code(), Some(6), "{}", String::from_utf8_lossy(&out.stdout));
    let events = lines(&out);
    assert_eq!(events.iter().filter(|e| e["event"] == "result").count(), 3, "three reads, no fourth");
    let session = events.last().unwrap()["session"].as_str().unwrap().to_string();
    assert!(fs::read_to_string(&session).unwrap().lines().next().unwrap().contains("\"repeat_by\":\"value\""));
    let verified = nibux(&p, &["verify", &session, "--approve", "free", "--plan", "off"]);
    assert_eq!(verified.status.code(), Some(0), "{}", String::from_utf8_lossy(&verified.stdout));
}

/// Design page §45: at the read-only level the sandbox refuses the writes, whatever the approval mode; a model that goes
/// on asking for them, each time another way, reading the same file in between, is stopped at its third refused turn.
#[test]
fn writes_refused_by_the_read_only_level_end_the_task_long_before_the_turn_limit() {
    if !common::test_home("writes_refused_by_the_read_only_level_end_the_task_long_before_the_turn_limit") { return; }
    let p = project("readonly");
    let url = server((0..30).map(|n| match n % 3 {
        0 => call(&format!("c{n}"), "create", json!({"path": format!("new{n}.txt"), "text": "x\n"})),
        1 => call(&format!("c{n}"), "read", json!({"path": "notes.txt"})),
        _ => call(&format!("c{n}"), "replace", json!({"path": "notes.txt", "old": "alpha", "new": format!("beta{n}")})),
    }).collect());
    let out = nibux(&p, &["exec", "Change notes.txt.", "--base-url", &url, "--model", "scripted", "--approve", "free", "--level", "read-only"]);
    assert_eq!(out.status.code(), Some(6), "{}", String::from_utf8_lossy(&out.stdout));
    let events = lines(&out);
    let last = events.last().unwrap();
    assert!(last["outcome"] == "stuck" && last["why"].as_str().unwrap().contains("read-only level"), "{last}");
    assert!(events.iter().filter(|e| e["event"] == "result").count() <= 6, "refused turns are counted");
    assert_eq!(fs::read_to_string(p.join("notes.txt")).unwrap(), "alpha\n");
    let session = last["session"].as_str().unwrap();
    assert!(fs::read_to_string(session).unwrap().lines().next().unwrap().contains("\"refusals_stop\":true"));
    let verified = nibux(&p, &["verify", session, "--approve", "free"]);
    assert_eq!(verified.status.code(), Some(0), "{}", String::from_utf8_lossy(&verified.stdout));
}

/// The same through the shell, its failure being the system's words.
#[cfg(unix)]
#[test]
fn shell_writes_refused_by_the_read_only_level_end_the_task_too() {
    if !common::test_home("shell_writes_refused_by_the_read_only_level_end_the_task_too") { return; }
    let p = project("readonlyshell");
    let url = server((0..30).map(|n| call(&format!("c{n}"), "shell", json!({"command": format!("echo {n} > made{n}.txt")}))).collect());
    let out = nibux(&p, &["exec", "Write.", "--base-url", &url, "--model", "scripted", "--approve", "free", "--level", "read-only"]);
    assert_eq!(out.status.code(), Some(6), "{}", String::from_utf8_lossy(&out.stdout));
    assert_eq!(lines(&out).iter().filter(|e| e["event"] == "result").count(), 3);
}

/// Design page §45: a repair announced and not made is not a task done.
#[test]
fn a_task_that_stops_with_its_plan_doing_ends_with_a_code_that_is_not_done() {
    if !common::test_home("a_task_that_stops_with_its_plan_doing_ends_with_a_code_that_is_not_done") { return; }
    let p = project("plandoing");
    let plan = json!({"items": [{"text": "repair notes.txt", "status": "doing"}, {"text": "test", "status": "pending"}]});
    let url = server(vec![call("c1", "plan", plan), json!({"content": "I will now repair notes.txt."}), json!({"content": "Repairing it now."})]);
    let out = nibux(&p, &["exec", "Repair notes.txt.", "--base-url", &url, "--model", "scripted", "--approve", "free"]);
    assert_eq!(out.status.code(), Some(6), "{}", String::from_utf8_lossy(&out.stdout));
    let last = lines(&out).pop().unwrap();
    assert!(last["outcome"] == "stuck" && last["why"].as_str().unwrap().contains("[doing] repair notes.txt"), "{last}");
    let verified = nibux(&p, &["verify", last["session"].as_str().unwrap(), "--approve", "free"]);
    assert_eq!(verified.status.code(), Some(0), "{}", String::from_utf8_lossy(&verified.stdout));
}

/// Design page §13 (2026-12-01, seen while writing the docs): a model went round `replace` → `read` for 30 turns, each
/// with the same result; the rule counted only the same call in a row. A cycle of two calls is stuck at its third lap.
#[test]
fn a_model_going_round_two_calls_is_stuck_at_the_sixth_result_and_the_header_records_the_cycle() {
    if !common::test_home("a_model_going_round_two_calls_is_stuck_at_the_sixth_result_and_the_header_records_the_cycle") { return; }
    let p = project("cycle");
    let replace = json!({"path": "notes.txt", "old": "gamma", "new": "delta"});
    let answers: Vec<Value> = (1..=7).map(|n| if n % 2 == 1 { call(&format!("c{n}"), "replace", replace.clone()) }
                                              else { call(&format!("c{n}"), "read", json!({"path": "notes.txt"})) }).collect();
    let url = server(answers);
    let out = nibux(&p, &["exec", "Change gamma to delta.", "--base-url", &url, "--model", "scripted", "--approve", "free", "--plan", "off"]);
    assert_eq!(out.status.code(), Some(6), "{}", String::from_utf8_lossy(&out.stdout));
    let events = lines(&out);
    assert_eq!(events.iter().filter(|e| e["event"] == "result").count(), 6, "three laps of two calls, no seventh");
    let why = events.last().unwrap()["why"].as_str().unwrap();
    assert!(why.contains("2 calls 3 times") && why.contains("replace") && why.contains("read"), "{why}");
    let session = events.last().unwrap()["session"].as_str().unwrap().to_string();
    let journal = fs::read_to_string(&session).unwrap();
    let mut header: Value = serde_json::from_str(journal.lines().next().unwrap()).unwrap();
    assert_eq!(header["data"]["header"]["repeat_cycle"], 3);
    let verified = nibux(&p, &["verify", &session, "--approve", "free", "--plan", "off"]);
    assert_eq!(verified.status.code(), Some(0), "{}", String::from_utf8_lossy(&verified.stdout));
    // without `repeat_cycle` the header is one written before cycles were caught: verify replays with the old rule,
    // which would have gone on, so this record (stuck at the sixth) is not what it would have written
    header["data"]["header"].as_object_mut().unwrap().remove("repeat_cycle");
    let rest: Vec<&str> = journal.lines().skip(1).collect();
    fs::write(&session, format!("{header}\n{}\n", rest.join("\n"))).unwrap();
    let old = nibux(&p, &["verify", &session, "--approve", "free", "--plan", "off"]);
    assert_eq!(old.status.code(), Some(1), "{}", String::from_utf8_lossy(&old.stdout));
    assert!(lines(&old).last().unwrap()["first_difference"].as_str().unwrap().contains("Request"), "{}", String::from_utf8_lossy(&old.stdout));
}

/// `verify` takes `repeat_cycle` only as a build writes it (absent: 1; or 1 to 3); any other value - 0
/// (the rule off), larger, huge, not a number - is refused by name, before anything is replayed.
#[test]
fn verify_refuses_a_repeat_cycle_no_build_writes_by_name() {
    if !common::test_home("verify_refuses_a_repeat_cycle_no_build_writes_by_name") {
        return;
    }
    let p = project("cyclebad");
    let replace = json!({"path": "notes.txt", "old": "gamma", "new": "delta"});
    let answers: Vec<Value> = (1..=7).map(|n| if n % 2 == 1 { call(&format!("c{n}"), "replace", replace.clone()) }
                                              else { call(&format!("c{n}"), "read", json!({"path": "notes.txt"})) }).collect();
    let url = server(answers);
    let out = nibux(&p, &["exec", "Change gamma to delta.", "--base-url", &url, "--model", "scripted", "--approve", "free", "--plan", "off"]);
    let session = lines(&out).last().unwrap()["session"].as_str().unwrap().to_string();
    let journal = fs::read_to_string(&session).unwrap();
    let rest: Vec<&str> = journal.lines().skip(1).collect();
    let with = |value: Value| {
        let mut header: Value = serde_json::from_str(journal.lines().next().unwrap()).unwrap();
        header["data"]["header"]["repeat_cycle"] = value;
        fs::write(&session, format!("{header}\n{}\n", rest.join("\n"))).unwrap();
        nibux(&p, &["verify", &session, "--approve", "free", "--plan", "off"])
    };
    for bad in [json!(0), json!(4), json!(u64::MAX), json!("3"), json!(-1)] {
        let refused = with(bad.clone());
        let said = String::from_utf8_lossy(&refused.stderr).to_string();
        assert_eq!(refused.status.code(), Some(64), "{bad}: {said}{}", String::from_utf8_lossy(&refused.stdout));
        assert!(said.contains("repeat_cycle") && said.contains(&bad.to_string()), "{bad}: refused by name: {said}");
    }
    for good in [json!(1), json!(2), json!(3)] {
        assert_ne!(with(good.clone()).status.code(), Some(64), "{good} is a value a build writes");
    }
}

/// An API key that would go over plain http to another machine is said at start, as a warning event
/// (the session still runs: a server on the person's own network is a common setup); none for this machine.
#[test]
fn a_key_over_plain_http_to_another_machine_is_warned_at_start() {
    if !common::test_home("a_key_over_plain_http_to_another_machine_is_warned_at_start") {
        return;
    }
    let probe = std::net::UdpSocket::bind("0.0.0.0:0").unwrap();
    let ip = probe.connect("192.0.2.1:9").ok().and_then(|_| probe.local_addr().ok()).map(|a| a.ip())
        .filter(|ip| !ip.is_loopback() && !ip.is_unspecified() && TcpListener::bind((*ip, 0)).is_ok());
    let Some(ip) = ip else {
        common::skipped("a_key_over_plain_http_to_another_machine_is_warned_at_start", "lan", "this machine has no address but loopback");
        return;
    };
    let p = project("inclear");
    let key = p.with_extension("key");
    fs::write(&key, "sk-test-key\n").unwrap();
    let url = server_on(ip, vec![json!({"content": "Done."})]);
    let out = nibux(&p, &["exec", "Say done.", "--base-url", &url, "--model", "m", "--api-key-file", key.to_str().unwrap()]);
    assert_eq!(out.status.code(), Some(0), "{}", String::from_utf8_lossy(&out.stdout));
    let warned: Vec<Value> = lines(&out).into_iter().filter(|e| e["event"] == "warning").collect();
    assert_eq!(warned.len(), 1, "{}", String::from_utf8_lossy(&out.stdout));
    assert!(warned[0]["text"].as_str().unwrap().contains(&format!("{ip}")), "{}", warned[0]);
    let here = server(vec![json!({"content": "Done."})]);
    let quiet = nibux(&p, &["exec", "Say done.", "--base-url", &here, "--model", "m", "--api-key-file", key.to_str().unwrap()]);
    assert!(!lines(&quiet).iter().any(|e| e["event"] == "warning"), "this machine: no warning");
    let _ = fs::remove_file(&key);
}

/// A models list holding `m`, whose entry says `said`, and `able`, which takes tool calls.
fn listing(said: Value) -> Value {
    let mut entry = json!({"id": "m", "object": "model", "owned_by": "x"});
    entry.as_object_mut().unwrap().extend(said.as_object().unwrap().clone());
    json!({"object": "list", "data": [entry, {"id": "able", "object": "model", "owned_by": "x", "tool_choice": ["auto", "none"]}]})
}

const NO_TOOLS: &str = "does not support tool calling (the server's /v1/models declares tool_choice: []";

/// A model whose `/v1/models` entry lists no tool choice at all (`tool_choice: []`) takes no tool call: the session is
/// refused at its start, before any journal and any request to the model, `--calls` set or not.
#[test]
fn a_model_the_server_says_takes_no_tool_call_is_refused_before_any_turn() {
    if !common::test_home("a_model_the_server_says_takes_no_tool_call_is_refused_before_any_turn") { return; }
    let p = project("no-tools");
    let withheld = json!({"tool_choice": [], "tool_choice_withheld": {"auto": "no grammar engine here", "required": "no grammar engine here"}});
    let cases: [(Value, &[&str], &str); 4] = [
        (json!({"tool_choice": []}), &[], "[]); NBX Code requires a tool-capable language or multimodal model"),
        (json!({"tool_choice": [], "tool_choice_withheld": {}}), &["--calls", "required"], "[]); NBX Code requires"),
        (json!({"tool_choice": []}), &["--calls", "auto"], "[]); NBX Code requires"),
        (withheld, &[], "[]: no grammar engine here); NBX Code requires"),
    ];
    for (said, more, why) in cases {
        let (url, bodies) = common::model_with(vec![json!({"content": "Never asked."})], listing(said.clone()));
        let out = nibux(&p, &[&["exec", "Say hello.", "--base-url", &url, "--model", "m"], more].concat());
        let shown = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
        assert_ne!(out.status.code(), Some(0), "{said} {more:?}: {shown}");
        assert!(shown.contains(&format!("model 'm' {NO_TOOLS}")) && shown.contains(why), "{said} {more:?}: {shown}");
        assert!(bodies.try_recv().is_err(), "{said} {more:?}: the model was asked");
        assert!(!p.join(".nibux/sessions").exists(), "{said} {more:?}: a journal was made");
    }
}

/// A server that says nothing of `tool_choice` (Ollama, vLLM, llama.cpp, OpenAI), or lists some, refuses nothing.
#[test]
fn a_server_silent_on_tool_choice_or_listing_some_runs_the_task() {
    if !common::test_home("a_server_silent_on_tool_choice_or_listing_some_runs_the_task") { return; }
    let p = project("tools-unsaid");
    let answer = call("c1", "answer", json!({"text": "Hello."}));
    let cases = [(json!({}), None), (json!({"tool_choice": null}), None), (json!({"tool_choice": "none"}), None),
                 (json!({"tool_choice": ["auto"]}), None), (json!({"tool_choice": ["auto", "none", "required"]}), Some("required"))];
    for (said, sent) in cases {
        let first = if sent.is_some() { answer.clone() } else { json!({"content": "Hello."}) };
        let (url, bodies) = common::model_with(vec![first], listing(said.clone()));
        let out = nibux(&p, &["exec", "Say hello.", "--base-url", &url, "--model", "m"]);
        assert_eq!(out.status.code(), Some(0), "{said}: {}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
        let body = bodies.recv().unwrap();
        assert_eq!(body["tool_choice"].as_str(), sent, "{said}: {body}");
        assert!(body["tools"].as_array().is_some_and(|t| !t.is_empty()), "{said}: the tools are sent: {body}");
    }
}

/// `/model` to a model that takes no tool call is refused and the model in force kept; a session continued on such a
/// model is refused as a new one, and goes on with another.
#[test]
fn a_switch_or_a_continued_session_is_refused_on_a_model_that_takes_no_tool_call() {
    if !common::test_home("a_switch_or_a_continued_session_is_refused_on_a_model_that_takes_no_tool_call") { return; }
    let p = project("no-tools-switch");
    let (url, bodies) = common::model_with(vec![json!({"content": "One."}), json!({"content": "Two."})], listing(json!({"tool_choice": []})));
    let out = nibux_typing(&p, &["chat", "--base-url", &url, "--model", "able", "--trust-project"], "/model m\nOne.\n/quit\n");
    let shown = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    assert_eq!(out.status.code(), Some(0), "{shown}");
    assert!(shown.contains(&format!("model 'm' {NO_TOOLS}")) && shown.contains("still run with able"), "{shown}");
    assert_eq!(bodies.recv().unwrap()["model"], "able", "the model in force is kept");
    let continued = |model: &str| nibux(&p, &["exec", "Two.", "--continue", "--base-url", &url, "--model", model]);
    let out = continued("m");
    let shown = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    assert!(out.status.code() != Some(0) && shown.contains(&format!("model 'm' {NO_TOOLS}")), "{shown}");
    assert!(bodies.try_recv().is_err(), "the refused model was asked");
    let out = continued("able");
    assert_eq!(out.status.code(), Some(0), "{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    assert_eq!(bodies.recv().unwrap()["model"], "able");
}
