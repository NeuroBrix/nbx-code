//! The MCP client against an HTTP MCP server over https (rustls's server side, certificates made at test time):
//! started, listed and called with the test CA added; an expired certificate, one for another host and one of an
//! unknown issuer refused by name with the server's host, and no MCP message sent to it.
#[path = "../../nibux-tls/tests/support/mod.rs"]
mod support;

use nibux_mcp::{Config, Entry, Reach, Servers, Spec, Timeouts};
use nibux_sandbox::{Level, Network, Policy};
use nibux_tls::{Settings, Tls};
use serde_json::json;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use support::{serve, Leaf, Pki};

fn mcp(leaf: &Leaf, seen: Arc<Mutex<Vec<String>>>) -> u16 {
    serve(leaf, support::mcp_echo(seen))
}

fn start(port: u16, pki: &Pki) -> Servers {
    let entry = Entry { name: "secure".to_string(), source: "test".to_string(),
                        spec: Spec::Http { url: format!("https://localhost:{port}/mcp"), headers: Vec::new() } };
    let dir = std::env::temp_dir();
    let policy = Policy::new(&dir, &dir, Level::Project, Network::Isolated);
    let reach = Reach { tls: Tls::new(Settings { ca_files: vec![pki.ca_file.clone()], ..Settings::default() }), ..Reach::default() };
    let timeouts = Timeouts { start: Duration::from_secs(5), call: Duration::from_secs(5) };
    Servers::start(&Config { servers: vec![entry], ..Config::none() }, &policy, &[], &reach, timeouts)
}

#[test]
fn an_mcp_server_over_https_whose_ca_is_added_starts_lists_and_answers_a_call() {
    let pki = Pki::new("mcp-valid");
    let seen = Arc::new(Mutex::new(Vec::new()));
    let port = mcp(&pki.leaf(&["localhost"]), seen.clone());
    let mut s = start(port, &pki);
    assert_eq!(s.tools().iter().map(|t| t.name.as_str()).collect::<Vec<_>>(), ["mcp__secure__echo"], "refused: {:?}", s.refused());
    assert_eq!(s.call("mcp__secure__echo", &json!({"text": "hi"})), Some(("https echo: hi".to_string(), false)));
    assert_eq!(*seen.lock().unwrap(), ["initialize", "notifications/initialized", "tools/list", "tools/call"]);
    assert_eq!(s.record()["servers"][0]["url"], json!(format!("https://localhost:{port}/mcp")));
}

#[test]
fn an_mcp_server_over_https_with_a_bad_certificate_is_refused_by_name_and_told_nothing() {
    let pki = Pki::new("mcp-refused");
    for (leaf, said) in [(pki.expired(&["localhost"]), "it has expired"), (pki.leaf(&["elsewhere.example"]), "not for this host"),
                         (support::stranger(&["localhost"]), "its issuer is unknown")] {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let port = mcp(&leaf, seen.clone());
        let s = start(port, &pki);
        assert!(s.tools().is_empty());
        let (server, why) = &s.refused()[0];
        assert!(server == "secure" && why.contains("mcp server secure not started") && support::refused_for(why, said)
                && why.contains(&format!("localhost:{port}")), "{why}");
        assert!(seen.lock().unwrap().is_empty(), "no MCP message reaches a server whose certificate is refused");
    }
}
