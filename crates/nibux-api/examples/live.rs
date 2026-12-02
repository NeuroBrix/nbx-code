//! A live check of brick 2 against a real OpenAI-compatible server (`neurobrix serve --http`): what the loop will
//! rely on, measured. Usage: live <base url> <model>. One JSON object per line.
use nibux_api::{ApiError, Cancel, Delta, HttpTransport, Request, Timeouts, Transport};
use serde_json::json;
use std::time::{Duration, Instant};

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let (url, model) = (&args[1], &args[2]);
    let timeouts = Timeouts { connect: Duration::from_secs(5), first_byte: Duration::from_secs(600), between_bytes: Duration::from_secs(120) };
    let transport = HttpTransport::new(url, None, timeouts).expect("address");
    let ask = |content: &str, tools: Vec<serde_json::Value>, max_tokens: u32| Request {
        model: model.clone(), messages: vec![json!({"role": "user", "content": content})], tools, max_tokens: Some(max_tokens), sampling: nibux_api::Sampling::REPRODUCIBLE, tool_choice: None, one_call_a_turn: false, accept_slow: false };
    let shell = json!({"type": "function", "function": {"name": "shell", "description": "Run one shell command line in the project.",
        "parameters": {"type": "object", "required": ["command"], "properties": {"command": {"type": "string"}}}}});

    // 1. a plain answer: deltas, stop reason, usage
    let (mut deltas, started) = (0usize, Instant::now());
    let done = transport.complete(&ask("Name three primary colours.", vec![], 32), &mut |_| deltas += 1, &Cancel::new());
    println!("{}", json!({"check": "text", "seconds": started.elapsed().as_secs_f64(), "deltas": deltas, "result": show(&done)}));

    // 2. a tool call
    let mut calls = Vec::new();
    let done = transport.complete(&ask("List the files of the current directory. Use the shell tool.", vec![shell.clone()], 96),
                                  &mut |d| if let Delta::ToolCall(c) = d { calls.push(json!({"name": c.name, "arguments": c.arguments})) }, &Cancel::new());
    println!("{}", json!({"check": "tool_call", "announced": calls, "result": show(&done)}));

    // 3. a turn cut by the token bound
    let done = transport.complete(&ask("Write a long story about a lighthouse.", vec![], 8), &mut |_| {}, &Cancel::new());
    println!("{}", json!({"check": "length", "result": show(&done)}));

    // 4. cancel after the first delta of a long answer; then how long the NEXT request waits (does the server stop?)
    let cancel = Cancel::new();
    let handle = cancel.clone();
    let (mut seen, started) = (0usize, Instant::now());
    let done = transport.complete(&ask("Write a very long story about a lighthouse, at least two thousand words.", vec![], 600),
                                  &mut |_| { seen += 1; if seen == 3 { handle.cancel(); } }, &cancel);
    let cancelled_after = started.elapsed().as_secs_f64();
    let started = Instant::now();
    let next = transport.complete(&ask("Say OK.", vec![], 4), &mut |_| {}, &Cancel::new());
    println!("{}", json!({"check": "cancel", "deltas_before_cancel": seen, "cancelled_after_s": cancelled_after, "result": show(&done),
                          "next_request_s": started.elapsed().as_secs_f64(), "next_result": show(&next)}));
}

fn show(done: &Result<nibux_api::Completion, ApiError>) -> serde_json::Value {
    match done {
        Ok(c) => json!({"content": c.content, "finish": format!("{:?}", c.finish),
                        "tool_calls": c.tool_calls.iter().map(|t| json!({"id": t.id, "name": t.name, "arguments": t.arguments})).collect::<Vec<_>>(),
                        "usage": c.usage.map(|u| json!({"prompt": u.prompt_tokens, "completion": u.completion_tokens}))}),
        Err(e) => json!({"error": e.to_string(), "kind": format!("{e:?}").split(['(', ' ', '{']).next().unwrap_or("").to_string()}),
    }
}
