//! nibux's own MCP connections obey the session's network (design page §35), through the `nibux` command:
//! a server on an address of this machine that is not a loopback one stands for a remote host. `--network none`:
//! refused by name, said on screen and in the header; `--network proxy` with the host in the test's
//! `~/.nibux/network.json`: reached, one line on screen, recorded in the header; not listed: refused.
#![cfg(any(target_os = "linux", target_os = "macos", windows))]
mod common;
#[path = "../../nibux-tls/tests/support/mod.rs"]
mod support;

use serde_json::{json, Value};
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{IpAddr, TcpListener};
use std::path::{Path, PathBuf};
use std::process::Output;
use std::sync::{Arc, Mutex};
use std::thread;

/// A plain local model answering every completion "Nothing to call."
fn model() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://127.0.0.1:{}/v1", listener.local_addr().unwrap().port());
    thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut length = 0usize;
            loop {
                let mut line = String::new();
                if reader.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" { break; }
                if let Some(v) = line.to_ascii_lowercase().strip_prefix("content-length:") { length = v.trim().parse().unwrap_or(0); }
            }
            let _ = reader.read_exact(&mut vec![0u8; length]);
            let chunk = json!({"choices": [{"index": 0, "delta": {"content": "Nothing to call."}, "finish_reason": "stop"}]});
            let _ = write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\ndata: {chunk}\n\ndata: [DONE]\n\n");
        }
    });
    url
}

/// A project whose test `~/.nibux` (`user/`) names one server `far` at `url`, and `allow` in its network.json.
fn project(name: &str, url: &str, allow: &[&str]) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("nibux-mcp-net-{}-{}", name, std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("user")).unwrap();
    fs::write(dir.join("user/mcp.json"), json!({"mcpServers": {"far": {"url": url}}}).to_string()).unwrap();
    fs::write(dir.join("user/network.json"), json!({"allow": allow}).to_string()).unwrap();
    common::real(&dir)
}

fn exec(p: &Path, extra: &[&str]) -> Output {
    common::nibux_at_home(p, &p.join("user")).args(["exec", "Anything.", "--base-url", &model(), "--model", "m"]).args(extra)
        .output().unwrap()
}

fn lines(out: &Output) -> Vec<Value> {
    String::from_utf8_lossy(&out.stdout).lines().filter_map(|l| serde_json::from_str(l).ok()).collect()
}

fn header(out: &Output) -> Value {
    let session = lines(out).last().map(|l| l["session"].as_str().unwrap_or_default().to_string()).unwrap_or_default();
    let text = fs::read_to_string(&session).unwrap_or_else(|e| panic!("{session}: {e}; {}", String::from_utf8_lossy(&out.stderr)));
    serde_json::from_str::<Value>(text.lines().next().unwrap()).unwrap()["data"]["header"].clone()
}

/// The remote-looking server, or None (said skipped) without bubblewrap or an address but loopback.
fn remote(test: &str) -> Option<(IpAddr, u16, support::Seen)> {
    if !common::test_home(test) { return None; }
    let Some(ip) = support::non_loopback_ip() else {
        common::skipped(test, "lan", "this machine has no address but loopback");
        return None;
    };
    let seen = Arc::new(Mutex::new(Vec::new()));
    Some((ip, support::serve_mcp_plain(ip, seen.clone()), seen))
}

#[test]
fn a_remote_mcp_server_is_refused_by_name_under_network_none_said_on_screen_and_in_the_header() {
    let Some((ip, port, seen)) = remote("a_remote_mcp_server_is_refused_by_name_under_network_none_said_on_screen_and_in_the_header") else { return };
    let p = project("none", &format!("http://{ip}:{port}/mcp"), &[&ip.to_string()]);
    let out = exec(&p, &[]);
    let said = lines(&out).into_iter().find(|l| l["event"] == "mcp").expect("one line says the server refused");
    let why = said["refused"].as_str().unwrap_or_default();
    assert!(said["server"] == "far" && why.contains("is not on this machine") && why.contains("--network proxy"), "{said}");
    assert_eq!(header(&out)["mcp"]["remote"], json!([{"server": "far", "host": ip.to_string(), "port": port, "allowed": false}]));
    assert!(seen.lock().unwrap().is_empty(), "nothing sent");
}

#[test]
fn a_remote_mcp_server_in_the_allow_list_is_reached_under_network_proxy_one_line_on_screen() {
    let Some((ip, port, seen)) = remote("a_remote_mcp_server_in_the_allow_list_is_reached_under_network_proxy_one_line_on_screen") else { return };
    let p = project("listed", &format!("http://{ip}:{port}/mcp"), &[&ip.to_string()]);
    let out = exec(&p, &["--network", "proxy"]);
    let said: Vec<Value> = lines(&out).into_iter().filter(|l| l["event"] == "mcp").collect();
    assert_eq!(said, [json!({"event": "mcp", "server": "far", "remote": format!("{ip}:{port}"), "allowed": true, "level": "project"})],
               "{}", String::from_utf8_lossy(&out.stderr));
    let h = header(&out);
    assert_eq!(h["mcp"]["remote"], json!([{"server": "far", "host": ip.to_string(), "port": port, "allowed": true}]));
    assert_eq!(h["mcp"]["servers"][0]["tools"], json!(["mcp__far__echo"]));
    assert_eq!(seen.lock().unwrap().first().map(String::as_str), Some("initialize"));
    let text = exec(&p, &["--network", "proxy", "--view", "text"]);
    let screen = String::from_utf8_lossy(&text.stdout);
    assert!(screen.contains(&format!("mcp server far: reached {ip}:{port}, a host not on this machine")), "{screen}");
}

#[test]
fn a_remote_mcp_server_not_in_the_allow_list_is_refused_under_network_proxy() {
    let Some((ip, port, seen)) = remote("a_remote_mcp_server_not_in_the_allow_list_is_refused_under_network_proxy") else { return };
    let p = project("unlisted", &format!("http://{ip}:{port}/mcp"), &["pypi.org"]);
    let out = exec(&p, &["--network", "proxy"]);
    let said = lines(&out).into_iter().find(|l| l["event"] == "mcp").expect("one line says the server refused");
    assert!(said["refused"].as_str().unwrap_or_default().contains("is not in the network's allow-list"), "{said}");
    assert!(seen.lock().unwrap().is_empty());
}
