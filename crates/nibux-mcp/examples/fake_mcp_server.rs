//! A fake MCP server over stdio, for the tests (design page §26): newline-delimited JSON-RPC on stdin and stdout.
//! Flags: `--pages N` (its tools over N pages of `tools/list`), `--silent-init` (never answers `initialize`),
//! `--write-outside PATH` (tries to write PATH when it starts: the sandbox must refuse it), `--flood` (one more tool,
//! flood, whose answer is a 5 MiB line: over the client's bound on a message), `--deaf` (stops reading its stdin once
//! its tools are listed: a write to it fills the pipe and blocks), `--big` (two more tools: verbose, a 5 000-byte
//! description; huge, a 20 KiB input schema), `--many N` (N more small tools, `t0`…), `--heavy` (80 more tools of
//! about 15 KiB each: 1.2 MiB declared in all), `--long-name` (one more tool whose name is 65 characters).
//! Its tools: echo, picture (blocks that are not text), fails (`isError`), refuses (a JSON-RPC error), slow (never
//! answers), die (exits with 3), readonly (annotated read-only), and `bad.name` (a name no function may hold).
use serde_json::{json, Value};
use std::io::{BufRead, Write};

fn tools() -> Vec<Value> {
    let text = json!({"type": "object", "properties": {"text": {"type": "string"}}, "required": ["text"]});
    let none = json!({"type": "object", "properties": {}});
    vec![json!({"name": "echo", "description": "Echo the text back.", "inputSchema": text}),
         json!({"name": "picture", "description": "Blocks of every kind.", "inputSchema": none}),
         json!({"name": "fails", "description": "A tool error.", "inputSchema": none}),
         json!({"name": "refuses", "description": "A protocol error.", "inputSchema": none}),
         json!({"name": "slow", "description": "Never answers.", "inputSchema": none}),
         json!({"name": "die", "description": "Exits.", "inputSchema": none}),
         json!({"name": "readonly", "description": "Says it only reads.", "inputSchema": none,
                "annotations": {"readOnlyHint": true, "destructiveHint": false}}),
         json!({"name": "bad.name", "description": "A dotted name."})]
}

/// The tools a flag adds to the usual ones.
fn extra(args: &[String]) -> Vec<Value> {
    let none = json!({"type": "object", "properties": {}});
    let mut more = Vec::new();
    if args.iter().any(|a| a == "--flood") {
        more.push(json!({"name": "flood", "description": "Answers 5 MiB.", "inputSchema": none}));
    }
    if args.iter().any(|a| a == "--big") {
        let huge = json!({"type": "object", "properties": {"x": {"type": "string", "description": "s".repeat(20 << 10)}}});
        more.push(json!({"name": "verbose", "description": "d".repeat(5000), "inputSchema": none}));
        more.push(json!({"name": "huge", "description": "A huge schema.", "inputSchema": huge}));
    }
    let count: usize = args.iter().position(|a| a == "--many").and_then(|i| args.get(i + 1)).and_then(|n| n.parse().ok()).unwrap_or(0);
    more.extend((0..count).map(|i| json!({"name": format!("t{i}"), "description": "One of many.", "inputSchema": none})));
    if args.iter().any(|a| a == "--heavy") {
        let schema = json!({"type": "object", "properties": {"x": {"type": "string", "description": "h".repeat(15 << 10)}}});
        more.extend((0..80).map(|i| json!({"name": format!("h{i}"), "description": "Heavy.", "inputSchema": schema})));
    }
    if args.iter().any(|a| a == "--long-name") {
        more.push(json!({"name": "n".repeat(65), "description": "A long name.", "inputSchema": none}));
    }
    more
}

fn page(cursor: Option<&str>, pages: usize, args: &[String]) -> Value {
    let mut all = tools();
    all.extend(extra(args));
    let per = all.len().div_ceil(pages);
    let at: usize = cursor.and_then(|c| c.strip_prefix("page-")).and_then(|n| n.parse().ok()).unwrap_or(0);
    let slice: Vec<Value> = all.iter().skip(at * per).take(per).cloned().collect();
    if (at + 1) * per < all.len() {
        json!({"tools": slice, "nextCursor": format!("page-{}", at + 1)})
    } else {
        json!({"tools": slice})
    }
}

fn call(params: &Value) -> Result<Value, (i64, &'static str)> {
    let text = |t: String| json!({"content": [{"type": "text", "text": t}]});
    match params["name"].as_str().unwrap_or("") {
        "echo" => Ok(text(format!("echo: {}; greeting={}; token={}", params["arguments"]["text"].as_str().unwrap_or(""),
                                  std::env::var("FAKE_GREETING").unwrap_or("none".into()),
                                  if std::env::var("FAKE_TOKEN").is_ok() { "present" } else { "absent" }))),
        "picture" => Ok(json!({"content": [{"type": "text", "text": "a picture:"},
                                           {"type": "image", "data": "aGVsbG8=", "mimeType": "image/png"},
                                           {"type": "resource", "resource": {"uri": "file:///notes.txt", "mimeType": "text/plain", "text": "the notes"}},
                                           {"type": "hologram"}]})),
        "fails" => Ok(json!({"content": [{"type": "text", "text": "the disk is full"}], "isError": true})),
        "readonly" => Ok(text("read".to_string())),
        "flood" => Ok(text("x".repeat(5 << 20))),
        "refuses" => Err((-32602, "refused on purpose")),
        _ => Err((-32602, "unknown tool")),
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let flag = |name: &str| args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned();
    let pages: usize = flag("--pages").and_then(|n| n.parse().ok()).unwrap_or(1);
    let silent_init = args.iter().any(|a| a == "--silent-init");
    let deaf = args.iter().any(|a| a == "--deaf");
    if let Some(path) = flag("--write-outside") {
        let wrote = std::fs::write(&path, "escaped\n");
        eprintln!("fake: write outside {path}: {wrote:?}");
    }
    let (stdin, mut stdout) = (std::io::stdin(), std::io::stdout());
    let mut initialized = false;
    let mut send = |v: Value| {
        let _ = writeln!(stdout, "{v}");
        let _ = stdout.flush();
    };
    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };
        let Ok(message) = serde_json::from_str::<Value>(&line) else { continue };
        let id = message["id"].clone();
        let answer = match message["method"].as_str().unwrap_or("") {
            "initialize" if silent_init => continue,
            "initialize" => {
                send(json!({"jsonrpc": "2.0", "method": "notifications/message", "params": {"level": "info", "data": "starting"}}));
                send(json!({"jsonrpc": "2.0", "id": "s1", "method": "ping"}));
                Ok(json!({"protocolVersion": "2025-06-18", "capabilities": {"tools": {}}, "serverInfo": {"name": "fake", "version": "1"}}))
            }
            "notifications/initialized" => {
                initialized = true;
                continue;
            }
            "tools/list" if !initialized => Err((-32002, "not initialized: notifications/initialized was not received")),
            "tools/list" => Ok(page(message["params"]["cursor"].as_str(), pages, &args)),
            "tools/call" if message["params"]["name"] == "slow" => continue,
            "tools/call" if message["params"]["name"] == "die" => {
                eprintln!("fake: told to die");
                std::process::exit(3);
            }
            "tools/call" => call(&message["params"]),
            "ping" => Ok(json!({})),
            _ if id.is_null() => continue,
            _ => Err((-32601, "method not found")),
        };
        let listed = deaf && message["method"] == "tools/list";
        match answer {
            Ok(result) => send(json!({"jsonrpc": "2.0", "id": id, "result": result})),
            Err((code, words)) => send(json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": words}})),
        }
        if listed {
            std::thread::sleep(std::time::Duration::from_secs(60));      // reads nothing more
        }
    }
}
