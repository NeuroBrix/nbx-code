//! The model's API through an HTTP proxy (design page §36): the completion read over TLS inside a CONNECT tunnel, the
//! proxy's credentials sent to the proxy only, the API key only inside TLS, neither shown.
#[path = "../../nibux-tls/tests/support/mod.rs"]
mod support;

use nibux_api::{Cancel, Delta, Finish, HttpTransport, Request, Timeouts, Transport};
use nibux_tls::{Proxies, Proxy, Settings, Tls};
use serde_json::json;
use std::io::Write;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use support::{connect_proxy, serve, Pki, Served};

fn hello(seen: Arc<Mutex<Vec<String>>>) -> impl Fn(&mut Served) + Send + Sync + 'static {
    move |served: &mut Served| {
        let (head, _) = support::read_request(served);
        seen.lock().unwrap().push(head);
        let chunk = json!({"choices": [{"index": 0, "delta": {"content": "Hello"}, "finish_reason": "stop"}]});
        let _ = write!(served, "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\ndata: {chunk}\n\ndata: [DONE]\n\n");
    }
}

#[test]
fn a_completion_is_read_through_the_proxy_over_tls_inside_its_tunnel() {
    let pki = Pki::new("api-proxy");
    let seen = Arc::new(Mutex::new(Vec::new()));
    let port = serve(&pki.leaf(&["api.nibux.test"]), hello(seen.clone()));
    let (proxy, asked) = connect_proxy(None);
    let tls = Tls::new(Settings { ca_files: vec![pki.ca_file.clone()], ..Settings::default() })
        .with_proxies(Proxies::every(Proxy::parse(&format!("http://alice:s3cret@127.0.0.1:{proxy}")).unwrap(), Vec::new()));
    let timeouts = Timeouts { connect: Duration::from_secs(5), first_byte: Duration::from_secs(5), between_bytes: Duration::from_secs(2) };
    let transport = HttpTransport::new(&format!("https://api.nibux.test:{port}/v1"), Some("secret-key".to_string()), timeouts).unwrap().with_tls(tls);
    let request = Request { model: "m".to_string(), messages: vec![json!({"role": "user", "content": "hi"})], tools: Vec::new(),
                            max_tokens: Some(16), sampling: nibux_api::Sampling::REPRODUCIBLE, tool_choice: None, one_call_a_turn: false, accept_slow: false };
    let done = transport.complete(&request, &mut |_: &Delta| {}, &Cancel::new()).unwrap();
    assert_eq!((done.content.as_str(), done.finish), ("Hello", Finish::Stop));
    let tunnel = asked.lock().unwrap()[0].clone();
    assert!(tunnel.starts_with(&format!("CONNECT api.nibux.test:{port} ")) && tunnel.contains("Proxy-Authorization: Basic YWxpY2U6czNjcmV0"), "{tunnel}");
    assert!(!tunnel.contains("secret-key"), "the API key never reaches the proxy: {tunnel}");
    let head = seen.lock().unwrap()[0].clone();
    assert!(head.contains("Authorization: Bearer secret-key") && !head.contains("Proxy-Authorization"), "the server sees its key only: {head}");
    assert!(!format!("{transport:?}").contains("s3cret"));
}
