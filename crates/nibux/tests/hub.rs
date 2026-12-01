//! `nibux login`, `logout`, `whoami`, `models` against a fake hub on 127.0.0.1 (`common::hub_with`). Each run has the
//! test's own `~/.nibux` (`common`): the person's real login is never read or written.
mod common;

use common::{hub_with, HubRequest};
use serde_json::{json, Value};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::mpsc::Receiver;

/// A token as the hub makes them: `nbxu_` and 48 hexadecimal digits (the fake's own, no real one).
const TOKEN: &str = "nbxu_0123456789abcdef0123456789abcdef0123456789abcdef";

fn project(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("nibux-hub-bin-{}-{}", name, std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    let _ = fs::remove_dir_all(dir.with_extension("user-nibux"));
    fs::create_dir_all(&dir).unwrap();
    fs::create_dir_all(dir.with_extension("user-nibux")).unwrap();
    common::real(&dir)
}

fn token_file(p: &Path) -> PathBuf {
    p.with_extension("user-nibux").join("hub.json")
}

fn nibux(p: &Path) -> Command {
    let mut command = common::nibux_in(p);
    command.env_remove("NIBUX_HUB_URL");
    command
}

fn said(out: &Output) -> String {
    format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr))
}

fn code() -> (u16, Value) {
    (200, json!({"device_code": "dev-code-1", "user_code": "WDJB-MJHT", "verification_uri": "https://hub.example/device",
                 "verification_uri_complete": "https://hub.example/device?user_code=WDJB-MJHT", "expires_in": 900, "interval": 1}))
}

fn granted() -> (u16, Value) {
    (200, json!({"access_token": TOKEN, "token_type": "Bearer", "expires_in": 2_592_000, "expires_at": "2026-12-31T15:06:46.357Z",
                 "scope": "models:read agent",
                 "account": {"id": "acc-7", "display_name": "Ana"}}))
}

fn error(name: &str) -> (u16, Value) {
    (400, json!({"error": name}))
}

/// A login as `nibux login` keeps it, on the hub at `url`.
fn logged_in(p: &Path, url: &str) {
    let login = json!({"hub": url, "token": TOKEN, "expires_at": 1_798_675_200u64, "scope": "models:read agent",
                       "account": {"id": "acc-7", "display_name": "Ana"}});
    fs::write(token_file(p), login.to_string()).unwrap();
}

fn requests(seen: &Receiver<HubRequest>) -> Vec<HubRequest> {
    seen.try_iter().collect()
}

/// An address on this machine where nothing answers.
fn nobody() -> String {
    let free = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    format!("http://127.0.0.1:{}", free.local_addr().unwrap().port())
}

#[test]
fn a_login_shows_the_code_keeps_the_token_for_the_person_alone_and_never_shows_it() {
    if !common::test_home("a_login_shows_the_code_keeps_the_token_for_the_person_alone_and_never_shows_it") { return; }
    let p = project("login");
    let (url, seen) = hub_with(vec![("/api/auth/device/code", vec![code()]),
                                    ("/api/auth/device/token", vec![error("authorization_pending"), granted()])]);
    let out = nibux(&p).args(["login", "--hub-url", &url]).output().unwrap();
    assert_eq!(out.status.code(), Some(0), "{}", said(&out));
    let shown = said(&out);
    assert!(shown.contains("WDJB-MJHT") && shown.contains("https://hub.example/device"), "{shown}");
    assert!(shown.contains(&format!("logged in as Ana on {url}, expires on ")), "{shown}");
    assert!(!shown.contains(TOKEN), "the token is never shown: {shown}");
    let asked = requests(&seen);
    assert_eq!(asked[0].body, json!({"client_id": "nibux", "scope": "models:read agent"}));
    assert_eq!(asked.iter().filter(|r| r.line.starts_with("POST /api/auth/device/token ")).count(), 2, "{asked:?}");
    let kept: Value = serde_json::from_str(&fs::read_to_string(token_file(&p)).unwrap()).unwrap();
    assert_eq!((kept["hub"].as_str(), kept["token"].as_str()), (Some(url.as_str()), Some(TOKEN)));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(token_file(&p)).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600, "{mode:o}");
    }
}

#[test]
fn whoami_models_and_logout_use_the_token_and_a_session_never_records_it() {
    if !common::test_home("whoami_models_and_logout_use_the_token_and_a_session_never_records_it") { return; }
    let p = project("using");
    let who = json!({"account": {"id": "acc-7", "display_name": "Ana"}, "expires_at": "2026-12-31T10:00:00.000Z", "scope": "models:read agent"});
    let models = json!({"models": [{"slug": "qwen/qwen3-coder-7b", "family": "llm", "parameters": 7_615_616_512u64,
                                    "containerBytes": "15231233024", "contextTokens": 32768, "toolDialect": "json", "vision": false,
                                    "license": "apache-2.0", "nbxVersion": "0.2", "revision": "c03e6d358207e414f1eca0bb1891e29f1db0e242"}],
                        "total": 1});
    let (url, seen) = hub_with(vec![("/api/auth/whoami", vec![(200, who)]), ("/api/models?agent=1", vec![(200, models)]),
                                    ("/api/auth/device/revoke", vec![(200, json!({"revoked": true}))])]);
    logged_in(&p, &url);
    let whoami = nibux(&p).arg("whoami").output().unwrap();
    assert_eq!(whoami.status.code(), Some(0), "{}", said(&whoami));
    assert_eq!(String::from_utf8_lossy(&whoami.stdout).trim(), format!("logged in as Ana on {url}, expires on 2026-12-31"));
    let listed = nibux(&p).arg("models").output().unwrap();
    assert_eq!(listed.status.code(), Some(0), "{}", said(&listed));
    assert_eq!(String::from_utf8_lossy(&listed.stdout).trim(),
               "qwen/qwen3-coder-7b  family llm, parameters 7.6B, size 15.2 GB, context 32768, tools json, vision no, licence apache-2.0");
    let (model, _) = common::model(vec![common::says("Done.")]);
    let session = nibux(&p).args(["exec", "Say done.", "--base-url", &model, "--model", "m"]).output().unwrap();
    assert_eq!(session.status.code(), Some(0), "{}", said(&session));
    let journal = fs::read_to_string(common::session_of(&session)).unwrap();
    assert!(!journal.contains("nbxu_") && !said(&session).contains("nbxu_"), "a session never records the hub's token");
    let out = nibux(&p).arg("logout").output().unwrap();
    assert_eq!(out.status.code(), Some(0), "{}", said(&out));
    assert!(said(&out).contains("revoked") && !token_file(&p).exists(), "{}", said(&out));
    let asked = requests(&seen);
    let lines: Vec<&str> = asked.iter().map(|r| r.line.as_str()).collect();
    assert_eq!(lines, ["GET /api/auth/whoami HTTP/1.1", "GET /api/models?agent=1 HTTP/1.1", "POST /api/auth/device/revoke HTTP/1.1"]);
    assert!(asked.iter().all(|r| r.authorization.as_deref() == Some(&format!("Bearer {TOKEN}"))), "{asked:?}");
    for out in [&whoami, &listed, &out] {
        assert!(!said(out).contains(TOKEN), "{}", said(out));
    }
}

#[test]
fn a_refused_or_expired_code_logs_nobody_in_and_ends_1() {
    if !common::test_home("a_refused_or_expired_code_logs_nobody_in_and_ends_1") { return; }
    for (answer, words) in [("access_denied", "refused"), ("expired_token", "expired")] {
        let p = project(answer);
        let (url, _) = hub_with(vec![("/api/auth/device/code", vec![code()]), ("/api/auth/device/token", vec![error(answer)])]);
        let out = nibux(&p).args(["login", "--hub-url", &url]).output().unwrap();
        assert_eq!(out.status.code(), Some(1), "{answer}: {}", said(&out));
        assert!(said(&out).contains(words) && !token_file(&p).exists(), "{answer}: {}", said(&out));
    }
}

#[test]
fn without_a_login_whoami_models_and_logout_say_so_and_end_1() {
    if !common::test_home("without_a_login_whoami_models_and_logout_say_so_and_end_1") { return; }
    let p = project("nobody");
    for command in ["whoami", "models", "logout"] {
        let out = nibux(&p).arg(command).output().unwrap();
        assert_eq!(out.status.code(), Some(1), "{command}: {}", said(&out));
        assert!(said(&out).contains("not logged in") && said(&out).contains("nibux login"), "{command}: {}", said(&out));
    }
}

#[test]
fn a_login_the_hub_no_longer_accepts_is_removed_says_why_and_to_log_in_again() {
    if !common::test_home("a_login_the_hub_no_longer_accepts_is_removed_says_why_and_to_log_in_again") { return; }
    for (reason, why) in [("token_expired", "your login on"), ("invalid_token", "no longer knows this token")] {
        for command in ["whoami", "models"] {
            let p = project(&format!("{reason}-{command}"));
            let gone = || vec![(401, json!({"error": reason}))];
            let (url, _) = hub_with(vec![("/api/auth/whoami", gone()), ("/api/models?agent=1", gone())]);
            logged_in(&p, &url);
            let out = nibux(&p).arg(command).output().unwrap();
            assert_eq!(out.status.code(), Some(1), "{reason} {command}: {}", said(&out));
            let shown = said(&out);
            assert!(shown.contains(why) && shown.contains("hub.json") && shown.contains("removed") && shown.contains("nibux login"),
                    "{reason} {command}: {shown}");
            assert!(!token_file(&p).exists(), "{reason} {command}: the login the hub refused is kept");
            assert!(!shown.contains(TOKEN), "{shown}");
        }
    }
    // a 401 for another reason: log in again, said, and the file is the person's to remove
    let p = project("other-401");
    let (url, _) = hub_with(vec![("/api/auth/whoami", vec![(401, json!({"error": "something_else"}))])]);
    logged_in(&p, &url);
    let out = nibux(&p).arg("whoami").output().unwrap();
    assert_eq!(out.status.code(), Some(1), "{}", said(&out));
    assert!(said(&out).contains("log in again with `nibux login`") && token_file(&p).exists(), "{}", said(&out));
}

#[test]
fn a_revoke_answered_200_or_204_is_a_logout() {
    if !common::test_home("a_revoke_answered_200_or_204_is_a_logout") { return; }
    for status in [200u16, 204] {
        let p = project(&format!("revoke-{status}"));
        let body = if status == 200 { json!({"revoked": true}) } else { json!(null) };
        let (url, _) = hub_with(vec![("/api/auth/device/revoke", vec![(status, body)])]);
        logged_in(&p, &url);
        let out = nibux(&p).arg("logout").output().unwrap();
        assert_eq!(out.status.code(), Some(0), "{status}: {}", said(&out));
        assert!(said(&out).contains("revoked") && !token_file(&p).exists(), "{status}: {}", said(&out));
    }
}

#[test]
fn logout_with_the_hub_out_of_reach_removes_the_file_and_says_the_token_was_not_revoked() {
    if !common::test_home("logout_with_the_hub_out_of_reach_removes_the_file_and_says_the_token_was_not_revoked") { return; }
    let p = project("unreached");
    let url = nobody();
    logged_in(&p, &url);
    let out = nibux(&p).arg("logout").output().unwrap();
    assert_eq!(out.status.code(), Some(4), "{}", said(&out));
    assert!(!token_file(&p).exists(), "the file is removed all the same");
    let shown = said(&out);
    assert!(shown.contains("could not be reached") && shown.contains("NOT revoked") && shown.contains("/account"), "{shown}");
}

#[test]
fn a_project_cannot_choose_the_hub_and_the_hubs_commands_never_read_its_files() {
    if !common::test_home("a_project_cannot_choose_the_hub_and_the_hubs_commands_never_read_its_files") { return; }
    let p = project("project-hub");
    fs::create_dir_all(p.join(".nibux")).unwrap();
    fs::write(p.join(".nibux/settings.json"), r#"{"hub_url": "http://127.0.0.1:9"}"#).unwrap();
    let out = nibux(&p).args(["exec", "Do it.", "--trust-project", "--base-url", "http://127.0.0.1:9/v1", "--model", "m"]).output().unwrap();
    assert_eq!(out.status.code(), Some(64), "{}", said(&out));
    assert!(said(&out).contains("hub_url is not a project's to set") && said(&out).contains("~/.nibux/settings.json"), "{}", said(&out));
    let out = nibux(&p).arg("whoami").output().unwrap();
    assert_eq!(out.status.code(), Some(1), "the project's file is not read, nor asked about: {}", said(&out));
}

#[test]
fn the_token_goes_only_to_the_hub_that_gave_it() {
    if !common::test_home("the_token_goes_only_to_the_hub_that_gave_it") { return; }
    let p = project("other-hub");
    let (mine, _) = hub_with(vec![]);
    let (other, seen) = hub_with(vec![]);
    logged_in(&p, &mine);
    for command in ["whoami", "models", "logout"] {
        let out = nibux(&p).args([command, "--hub-url", &other]).output().unwrap();
        assert_eq!(out.status.code(), Some(64), "{command}: {}", said(&out));
        assert!(said(&out).contains(&format!("you are logged in on {mine}")) && said(&out).contains(&other), "{}", said(&out));
    }
    assert!(requests(&seen).is_empty(), "the other hub heard nothing");
    assert!(token_file(&p).exists(), "the login is kept");
}

#[cfg(unix)]
#[test]
fn a_link_at_the_token_files_place_is_refused_by_name_before_any_request() {
    if !common::test_home("a_link_at_the_token_files_place_is_refused_by_name_before_any_request") { return; }
    let p = project("link");
    let (url, seen) = hub_with(vec![("/api/auth/device/code", vec![code()])]);
    let elsewhere = p.join("elsewhere.json");
    fs::write(&elsewhere, json!({"hub": url, "token": TOKEN}).to_string()).unwrap();
    std::os::unix::fs::symlink(&elsewhere, token_file(&p)).unwrap();
    for argv in [vec!["whoami"], vec!["login", "--hub-url", &url], vec!["logout"]] {
        let out = nibux(&p).args(&argv).output().unwrap();
        assert_eq!(out.status.code(), Some(64), "{argv:?}: {}", said(&out));
        assert!(said(&out).contains("~/.nibux/hub.json is a link"), "{argv:?}: {}", said(&out));
    }
    assert!(requests(&seen).is_empty(), "nothing asked of the hub");
}

#[test]
fn ctrl_c_stops_a_login_waiting_for_its_code() {
    if !common::test_home("ctrl_c_stops_a_login_waiting_for_its_code") { return; }
    let p = project("ctrl-c");
    let pending: Vec<_> = (0..100).map(|_| error("authorization_pending")).collect();
    let (url, seen) = hub_with(vec![("/api/auth/device/code", vec![code()]), ("/api/auth/device/token", pending)]);
    let mut command = nibux(&p);
    command.args(["login", "--hub-url", &url]).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped());
    let child = common::interruptible(&mut command).spawn().unwrap();
    let wait = std::time::Duration::from_secs(20);
    while seen.recv_timeout(wait).expect("the hub is polled").line.starts_with("POST /api/auth/device/code") {}
    common::interrupt(&child);
    let out = child.wait_with_output().unwrap();
    assert_eq!(out.status.code(), Some(5), "{}", said(&out));
    assert!(said(&out).contains("stopped") && !token_file(&p).exists(), "{}", said(&out));
}

#[test]
fn a_hub_command_takes_only_the_hubs_options() {
    if !common::test_home("a_hub_command_takes_only_the_hubs_options") { return; }
    let p = project("usage");
    let out = nibux(&p).args(["login", "--model", "m"]).output().unwrap();
    assert_eq!(out.status.code(), Some(64), "{}", said(&out));
    assert!(said(&out).contains("--model is not an option of login"), "{}", said(&out));
}
