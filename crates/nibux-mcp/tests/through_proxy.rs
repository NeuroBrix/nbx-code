//! An HTTP MCP server through the person's proxy (design page §36): its host is judged by the session's network by
//! NAME (the proxy resolves it, not nibux), refused before anything reaches the proxy when the network is closed,
//! reached through the tunnel and recorded when the allow-list opens it.
#[path = "../../nibux-tls/tests/support/mod.rs"]
mod support;

use nibux_mcp::{Config, Contact, Entry, Gate, Reach, Servers, Spec, Timeouts};
use nibux_proxy::AllowList;
use nibux_sandbox::{Level, Network, Policy};
use nibux_tls::{Proxies, Proxy, Tls};
use serde_json::json;
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// A server named `mcp.nibux.test` (a name that resolves nowhere) behind a test proxy; gives what each saw.
fn start(gate: Gate) -> (Servers, support::Seen, support::Asked, u16) {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let port = support::serve_mcp_plain("127.0.0.1".parse().unwrap(), seen.clone());
    let (proxy, asked) = support::connect_proxy(None);
    let entry = Entry { name: "far".to_string(), source: "test".to_string(),
                        spec: Spec::Http { url: format!("http://mcp.nibux.test:{port}/mcp"), headers: Vec::new() } };
    let dir = std::env::temp_dir();
    let policy = Policy::new(&dir, &dir, Level::Project, Network::Isolated);
    let tls = Tls::default().with_proxies(Proxies::every(Proxy::parse(&format!("http://127.0.0.1:{proxy}")).unwrap(), Vec::new()));
    let timeouts = Timeouts { start: Duration::from_secs(5), call: Duration::from_secs(5) };
    let servers = Servers::start(&Config { servers: vec![entry], ..Config::none() }, &policy, &[], &Reach { tls, gate }, timeouts);
    (servers, seen, asked, port)
}

#[test]
fn a_proxied_server_in_the_allow_list_is_reached_through_the_tunnel_and_recorded() {
    let allow = AllowList::parse(&json!({"allow": ["mcp.nibux.test"]}).to_string(), "network.json").unwrap();
    let (mut s, seen, asked, port) = start(Gate::Proxy(allow));
    assert_eq!(s.tools().len(), 1, "refused: {:?}", s.refused());
    assert_eq!(s.remote(), [Contact { server: "far".into(), host: "mcp.nibux.test".into(), port, allowed: true }]);
    assert_eq!(s.call("mcp__far__echo", &json!({"text": "hi"})).unwrap().0,
               format!("https echo: hi\n[network] mcp.nibux.test:{port} allowed (nibux's own connection to mcp server far)"));
    assert!(asked.lock().unwrap().iter().all(|h| h.starts_with(&format!("CONNECT mcp.nibux.test:{port} "))));
    assert_eq!(seen.lock().unwrap().last().map(String::as_str), Some("tools/call"));
}

#[test]
fn a_proxied_server_under_a_closed_network_is_refused_by_name_and_the_proxy_asked_nothing() {
    let (s, seen, asked, port) = start(Gate::Isolated);
    let why = &s.refused()[0].1;
    assert!(why.contains(&format!("mcp.nibux.test:{port} (through the proxy) is not on this machine")) && why.contains("--network none"), "{why}");
    assert!(asked.lock().unwrap().is_empty() && seen.lock().unwrap().is_empty(), "nothing leaves before the network allows it");
}
