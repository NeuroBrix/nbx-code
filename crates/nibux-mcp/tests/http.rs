//! The MCP client against a fake HTTP server on a local `TcpListener`: a JSON answer, an event-stream answer (in
//! chunks), the session id kept, the config's headers sent; another scheme refused by name; a call with no answer.
use nibux_mcp::{Config, Entry, Reach, Servers, Spec, Timeouts};
use nibux_sandbox::{Level, Network, Policy};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

/// Every request's head and body, as the server received them.
type Seen = Arc<Mutex<Vec<(String, Value)>>>;

fn read_request(stream: &mut TcpStream) -> (String, Value) {
    let mut reader = BufReader::new(stream.try_clone().unwrap());
    let (mut head, mut length) = (String::new(), 0usize);
    loop {
        let mut line = String::new();
        reader.read_line(&mut line).unwrap();
        if line == "\r\n" || line.is_empty() {
            break;
        }
        if let Some(v) = line.to_ascii_lowercase().strip_prefix("content-length:") {
            length = v.trim().parse().unwrap();
        }
        head.push_str(&line);
    }
    let mut body = vec![0u8; length];
    reader.read_exact(&mut body).unwrap();
    (head, serde_json::from_slice(&body).unwrap_or(Value::Null))
}

fn json_answer(stream: &mut TcpStream, extra: &str, body: &Value) {
    let body = body.to_string();
    let _ = write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\n{extra}Content-Length: {}\r\n\r\n{body}", body.len());
}

/// An event stream sent in two chunks: a notification first, then the answer.
fn stream_answer(stream: &mut TcpStream, answer: &Value) {
    let first = "event: message\ndata: {\"jsonrpc\":\"2.0\",\"method\":\"notifications/progress\",\"params\":{}}\n\n".to_string();
    let second = format!("event: message\ndata: {answer}\n\n");
    let _ = write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nTransfer-Encoding: chunked\r\n\r\n");
    for part in [first, second] {
        let _ = write!(stream, "{:x}\r\n{part}\r\n", part.len());
    }
    let _ = write!(stream, "0\r\n\r\n");
}

/// An answer over the client's bound on a message: a JSON body, one event, or a declared length never sent.
fn flood(stream: &mut TcpStream, tool: &str, id: &Value) {
    let big = json!({"jsonrpc": "2.0", "id": id, "result": {"content": [{"type": "text", "text": "x".repeat(5 << 20)}]}});
    match tool {
        "flood" => json_answer(stream, "", &big),
        "floodstream" => {
            let event = format!("event: message\ndata: {big}\n\n");
            let _ = write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n\r\n{event}");
        }
        _ => { let _ = write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{{", 1u64 << 30); }
    }
}

fn answer(stream: &mut TcpStream, request: &Value, head: &str) {
    let id = request["id"].clone();
    let session = head.to_ascii_lowercase().contains("mcp-session-id: sess-42");
    match request["method"].as_str().unwrap_or("") {
        "initialize" => json_answer(stream, "Mcp-Session-Id: sess-42\r\n", &json!({"jsonrpc": "2.0", "id": id,
            "result": {"protocolVersion": "2025-03-26", "capabilities": {"tools": {}}, "serverInfo": {"name": "web"}}})),
        "notifications/initialized" => { let _ = write!(stream, "HTTP/1.1 202 Accepted\r\nContent-Length: 0\r\n\r\n"); }
        _ if !session => { let _ = write!(stream, "HTTP/1.1 400 Bad Request\r\nContent-Length: 10\r\n\r\nno session"); }
        "tools/list" => stream_answer(stream, &json!({"jsonrpc": "2.0", "id": id, "result": {"tools": [
            {"name": "echo", "description": "Echo over HTTP.", "inputSchema": {"type": "object"}},
            {"name": "slow", "description": "Never answers."},
            {"name": "flood", "description": "A 5 MiB JSON body."},
            {"name": "floodstream", "description": "A 5 MiB event."},
            {"name": "liar", "description": "Says its body is 1 GiB."}]}})),
        "tools/call" if request["params"]["name"] == "slow" => thread::sleep(Duration::from_secs(5)),
        "tools/call" if request["params"]["name"] != "echo" => flood(stream, request["params"]["name"].as_str().unwrap_or(""), &id),
        "tools/call" => json_answer(stream, "", &json!({"jsonrpc": "2.0", "id": id,
            "result": {"content": [{"type": "text", "text": format!("http echo: {}", request["params"]["arguments"]["text"])}]}})),
        _ => { let _ = write!(stream, "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n"); }
    }
}

fn server() -> (String, Seen) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://127.0.0.1:{}/mcp", listener.local_addr().unwrap().port());
    let seen: Seen = Arc::new(Mutex::new(Vec::new()));
    let kept = seen.clone();
    thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { break };
            let kept = kept.clone();
            thread::spawn(move || {
                let (head, request) = read_request(&mut stream);
                kept.lock().unwrap().push((head.clone(), request.clone()));
                answer(&mut stream, &request, &head);
            });
        }
    });
    (url, seen)
}

fn start(url: &str, call: Duration) -> Servers {
    let entry = Entry { name: "web".to_string(), source: "test".to_string(),
                        spec: Spec::Http { url: url.to_string(), headers: vec![("X-Test".to_string(), "yes".to_string())] } };
    let dir = std::env::temp_dir();
    let policy = Policy::new(&dir, &dir, Level::Project, Network::Isolated);
    Servers::start(&Config { servers: vec![entry], ..Config::none() }, &policy, &[], &Reach::default(), Timeouts { start: Duration::from_secs(5), call })
}

#[test]
fn an_http_server_starts_lists_through_an_event_stream_and_answers_a_call_keeping_its_session() {
    let (url, seen) = server();
    let mut s = start(&url, Duration::from_secs(5));
    let names: Vec<&str> = s.tools().iter().map(|t| t.name.as_str()).collect();
    assert_eq!(names, ["mcp__web__echo", "mcp__web__slow", "mcp__web__flood", "mcp__web__floodstream", "mcp__web__liar"], "refused: {:?}", s.refused());
    assert_eq!(s.call("mcp__web__echo", &json!({"text": "hi"})), Some(("http echo: \"hi\"".to_string(), false)));
    let record = s.record();
    assert_eq!((record["servers"][0]["transport"].clone(), record["servers"][0]["protocol"].clone()), (json!("http"), json!("2025-03-26")));
    assert_eq!(record["servers"][0]["url"], json!(url));
    let seen = seen.lock().unwrap();
    let methods: Vec<&str> = seen.iter().map(|(_, r)| r["method"].as_str().unwrap_or("")).collect();
    assert_eq!(methods, ["initialize", "notifications/initialized", "tools/list", "tools/call"]);
    for (head, _) in seen.iter() {
        let head = head.to_ascii_lowercase();
        assert!(head.starts_with("post /mcp http/1.1") && head.contains("x-test: yes")
                && head.contains("accept: application/json, text/event-stream"), "{head}");
    }
    assert!(seen[1..].iter().all(|(head, _)| head.to_ascii_lowercase().contains("mcp-protocol-version: 2025-03-26")));
}

#[test]
fn an_address_neither_http_nor_https_is_refused_by_name_and_nothing_is_connected() {
    let s = start("ftp://example.org/mcp", Duration::from_secs(1));
    assert!(s.tools().is_empty());
    let (server, why) = &s.refused()[0];
    assert!(server == "web" && why.contains("ftp://example.org/mcp") && why.contains("not an http:// or https://"), "{why}");
}

#[test]
fn an_http_call_with_no_answer_ends_by_name() {
    let (url, _) = server();
    let mut s = start(&url, Duration::from_millis(400));
    let (said, is_error) = s.call("mcp__web__slow", &json!({})).unwrap();
    assert!(is_error && said.contains("mcp server web: tools/call slow got no answer in 0.4 s; the call is ended"), "{said}");
}

#[test]
fn an_http_answer_over_the_bound_ends_the_call_by_name_never_read_whole() {
    let (url, _) = server();
    let mut s = start(&url, Duration::from_secs(5));
    for tool in ["flood", "floodstream", "liar"] {
        let (said, is_error) = s.call(&format!("mcp__web__{tool}"), &json!({})).unwrap();
        assert!(is_error && said.starts_with("mcp server web: ") && said.contains("over 4194304 bytes"), "{tool}: {:.300}", said);
    }
    assert_eq!(s.call("mcp__web__echo", &json!({"text": "after"})).unwrap().0, "http echo: \"after\"");
}
