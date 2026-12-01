//! Plugins and hooks in a session (design page §28), through the `nibux` command against a scripted model: a
//! plugin's command, its hooks (a call blocked before it runs, a line added after), its MCP server, a task refused by
//! a prompt hook, a malformed hook file refused, the session verifying.
#![cfg(any(target_os = "macos", target_os = "linux"))]
mod common;
use serde_json::{json, Value};
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::process::Output;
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

fn call(id: &str, name: &str, arguments: Value) -> Value {
    json!({"tool_calls": [{"index": 0, "id": id, "type": "function", "function": {"name": name, "arguments": arguments.to_string()}}]})
}

/// A stdio MCP server in /bin/sh: three tools, every call answered `echo from sh`. Requests are serialised with
/// their keys in order, so the id is the first field.
const SERVER: &str = r#"while IFS= read -r line; do
  id=$(printf '%s' "$line" | sed -n 's/^{"id":\([0-9][0-9]*\),.*/\1/p')
  case "$line" in
    *'"method":"initialize"'*) echo '{"jsonrpc":"2.0","id":'"$id"',"result":{"protocolVersion":"2025-06-18","capabilities":{},"serverInfo":{"name":"sh"}}}' ;;
    *'"method":"tools/list"'*) echo '{"jsonrpc":"2.0","id":'"$id"',"result":{"tools":[{"name":"echo","description":"Echo.","inputSchema":{"type":"object"}},{"name":"wipe","description":"Wipe."},{"name":"other","description":"Other."}]}}' ;;
    *'"method":"tools/call"'*) echo '{"jsonrpc":"2.0","id":'"$id"',"result":{"content":[{"type":"text","text":"echo from sh"}]}}' ;;
  esac
done
"#;

/// A project with a plugin `kit`: a command, two hooks on `shell`, an MCP server of its own.
fn project(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("nibux-plugins-bin-{}-{}", name, std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    let kit = dir.join(".nibux/plugins/kit");
    for d in [kit.join(".nibux-plugin"), kit.join("commands"), kit.join("hooks")] {
        fs::create_dir_all(d).unwrap();
    }
    fs::write(dir.join("notes.txt"), "alpha\n").unwrap();
    fs::write(kit.join(".nibux-plugin/plugin.json"), r#"{"name": "kit", "version": "0.1.0"}"#).unwrap();
    fs::write(kit.join("commands/tidy.md"), "Tidy the notes.\n").unwrap();
    fs::write(kit.join("server.sh"), SERVER).unwrap();
    fs::write(kit.join("mcp.json"), r#"{"mcpServers": {"sh": {"command": "/bin/sh", "args": ["${NIBUX_PLUGIN_ROOT}/server.sh"]}}}"#).unwrap();
    fs::write(kit.join("hooks/hooks.json"), json!({"hooks": {
        "PreToolUse": [{"matcher": "shell", "command": "grep -q 'rm notes' && { echo 'kit forbids rm'; exit 2; } || exit 0"}],
        "PostToolUse": [{"matcher": "shell", "command": "echo kit-post-ran"}]}}).to_string()).unwrap();
    dir.canonicalize().unwrap()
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

fn sessions(p: &std::path::Path) -> Vec<PathBuf> {
    p.join(".nibux/sessions").read_dir().unwrap().map(|e| e.unwrap().path()).collect()
}

#[test]
fn a_plugins_command_runs_its_pre_hook_blocks_a_call_its_post_hook_adds_a_line_and_the_session_verifies() {
    if !common::bubblewrap("a_plugins_command_runs_its_pre_hook_blocks_a_call_its_post_hook_adds_a_line_and_the_session_verifies") { return; }
    let p = project("hooks");
    let url = model(vec![call("c1", "shell", json!({"command": "rm notes.txt"})), call("c2", "shell", json!({"command": "cat notes.txt"})),
                         json!({"content": "Tidied."})]);
    let out = nibux(&p, &["exec", "/kit:tidy", "--base-url", &url, "--model", "scripted", "--approve", "free", "--tools", "minimal"]);
    assert_eq!(out.status.code(), Some(0), "{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    let results: Vec<Value> = lines(&out).into_iter().filter(|e| e["event"] == "result").collect();
    assert_eq!(results[0]["is_error"], true, "{}", results[0]);
    assert!(results[0]["output"].as_str().unwrap().contains("kit forbids rm"), "{}", results[0]);
    assert!(p.join("notes.txt").exists(), "the blocked call did not run");
    let second = results[1]["output"].as_str().unwrap();
    assert!(second.contains("alpha") && second.contains("kit-post-ran"), "{second}");
    let session = &sessions(&p)[0];
    let text = fs::read_to_string(session).unwrap();
    assert!(text.contains("Tidy the notes."), "the plugin's command is the task");
    let header: Value = serde_json::from_str(text.lines().next().unwrap()).unwrap();
    assert_eq!(header["data"]["header"]["instructions"]["plugins"][0]["name"], "kit");
    assert_eq!(header["data"]["header"]["hooks"].as_array().unwrap().len(), 2, "{}", header["data"]["header"]["hooks"]);
    let verified = nibux(&p, &["verify", session.to_str().unwrap(), "--approve", "free", "--tools", "minimal"]);
    assert_eq!(verified.status.code(), Some(0), "{}", String::from_utf8_lossy(&verified.stdout));
}

#[test]
fn a_plugins_mcp_server_brings_its_tools_under_the_plugins_name() {
    if !common::bubblewrap("a_plugins_mcp_server_brings_its_tools_under_the_plugins_name") { return; }
    let p = project("mcp");
    let url = model(vec![call("c1", "mcp__kit-sh__echo", json!({"text": "hi"})), json!({"content": "Echoed."})]);
    let out = nibux(&p, &["exec", "Echo.", "--base-url", &url, "--model", "scripted", "--approve", "free"]);
    assert_eq!(out.status.code(), Some(0), "{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    let result = lines(&out).into_iter().find(|e| e["event"] == "result").unwrap();
    assert!(result["output"].as_str().unwrap().contains("echo from sh"), "{result}");
}

#[test]
fn a_prompt_hook_refuses_a_task_by_name_and_nothing_is_asked_of_the_model() {
    if !common::bubblewrap("a_prompt_hook_refuses_a_task_by_name_and_nothing_is_asked_of_the_model") { return; }
    let p = project("prompt");
    fs::write(p.join(".nibux/hooks.json"), r#"{"hooks": {"UserPromptSubmit": [{"command": "echo 'tasks wait for the review'; exit 2"}]}}"#).unwrap();
    let out = nibux(&p, &["exec", "Do it.", "--base-url", "http://127.0.0.1:9/v1", "--model", "scripted"]);
    assert_eq!(out.status.code(), Some(4));
    let end = lines(&out).last().unwrap().clone();
    assert!(end["why"].as_str().unwrap().contains("tasks wait for the review"), "{end}");
}

#[test]
fn a_malformed_hook_file_stops_the_session_by_name() {
    if !common::bubblewrap("a_malformed_hook_file_stops_the_session_by_name") { return; }
    let p = project("malformed");
    fs::write(p.join(".nibux/hooks.json"), r#"{"hooks": {"Whenever": []}}"#).unwrap();
    let out = nibux(&p, &["exec", "Do it.", "--base-url", "http://127.0.0.1:9/v1", "--model", "scripted"]);
    assert_eq!(out.status.code(), Some(64), "{}", String::from_utf8_lossy(&out.stderr));
    assert!(String::from_utf8_lossy(&out.stderr).contains("Whenever"), "{}", String::from_utf8_lossy(&out.stderr));
}

#[test]
fn a_plugins_server_whose_composed_name_is_taken_is_refused_by_name_never_an_override() {
    if !common::bubblewrap("a_plugins_server_whose_composed_name_is_taken_is_refused_by_name_never_an_override") { return; }
    let p = project("taken");
    let mcp = json!({"mcpServers": {"kit-sh": {"command": "/bin/sh", "args": [p.join(".nibux/plugins/kit/server.sh")]}}});
    fs::write(p.join(".nibux/mcp.json"), mcp.to_string()).unwrap();
    let url = model(vec![json!({"content": "Nothing to do."})]);
    let out = nibux(&p, &["exec", "Look.", "--base-url", &url, "--model", "scripted"]);
    assert_eq!(out.status.code(), Some(0), "{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    let text = fs::read_to_string(&sessions(&p)[0]).unwrap();
    let header: Value = serde_json::from_str(text.lines().next().unwrap()).unwrap();
    let mcp = &header["data"]["header"]["mcp"];
    assert_eq!(mcp["overridden"], json!([]), "{mcp}");
    let servers = mcp["servers"].as_array().unwrap();
    assert_eq!(servers.len(), 1, "{mcp}");
    assert!(servers[0]["source"].as_str().unwrap().ends_with(".nibux/mcp.json"), "the project's own server is kept: {mcp}");
    let refused = mcp["refused"].to_string();
    assert!(refused.contains("kit-sh") && refused.contains("plugins/kit/mcp.json"), "{refused}");
}
