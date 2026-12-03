//! nibux's own connections through the person's proxy, through the `nibux` command (design page §36): `HTTPS_PROXY`
//! with credentials (sent as `Proxy-Authorization`, recorded and shown nowhere: the header keeps the proxy's
//! host:port), `NO_PROXY` reached directly, the setting `proxy` above the variables (`none` turns it off), a variable
//! that is not a proxy refused by name.
#![cfg(any(target_os = "linux", target_os = "macos", windows))]
mod common;
#[path = "../../nibux-tls/tests/support/mod.rs"]
mod support;

use serde_json::{json, Value};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Output;
use support::{connect_proxy, serve, Pki, Served};

const VARS: [&str; 6] = ["HTTPS_PROXY", "https_proxy", "HTTP_PROXY", "http_proxy", "NO_PROXY", "no_proxy"];

/// An https model named `api.nibux.test` (a name that resolves nowhere: only a proxy reaches it) answering "Hello.".
fn model(pki: &Pki) -> String {
    let port = serve(&pki.leaf(&["api.nibux.test"]), |served: &mut Served| {
        let _ = support::read_request(served);
        let chunk = json!({"choices": [{"index": 0, "delta": {"content": "Hello."}, "finish_reason": "stop"}]});
        let _ = write!(served, "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\ndata: {chunk}\n\ndata: [DONE]\n\n");
    });
    format!("https://api.nibux.test:{port}/v1")
}

fn project(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("nibux-proxy-{}-{}", name, std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    common::real(&dir)
}

/// `nibux exec` with exactly the proxy variables `vars` (the person's own are never inherited).
fn exec(p: &Path, url: &str, pki: &Pki, vars: &[(&str, String)], extra: &[&str]) -> Output {
    let mut command = common::nibux_at_home(p, &p.join("user"));
    command.args(["exec", "Say hello.", "--base-url", url, "--model", "m", "--ca-file", pki.ca_file.to_str().unwrap()]).args(extra);
    for var in VARS {
        command.env_remove(var);
    }
    command.envs(vars.iter().map(|(k, v)| (*k, v.as_str())));
    command.output().unwrap()
}

fn last(out: &Output) -> Value {
    serde_json::from_str(String::from_utf8_lossy(&out.stdout).lines().last().unwrap_or("null")).unwrap_or(Value::Null)
}

fn said(out: &Output) -> String {
    format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr))
}

fn journal(out: &Output) -> String {
    fs::read_to_string(last(out)["session"].as_str().unwrap_or_default()).unwrap_or_else(|e| panic!("{e}: {}", said(out)))
}

fn header(out: &Output) -> Value {
    serde_json::from_str::<Value>(journal(out).lines().next().unwrap()).unwrap()["data"]["header"].clone()
}

#[test]
fn the_model_is_reached_through_https_proxy_its_credentials_sent_and_never_recorded() {
    if !common::test_home("the_model_is_reached_through_https_proxy_its_credentials_sent_and_never_recorded") { return; }
    let (p, pki) = (project("env"), Pki::new("bin-proxy"));
    let url = model(&pki);
    let (proxy, asked) = connect_proxy(None);
    let out = exec(&p, &url, &pki, &[("HTTPS_PROXY", format!("http://alice:s3cret@127.0.0.1:{proxy}"))], &[]);
    assert_eq!(last(&out)["outcome"], "done", "{}", said(&out));
    let tunnel = asked.lock().unwrap()[0].clone();
    assert!(tunnel.starts_with("CONNECT api.nibux.test:") && tunnel.contains("Proxy-Authorization: Basic YWxpY2U6czNjcmV0"), "{tunnel}");
    assert_eq!(header(&out)["proxy"], json!({"https": format!("127.0.0.1:{proxy}"), "http": null, "from": "HTTPS_PROXY, HTTP_PROXY, NO_PROXY"}));
    for place in [said(&out), journal(&out)] {
        assert!(!place.contains("s3cret") && !place.contains("alice"), "the credentials are nowhere: {place}");
    }
}

#[test]
fn no_proxy_is_reached_directly_and_the_setting_proxy_wins_over_the_variables() {
    if !common::test_home("no_proxy_is_reached_directly_and_the_setting_proxy_wins_over_the_variables") { return; }
    let (p, pki) = (project("setting"), Pki::new("bin-proxy-setting"));
    let url = model(&pki);
    let (proxy, asked) = connect_proxy(None);
    let (refusing, refused) = connect_proxy(Some("403 Forbidden"));
    let env = || vec![("HTTPS_PROXY", format!("http://127.0.0.1:{refusing}"))];
    let bypassed = exec(&p, &url, &pki, &[env(), vec![("NO_PROXY", "nibux.test".to_string())]].concat(), &[]);
    assert_eq!(last(&bypassed)["outcome"], "failed", "direct: the name resolves nowhere: {}", said(&bypassed));
    assert!(refused.lock().unwrap().is_empty(), "a NO_PROXY host never reaches the proxy");
    let flag = exec(&p, &url, &pki, &env(), &["--proxy", &format!("http://127.0.0.1:{proxy}")]);
    assert_eq!(last(&flag)["outcome"], "done", "{}", said(&flag));
    assert_eq!(header(&flag)["proxy"]["from"], "setting proxy");
    fs::write(p.join("user/settings.json"), json!({"proxy": "none"}).to_string()).unwrap();
    let off = exec(&p, &url, &pki, &env(), &[]);
    assert_eq!(last(&off)["outcome"], "failed", "{}", said(&off));
    assert_eq!(header(&off)["proxy"], Value::Null);
    // the one run through the proxy (`--proxy`) made two tunnels: the models list read at the start, the completion
    assert!(refused.lock().unwrap().is_empty() && asked.lock().unwrap().len() == 2, "none: no proxy at all");
}

#[test]
fn a_variable_or_a_setting_that_is_not_a_proxy_is_refused_by_name_its_credentials_unsaid() {
    if !common::test_home("a_variable_or_a_setting_that_is_not_a_proxy_is_refused_by_name_its_credentials_unsaid") { return; }
    let (p, pki) = (project("bad"), Pki::new("bin-proxy-bad"));
    let out = exec(&p, "https://api.nibux.test/v1", &pki, &[("HTTPS_PROXY", "socks5://bob:hunter2@h:1080".to_string())], &[]);
    assert_ne!(out.status.code(), Some(0));
    assert!(said(&out).contains("HTTPS_PROXY") && said(&out).contains("not an http:// proxy") && !said(&out).contains("hunter2"), "{}", said(&out));
    let out = exec(&p, "https://api.nibux.test/v1", &pki, &[], &["--proxy", "https://bob:hunter2@h:443"]);
    assert_eq!(out.status.code(), Some(64), "{}", said(&out));
    assert!(said(&out).contains("--proxy") && said(&out).contains("https:// proxy is not spoken") && !said(&out).contains("hunter2"), "{}", said(&out));
}
