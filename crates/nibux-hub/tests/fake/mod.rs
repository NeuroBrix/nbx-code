//! A fake hub on 127.0.0.1: each path answers with its next scripted (status, JSON body); every request is sent back
//! to the test as it came (method, path, Authorization header, body).
#![allow(dead_code)]                                                    // each test file uses part of it
use serde_json::Value;
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::mpsc;
use std::thread;

#[derive(Debug, Clone)]
pub struct Seen {
    pub method: String,
    pub path: String,
    pub authorization: Option<String>,
    pub body: Value,
}

/// The hub's address and the requests it received. A path with no answer left is answered 404.
pub fn hub(routes: Vec<(&str, Vec<(u16, Value)>)>) -> (String, mpsc::Receiver<Seen>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
    let mut routes: HashMap<String, std::vec::IntoIter<(u16, Value)>> =
        routes.into_iter().map(|(path, answers)| (path.to_string(), answers.into_iter())).collect();
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { return };
            let seen = read(&mut stream);
            let (status, body) = routes.get_mut(&seen.path).and_then(Iterator::next).unwrap_or((404, serde_json::json!({"error": "not_found"})));
            let _ = tx.send(seen);
            let text = body.to_string();
            let out = format!("HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{text}",
                              text.len());
            let _ = stream.write_all(out.as_bytes());
        }
    });
    (url, rx)
}

fn read(stream: &mut std::net::TcpStream) -> Seen {
    let mut reader = BufReader::new(stream.try_clone().unwrap());
    let mut first = String::new();
    reader.read_line(&mut first).unwrap();
    let (mut length, mut authorization) = (0usize, None);
    loop {
        let mut line = String::new();
        reader.read_line(&mut line).unwrap();
        if line == "\r\n" || line.is_empty() {
            break;
        }
        let (name, value) = line.split_once(':').unwrap_or((&line, ""));
        match name.to_ascii_lowercase().as_str() {
            "content-length" => length = value.trim().parse().unwrap(),
            "authorization" => authorization = Some(value.trim().to_string()),
            _ => {}
        }
    }
    let mut body = vec![0u8; length];
    reader.read_exact(&mut body).unwrap();
    let mut words = first.split_whitespace();
    let method = words.next().unwrap_or_default().to_string();
    let path = words.next().unwrap_or_default().to_string();
    Seen { method, path, authorization, body: serde_json::from_slice(&body).unwrap_or(Value::Null) }
}

/// A token as the hub makes them: `nbxu_` and 48 hexadecimal digits.
pub const TOKEN: &str = "nbxu_0123456789abcdef0123456789abcdef0123456789abcdef";

pub fn code(interval: u64) -> Value {
    serde_json::json!({"device_code": "dev-code-1", "user_code": "WDJB-MJHT", "verification_uri": "https://hub.example/device",
                       "verification_uri_complete": "https://hub.example/device?user_code=WDJB-MJHT", "expires_in": 900,
                       "interval": interval})
}

pub fn granted() -> Value {
    serde_json::json!({"access_token": TOKEN, "token_type": "Bearer", "expires_in": 2_592_000, "expires_at": "2026-12-31T15:06:46.357Z",
                       "scope": "models:read agent",
                       "account": {"id": "acc-7", "display_name": "Ana"}})
}

pub fn error(name: &str) -> (u16, Value) {
    (400, serde_json::json!({"error": name, "message": "As the hub says it."}))
}
