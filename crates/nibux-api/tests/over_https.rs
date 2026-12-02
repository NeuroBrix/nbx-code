//! The API client against a scripted https server (rustls's server side, certificates made at test time): a
//! completion read over TLS with the test CA added; a certificate refused by name, and nothing sent to that server.
#[path = "../../nibux-tls/tests/support/mod.rs"]
mod support;

use nibux_api::{ApiError, Cancel, Delta, Finish, HttpTransport, Request, Timeouts, Transport};
use nibux_tls::{Settings, Tls};
use serde_json::json;
use std::io::Write;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use support::{serve, Pki, Served};

fn request() -> Request {
    Request { model: "granite".to_string(), messages: vec![json!({"role": "user", "content": "hi"})], tools: Vec::new(),
              max_tokens: Some(16), sampling: nibux_api::Sampling::REPRODUCIBLE, tool_choice: None, one_call_a_turn: false, accept_slow: false }
}

fn quick() -> Timeouts {
    Timeouts { connect: Duration::from_secs(5), first_byte: Duration::from_secs(5), between_bytes: Duration::from_secs(2) }
}

/// Answers each request with "Hello" as an event stream; keeps every request's head.
fn hello(seen: Arc<Mutex<Vec<String>>>) -> impl Fn(&mut Served) + Send + Sync + 'static {
    move |served: &mut Served| {
        let (head, _) = support::read_request(served);
        seen.lock().unwrap().push(head);
        let chunk = json!({"choices": [{"index": 0, "delta": {"content": "Hello"}, "finish_reason": "stop"}]});
        let _ = write!(served, "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\ndata: {chunk}\n\ndata: [DONE]\n\n");
    }
}

fn complete(url: &str, tls: Tls) -> Result<nibux_api::Completion, ApiError> {
    let transport = HttpTransport::new(url, Some("secret-key".to_string()), quick()).unwrap().with_tls(tls);
    let mut seen = Vec::new();
    transport.complete(&request(), &mut |d: &Delta| seen.push(d.clone()), &Cancel::new())
}

#[test]
fn a_completion_is_read_over_https_from_a_server_whose_ca_is_added() {
    let pki = Pki::new("api-valid");
    let seen = Arc::new(Mutex::new(Vec::new()));
    let port = serve(&pki.leaf(&["localhost"]), hello(seen.clone()));
    let tls = Tls::new(Settings { ca_files: vec![pki.ca_file.clone()], ..Settings::default() });
    let done = complete(&format!("https://localhost:{port}/v1"), tls).unwrap();
    assert_eq!((done.content.as_str(), done.finish), ("Hello", Finish::Stop));
    let head = seen.lock().unwrap()[0].clone();
    assert!(head.starts_with("POST /v1/chat/completions HTTP/1.1\r\n") && head.contains(&format!("Host: localhost:{port}\r\n")), "{head}");
    assert!(head.contains("Authorization: Bearer secret-key\r\n"), "the key travels inside TLS: {head}");
}

#[test]
fn an_expired_or_unknown_certificate_is_refused_by_name_and_the_request_is_never_sent() {
    let pki = Pki::new("api-refused");
    for (leaf, said) in [(pki.expired(&["localhost"]), "it has expired"), (support::stranger(&["localhost"]), "its issuer is unknown"),
                         (pki.leaf(&["elsewhere.example"]), "not for this host")] {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let port = serve(&leaf, hello(seen.clone()));
        let tls = Tls::new(Settings { ca_files: vec![pki.ca_file.clone()], ..Settings::default() });
        let e = complete(&format!("https://localhost:{port}/v1"), tls).unwrap_err();
        let text = e.to_string();
        assert!(matches!(e, ApiError::Connect(_)) && support::refused_for(&text, said) && text.contains(&format!("localhost:{port}")), "{text}");
        assert!(seen.lock().unwrap().is_empty(), "nothing reaches a server whose certificate is refused");
    }
}
