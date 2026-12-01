//! nibux's own MCP connections under the session's network (review finding M9-1): a server on an address of this machine that
//! is not a loopback one stands for a remote host. Under `Gate::Isolated` it is refused by name, nothing sent;
//! through the proxy's allow-list it is reached, recorded, and each call's result says the connection; not listed,
//! refused. A loopback server is always reached and never recorded.
#[path = "../../nibux-tls/tests/support/mod.rs"]
mod support;
#[path = "../../../testing/skip.rs"]
mod skip;

use nibux_mcp::{Config, Contact, Entry, Gate, Reach, Servers, Spec, Timeouts};
use nibux_proxy::AllowList;
use nibux_sandbox::{Level, Network, Policy};
use serde_json::json;
use std::net::IpAddr;
use std::sync::{Arc, Mutex};
use std::time::Duration;

fn start(ip: IpAddr, port: u16, gate: Gate) -> Servers {
    let entry = Entry { name: "far".to_string(), source: "test".to_string(),
                        spec: Spec::Http { url: format!("http://{ip}:{port}/mcp"), headers: Vec::new() } };
    let dir = std::env::temp_dir();
    let policy = Policy::new(&dir, &dir, Level::Project, Network::Isolated);
    let timeouts = Timeouts { start: Duration::from_secs(5), call: Duration::from_secs(5) };
    Servers::start(&Config { servers: vec![entry], ..Config::none() }, &policy, &[], &Reach { gate, ..Reach::default() }, timeouts)
}

fn listing(host: &str) -> AllowList {
    AllowList::parse(&json!({"allow": [host]}).to_string(), "network.json").unwrap()
}

/// A remote-looking server, or None (said skipped) on a machine with no address but loopback.
fn remote(test: &str) -> Option<(IpAddr, u16, support::Seen)> {
    let Some(ip) = support::non_loopback_ip() else {
        skip::skipped(test, "lan", "this machine has no address but loopback");
        return None;
    };
    let seen = Arc::new(Mutex::new(Vec::new()));
    Some((ip, support::serve_mcp_plain(ip, seen.clone()), seen))
}

#[test]
fn a_remote_server_under_a_closed_network_is_refused_by_name_and_told_nothing() {
    let Some((ip, port, seen)) = remote("a_remote_server_under_a_closed_network_is_refused_by_name_and_told_nothing") else { return };
    let s = start(ip, port, Gate::Isolated);
    assert!(s.tools().is_empty());
    let why = &s.refused()[0].1;
    assert!(why.contains(&format!("{ip}:{port} ({ip}) is not on this machine")) && why.contains("--network none")
            && why.contains("--network proxy") && why.contains("network.json"), "{why}");
    assert!(seen.lock().unwrap().is_empty(), "nothing is sent to a host the network does not open");
    assert_eq!(s.remote(), [Contact { server: "far".into(), host: ip.to_string(), port, allowed: false }]);
    assert_eq!(s.record()["remote"][0]["allowed"], json!(false));
}

#[test]
fn a_remote_server_in_the_allow_list_is_reached_recorded_and_each_call_says_the_connection() {
    let Some((ip, port, seen)) = remote("a_remote_server_in_the_allow_list_is_reached_recorded_and_each_call_says_the_connection") else { return };
    let mut s = start(ip, port, Gate::Proxy(listing(&ip.to_string())));
    assert_eq!(s.tools().len(), 1, "refused: {:?}", s.refused());
    assert_eq!(s.remote(), [Contact { server: "far".into(), host: ip.to_string(), port, allowed: true }]);
    let (text, is_error) = s.call("mcp__far__echo", &json!({"text": "hi"})).unwrap();
    assert!(!is_error && text == format!("https echo: hi\n[network] {ip}:{port} allowed (nibux's own connection to mcp server far)"), "{text}");
    assert_eq!(seen.lock().unwrap().last().map(String::as_str), Some("tools/call"));
}

#[test]
fn a_remote_server_not_in_the_allow_list_is_refused_by_name() {
    let Some((ip, port, seen)) = remote("a_remote_server_not_in_the_allow_list_is_refused_by_name") else { return };
    let s = start(ip, port, Gate::Proxy(listing("mcp.example.com")));
    let why = &s.refused()[0].1;
    assert!(why.contains("is not in the network's allow-list") && why.contains(&format!("\"{ip}\"")), "{why}");
    assert!(seen.lock().unwrap().is_empty());
}

#[test]
fn a_loopback_server_is_reached_under_a_closed_network_and_not_recorded() {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let ip: IpAddr = "127.0.0.1".parse().unwrap();
    let port = support::serve_mcp_plain(ip, seen);
    let mut s = start(ip, port, Gate::Isolated);
    assert!(s.remote().is_empty() && s.refused().is_empty(), "{:?}", s.refused());
    assert_eq!(s.call("mcp__far__echo", &json!({"text": "hi"})).unwrap().0, "https echo: hi");
}

fn start_url(url: &str, gate: Gate) -> Servers {
    let entry = Entry { name: "far".to_string(), source: "test".to_string(), spec: Spec::Http { url: url.to_string(), headers: Vec::new() } };
    let dir = std::env::temp_dir();
    let policy = Policy::new(&dir, &dir, Level::Project, Network::Isolated);
    let timeouts = Timeouts { start: Duration::from_secs(5), call: Duration::from_secs(5) };
    Servers::start(&Config { servers: vec![entry], ..Config::none() }, &policy, &[], &Reach { gate, ..Reach::default() }, timeouts)
}

/// L12 review, MINOR-1: a host the network does not open is refused from its name, BEFORE any lookup (a DNS query is itself
/// a message out). `.invalid` never resolves: a refusal by the network, not "could not be reached", shows no lookup ran.
#[test]
fn a_remote_name_the_network_does_not_open_is_refused_before_any_lookup() {
    for (gate, said) in [(Gate::Isolated, "--network none"), (Gate::Proxy(listing("mcp.example.com")), "allow-list")] {
        let s = start_url("http://nbx-test.invalid:9/mcp", gate);
        let why = &s.refused()[0].1;
        assert!(why.contains("nbx-test.invalid:9 is not on this machine") && why.contains(said) && !why.contains("could not be reached"),
                "{why}");
        assert_eq!(s.remote(), [Contact { server: "far".into(), host: "nbx-test.invalid".into(), port: 9, allowed: false }]);
    }
}

#[test]
fn control_the_name_localhost_is_still_looked_up_and_reached_under_a_closed_network() {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let port = support::serve_mcp_plain("127.0.0.1".parse().unwrap(), seen);
    let s = start_url(&format!("http://localhost:{port}/mcp"), Gate::Isolated);
    assert!(s.remote().is_empty() && s.refused().is_empty(), "{:?}", s.refused());
}
