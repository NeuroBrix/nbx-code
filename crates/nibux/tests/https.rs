//! The model's API and an HTTP MCP server over https, through the `nibux` command (design page §34): scripted https
//! servers (rustls's server side, a certificate for `localhost` made at test time) reached with their CA added by
//! `--ca-file`; without it, or with an expired certificate, refused by name with the server's host.
#![cfg(any(target_os = "linux", target_os = "macos", windows))]
mod common;
#[path = "../../nibux-tls/tests/support/mod.rs"]
mod support;

use serde_json::{json, Value};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Output;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use support::{serve, Leaf, Pki, Served};

/// An https model answering every completion with `answer`.
fn model(leaf: &Leaf, answer: &'static str) -> String {
    let port = serve(leaf, move |served: &mut Served| {
        let _ = support::read_request(served);
        let chunk = json!({"choices": [{"index": 0, "delta": {"content": answer}, "finish_reason": "stop"}]});
        let _ = write!(served, "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\ndata: {chunk}\n\ndata: [DONE]\n\n");
    });
    format!("https://localhost:{port}/v1")
}

/// An https model answering each completion with the next of `answers` (a message's delta), the last one again after.
fn script(leaf: &Leaf, answers: Vec<Value>) -> String {
    let next = AtomicUsize::new(0);
    let port = serve(leaf, move |served: &mut Served| {
        let (head, _) = support::read_request(served);
        if common::answered_models_list(served, &head, &common::no_models()) {
            return;
        }
        let answer = &answers[next.fetch_add(1, Ordering::SeqCst).min(answers.len() - 1)];
        let finish = if answer["tool_calls"].is_array() { "tool_calls" } else { "stop" };
        let chunk = json!({"choices": [{"index": 0, "delta": answer, "finish_reason": finish}]});
        let _ = write!(served, "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\ndata: {chunk}\n\ndata: [DONE]\n\n");
    });
    format!("https://localhost:{port}/v1")
}

fn project(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("nibux-https-{}-{}", name, std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    common::real(&dir)
}

/// `nibux exec` in `p`, a test folder as its `~/.nibux` (`common`), `SSL_CERT_FILE` as `ssl_cert_file` says (the
/// person's own is never inherited).
fn exec_with(p: &Path, url: &str, extra: &[&str], ssl_cert_file: Option<&Path>) -> Output {
    let mut command = common::nibux_at_home(p, &p.join("user"));
    command.args(["exec", "Say hello.", "--base-url", url, "--model", "m"]).args(extra).env_remove("SSL_CERT_FILE");
    if let Some(file) = ssl_cert_file {
        command.env("SSL_CERT_FILE", file);
    }
    command.output().unwrap()
}

fn exec(p: &Path, url: &str, extra: &[&str]) -> Output {
    exec_with(p, url, extra, None)
}

fn last(out: &Output) -> Value {
    let text = String::from_utf8_lossy(&out.stdout);
    serde_json::from_str(text.lines().last().unwrap_or("null")).unwrap_or(Value::Null)
}

#[test]
fn a_task_runs_against_an_https_model_whose_ca_is_added_with_ca_file() {
    if !common::test_home("a_task_runs_against_an_https_model_whose_ca_is_added_with_ca_file") { return; }
    let (p, pki) = (project("valid"), Pki::new("bin-valid"));
    let url = model(&pki.leaf(&["localhost"]), "Hello over https.");
    let out = exec(&p, &url, &["--ca-file", pki.ca_file.to_str().unwrap()]);
    assert_eq!(out.status.code(), Some(0), "{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    assert_eq!((last(&out)["outcome"].clone(), last(&out)["answer"].clone()), (json!("done"), json!("Hello over https.")));
}

#[test]
fn an_https_model_without_its_ca_or_with_an_expired_certificate_is_refused_by_name() {
    if !common::test_home("an_https_model_without_its_ca_or_with_an_expired_certificate_is_refused_by_name") { return; }
    let (p, pki) = (project("refused"), Pki::new("bin-refused"));
    let unknown = model(&pki.leaf(&["localhost"]), "never");
    let expired = model(&pki.expired(&["localhost"]), "never");
    let ca = ["--ca-file", pki.ca_file.to_str().unwrap()];
    for (url, extra, said) in [(&unknown, &[][..], "its issuer is unknown"), (&expired, &ca[..], "it has expired")] {
        let out = exec(&p, url, extra);
        let end = last(&out);
        let why = end["why"].as_str().unwrap_or_default();
        let host = url.trim_start_matches("https://").trim_end_matches("/v1");
        assert_eq!(end["outcome"], "failed", "{}", String::from_utf8_lossy(&out.stderr));
        assert!(support::refused_for(why, said) && why.contains(host), "{why}");
    }
}

/// The test's `~/.nibux/mcp.json`: one server `secure` at `url`.
fn user_mcp(p: &Path, url: &str) {
    fs::create_dir_all(p.join("user")).unwrap();
    fs::write(p.join("user/mcp.json"), json!({"mcpServers": {"secure": {"url": url}}}).to_string()).unwrap();
}

fn header(out: &Output) -> Value {
    let session = last(out)["session"].as_str().unwrap_or_default().to_string();
    let text = fs::read_to_string(&session).unwrap_or_else(|e| panic!("{session}: {e}; {}", String::from_utf8_lossy(&out.stderr)));
    serde_json::from_str::<Value>(text.lines().next().unwrap()).unwrap()["data"]["header"].clone()
}

#[test]
fn an_mcp_tool_of_a_server_over_https_is_called_in_a_task_with_the_ca_added() {
    if !common::test_home("an_mcp_tool_of_a_server_over_https_is_called_in_a_task_with_the_ca_added") { return; }
    let (p, pki) = (project("mcp"), Pki::new("bin-mcp"));
    let seen = Arc::new(Mutex::new(Vec::new()));
    let mcp_port = serve(&pki.leaf(&["localhost"]), support::mcp_echo(seen.clone()));
    user_mcp(&p, &format!("https://localhost:{mcp_port}/mcp"));
    let call = json!({"tool_calls": [{"index": 0, "id": "c1", "type": "function",
                                      "function": {"name": "mcp__secure__echo", "arguments": "{\"text\": \"hi\"}"}}]});
    let url = script(&pki.leaf(&["localhost"]), vec![call, json!({"content": "Echoed."})]);
    let out = exec(&p, &url, &["--ca-file", pki.ca_file.to_str().unwrap(), "--approve", "free"]);
    assert_eq!(last(&out)["outcome"], "done", "{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(text.lines().any(|l| l.contains("\"tool\":\"mcp__secure__echo\"") && l.contains("https echo: hi")), "{text}");
    assert_eq!(seen.lock().unwrap().last().map(String::as_str), Some("tools/call"));
    assert_eq!(header(&out)["mcp"]["servers"][0]["url"], json!(format!("https://localhost:{mcp_port}/mcp")));
}

#[test]
fn an_mcp_server_over_https_with_an_expired_certificate_is_refused_by_name_and_the_session_goes_on() {
    if !common::test_home("an_mcp_server_over_https_with_an_expired_certificate_is_refused_by_name_and_the_session_goes_on") { return; }
    let (p, pki) = (project("mcp-expired"), Pki::new("bin-mcp-expired"));
    let mcp_port = serve(&pki.expired(&["localhost"]), support::mcp_echo(Arc::new(Mutex::new(Vec::new()))));
    user_mcp(&p, &format!("https://localhost:{mcp_port}/mcp"));
    let url = model(&pki.leaf(&["localhost"]), "Nothing to call.");
    let out = exec(&p, &url, &["--ca-file", pki.ca_file.to_str().unwrap()]);
    assert_eq!(last(&out)["outcome"], "done", "{}", String::from_utf8_lossy(&out.stderr));
    let refused = header(&out)["mcp"]["refused"][0]["why"].as_str().unwrap_or_default().to_string();
    assert!(support::refused_for(&refused, "it has expired") && refused.contains(&format!("localhost:{mcp_port}")), "{refused}");
}

#[test]
fn tls_roots_bundled_with_the_ca_added_runs_and_the_header_records_the_anchors_an_unknown_choice_is_refused() {
    if !common::test_home("tls_roots_bundled_with_the_ca_added_runs_and_the_header_records_the_anchors_an_unknown_choice_is_refused") { return; }
    let (p, pki) = (project("roots"), Pki::new("bin-roots"));
    let url = model(&pki.leaf(&["localhost"]), "Hello, bundled.");
    let ca = pki.ca_file.to_str().unwrap();
    let out = exec(&p, &url, &["--tls-roots", "bundled", "--ca-file", ca]);
    assert_eq!(last(&out)["outcome"], "done", "{}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(header(&out)["tls"], json!({"roots": "bundled", "ca_files": [ca]}));
    let refused = exec(&p, &url, &["--tls-roots", "none"]);
    assert_eq!(refused.status.code(), Some(64));
    assert!(String::from_utf8_lossy(&refused.stderr).contains("no --tls-roots \"none\"; it is system or bundled"));
}

#[test]
fn ssl_cert_file_adds_the_ca_as_ca_file_does() {
    if !common::test_home("ssl_cert_file_adds_the_ca_as_ca_file_does") { return; }
    let (p, pki) = (project("env"), Pki::new("bin-env"));
    let url = model(&pki.leaf(&["localhost"]), "Hello, variable.");
    let out = exec_with(&p, &url, &[], Some(&pki.ca_file));
    assert_eq!(last(&out)["answer"], "Hello, variable.", "{}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(header(&out)["tls"], json!({"roots": "system", "ca_files": [pki.ca_file]}));
}
