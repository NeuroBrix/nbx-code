//! The update check: once a day at most, in the background, never holding a command up; its answer shown on a later
//! run (one line on standard error, never under a JSON output); `nibux update` asks now and says the pip line. The
//! index is a fake on 127.0.0.1 named by the person's setting `update_index`: no test reaches a real host. Each run
//! has the test's own `~/.nibux` (`common`).
mod common;

use serde_json::{json, Value};
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

fn project(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("nibux-update-bin-{}-{}", name, std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    let _ = fs::remove_dir_all(dir.with_extension("user-nibux"));
    fs::create_dir_all(&dir).unwrap();
    fs::create_dir_all(dir.with_extension("user-nibux")).unwrap();
    common::real(&dir)
}

fn user(p: &Path) -> PathBuf {
    p.with_extension("user-nibux")
}

fn record(p: &Path) -> PathBuf {
    user(p).join("update.json")
}

/// nibux with its update check on (the default) and the fake index `index` named by the person's variable.
fn nibux(p: &Path, index: &str) -> Command {
    let mut command = common::nibux_in(p);
    command.env_remove("NIBUX_UPDATE_CHECK").env("NIBUX_UPDATE_INDEX", index)
        .env_remove("NIBUX_MODEL").env_remove("NIBUX_BASE_URL").env_remove("NIBUX_HUB_URL");
    command
}

fn said(out: &Output) -> String {
    format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr))
}

/// The version as the package index and `nibux --version` spell it (PEP 440): Cargo's `0.1.0-dev0` is `0.1.0.dev0`.
fn installed() -> String {
    let cargo = env!("CARGO_PKG_VERSION");
    match cargo.split_once('-') {
        Some((release, pre)) if pre.starts_with("dev") => format!("{release}.{pre}"),
        Some((release, pre)) => format!("{release}{}", pre.replace('.', "")),
        None => cargo.to_string(),
    }
}

/// One request the fake index received: its request line and its headers (names in lower case).
#[derive(Debug)]
struct Seen {
    line: String,
    headers: Vec<(String, String)>,
}

/// A fake package index on 127.0.0.1: every request is sent to the receiver, then answered, after `delay`, with
/// PyPI's JSON of a project whose latest version is `latest`.
fn index(latest: &str, delay: Duration) -> (String, Receiver<Seen>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
    let body = json!({"info": {"name": "nbx-code", "version": latest}, "releases": {}}).to_string();
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { return };
            let (tx, body) = (tx.clone(), body.clone());
            std::thread::spawn(move || {
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut line = String::new();
                let _ = reader.read_line(&mut line);
                let mut headers = Vec::new();
                loop {
                    let mut header = String::new();
                    if reader.read_line(&mut header).unwrap_or(0) == 0 || header == "\r\n" { break; }
                    let (name, value) = header.split_once(':').unwrap_or((&header, ""));
                    headers.push((name.trim().to_ascii_lowercase(), value.trim().to_string()));
                }
                let _ = tx.send(Seen { line: line.trim_end().to_string(), headers });
                std::thread::sleep(delay);
                let out = format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                                  body.len());
                let _ = stream.write_all(out.as_bytes());
            });
        }
    });
    (url, rx)
}

/// What the record holds once `wanted` says so, within 20 s.
fn record_when(p: &Path, wanted: impl Fn(&Value) -> bool) -> Value {
    let end = Instant::now() + Duration::from_secs(20);
    loop {
        let found = fs::read_to_string(record(p)).ok().and_then(|t| serde_json::from_str::<Value>(&t).ok());
        if let Some(found) = found.filter(|v| wanted(v)) {
            return found;
        }
        assert!(Instant::now() < end, "{} never held what was wanted: {:?}", record(p).display(), fs::read_to_string(record(p)));
        std::thread::sleep(Duration::from_millis(100));
    }
}

fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs()
}

/// A check made earlier, as nibux keeps it: `latest` seen on `index` a minute ago.
fn checked(p: &Path, index: &str, latest: &str) {
    let kept = json!({"index": index, "checked_at": now() - 60, "latest": latest});
    fs::write(record(p), kept.to_string()).unwrap();
}

#[test]
fn the_check_never_holds_a_command_up_even_when_the_index_does_not_answer() {
    if !common::test_home("the_check_never_holds_a_command_up_even_when_the_index_does_not_answer") { return; }
    let p = project("slow");
    let (url, seen) = index("99.0.0", Duration::from_secs(30));
    let started = Instant::now();
    let out = nibux(&p, &url).arg("whoami").output().unwrap();
    let took = started.elapsed();
    assert_eq!(out.status.code(), Some(1), "not logged in: {}", said(&out));
    assert!(took < Duration::from_secs(10), "the command took {took:?}: the check held it up");
    let request = seen.recv_timeout(Duration::from_secs(20)).expect("the check was made, in the background");
    assert_eq!(request.line, "GET /pypi/nbx-code/json HTTP/1.1");
    assert!(!said(&out).contains("99.0.0"), "nothing known yet, nothing said: {}", said(&out));
}

#[test]
fn a_check_is_made_once_a_day_sends_nothing_of_the_person_and_its_answer_is_shown_on_a_later_run() {
    if !common::test_home("a_check_is_made_once_a_day_sends_nothing_of_the_person_and_its_answer_is_shown_on_a_later_run") { return; }
    let p = project("daily");
    let (url, seen) = index("99.0.0", Duration::ZERO);
    let first = nibux(&p, &url).arg("whoami").output().unwrap();
    assert_eq!(first.status.code(), Some(1), "{}", said(&first));
    let request = seen.recv_timeout(Duration::from_secs(20)).expect("one check");
    assert_eq!(request.line, "GET /pypi/nbx-code/json HTTP/1.1");
    let names: Vec<&str> = request.headers.iter().map(|(n, _)| n.as_str()).collect();
    assert!(names.iter().all(|n| ["host", "accept", "connection", "user-agent"].contains(n)), "nothing more is sent: {names:?}");
    let agent = request.headers.iter().find(|(n, _)| n == "user-agent").map(|(_, v)| v.as_str());
    assert_eq!(agent, Some(format!("nibux/{}", installed()).as_str()));
    let kept = record_when(&p, |v| v["latest"] == "99.0.0");
    assert_eq!(kept["index"], url.as_str(), "{kept}");

    let second = nibux(&p, &url).arg("whoami").output().unwrap();
    let stderr = String::from_utf8_lossy(&second.stderr);
    let notice: Vec<&str> = stderr.lines().filter(|l| l.contains("99.0.0")).collect();
    assert_eq!(notice.len(), 1, "one line: {stderr}");
    assert!(notice[0].contains(&installed()) && notice[0].contains("python -m pip install -U nbx-code"), "{stderr}");
    assert!(!String::from_utf8_lossy(&second.stdout).contains("99.0.0"), "on standard error only");
    std::thread::sleep(Duration::from_millis(1500));
    assert!(seen.try_recv().is_err(), "a second run on the same day asks nothing");
}

#[test]
fn nothing_is_said_under_a_json_output_and_the_text_view_says_it() {
    if !common::test_home("nothing_is_said_under_a_json_output_and_the_text_view_says_it") { return; }
    let p = project("json");
    let (url, seen) = index("99.0.0", Duration::ZERO);
    checked(&p, &url, "99.0.0");
    for format in ["json", "stream-json"] {
        let (model, _) = common::model(vec![common::says("Done.")]);
        let out = nibux(&p, &url).args(["exec", "Say done.", "--base-url", &model, "--model", "m", "--output-format", format])
            .output().unwrap();
        assert_eq!(out.status.code(), Some(0), "{format}: {}", said(&out));
        assert!(!said(&out).contains("99.0.0"), "{format}: nothing printed: {}", said(&out));
        for line in String::from_utf8_lossy(&out.stdout).lines() {
            assert!(serde_json::from_str::<Value>(line).is_ok(), "{format}: a line that is not JSON: {line}");
        }
    }
    let (model, _) = common::model(vec![common::says("Done.")]);
    let out = nibux(&p, &url).args(["exec", "Say done.", "--base-url", &model, "--model", "m", "--output-format", "text"])
        .output().unwrap();
    assert_eq!(out.status.code(), Some(0), "{}", said(&out));
    assert!(String::from_utf8_lossy(&out.stderr).contains("99.0.0"), "the text view says it: {}", said(&out));
    assert!(seen.try_recv().is_err(), "checked a minute ago: nothing asked");
}

#[test]
fn the_setting_and_the_variable_turn_the_check_and_its_notice_off() {
    if !common::test_home("the_setting_and_the_variable_turn_the_check_and_its_notice_off") { return; }
    let p = project("off");
    let (url, seen) = index("99.0.0", Duration::ZERO);
    fs::write(user(&p).join("settings.json"), r#"{"update_check": false}"#).unwrap();
    let out = nibux(&p, &url).arg("whoami").output().unwrap();
    assert_eq!(out.status.code(), Some(1), "{}", said(&out));
    fs::remove_file(user(&p).join("settings.json")).unwrap();
    let out = nibux(&p, &url).arg("whoami").env("NIBUX_UPDATE_CHECK", "false").output().unwrap();
    assert_eq!(out.status.code(), Some(1), "{}", said(&out));
    std::thread::sleep(Duration::from_millis(1500));
    assert!(seen.try_recv().is_err(), "the setting, then the variable: no request");
    assert!(!record(&p).exists(), "nothing kept");
    checked(&p, &url, "99.0.0");
    let out = nibux(&p, &url).arg("whoami").env("NIBUX_UPDATE_CHECK", "false").output().unwrap();
    assert!(!said(&out).contains("99.0.0"), "turned off, a check made earlier is not shown: {}", said(&out));
}

#[test]
fn a_project_cannot_turn_the_check_on_or_off_nor_name_its_index() {
    if !common::test_home("a_project_cannot_turn_the_check_on_or_off_nor_name_its_index") { return; }
    let p = project("project");
    let (url, _) = index("99.0.0", Duration::ZERO);
    for (file, text, key) in [("settings.json", r#"{"update_check": false}"#, "update_check"),
                              ("settings.local.json", r#"{"update_check": true}"#, "update_check"),
                              ("settings.json", r#"{"update_index": "http://127.0.0.1:9"}"#, "update_index")] {
        let _ = fs::remove_dir_all(p.join(".nibux"));
        fs::create_dir_all(p.join(".nibux")).unwrap();
        fs::write(p.join(".nibux").join(file), text).unwrap();
        let out = nibux(&p, &url).args(["exec", "Say done.", "--base-url", "http://127.0.0.1:9/v1", "--model", "m", "--trust-project"])
            .output().unwrap();
        assert_eq!(out.status.code(), Some(64), "{file} {text}: {}", said(&out));
        assert!(said(&out).contains(&format!("{key} is not a project's to set")), "{file} {text}: {}", said(&out));
    }
}

/// A fake `pip`, `pip3`, `python` and `python3` in `folder`: each writes `marker` when run.
fn fake_installers(folder: &Path, marker: &Path) {
    fs::create_dir_all(folder).unwrap();
    for name in ["pip", "pip3", "python", "python3"] {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let script = folder.join(name);
            fs::write(&script, format!("#!/bin/sh\necho \"$0 $*\" >> '{}'\n", marker.display())).unwrap();
            fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
        }
        #[cfg(windows)]
        fs::write(folder.join(format!("{name}.cmd")), format!("@echo %0 %* >> \"{}\"\r\n", marker.display())).unwrap();
    }
}

#[test]
fn nibux_update_asks_now_says_both_versions_and_the_pip_line_and_installs_nothing() {
    if !common::test_home("nibux_update_asks_now_says_both_versions_and_the_pip_line_and_installs_nothing") { return; }
    let p = project("update");
    let (url, seen) = index("99.0.0", Duration::ZERO);
    let (tools, marker) = (p.with_extension("tools"), p.with_extension("installed"));
    fake_installers(&tools, &marker);
    let path = std::env::join_paths(std::iter::once(tools.clone()).chain(std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default())))
        .unwrap();
    let out = nibux(&p, &url).arg("update").env("PATH", path).output().unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert_eq!(out.status.code(), Some(0), "{}", said(&out));
    assert!(seen.recv_timeout(Duration::from_secs(5)).is_ok(), "asked now, in the foreground");
    assert!(stdout.contains(&installed()) && stdout.contains("99.0.0"), "both versions: {stdout}");
    assert!(stdout.contains("python -m pip install -U nbx-code") && stdout.contains("python -m pip install -U nibux"), "{stdout}");
    assert!(!marker.exists(), "nothing was installed: {:?}", fs::read_to_string(&marker));
    assert_eq!(record_when(&p, |v| v["latest"] == "99.0.0")["index"], url.as_str());

    let free = TcpListener::bind("127.0.0.1:0").unwrap();
    let nobody = format!("http://127.0.0.1:{}", free.local_addr().unwrap().port());
    drop(free);
    let out = nibux(&p, &nobody).arg("update").output().unwrap();
    assert_eq!(out.status.code(), Some(4), "the index unreached: {}", said(&out));
    assert!(said(&out).contains(&nobody), "{}", said(&out));
}

#[test]
fn nibux_update_takes_the_index_options_only() {
    if !common::test_home("nibux_update_takes_the_index_options_only") { return; }
    let p = project("words");
    let (url, seen) = index("99.0.0", Duration::ZERO);
    for words in [&["update", "now"][..], &["update", "--model", "m"], &["update", "--continue"]] {
        let out = nibux(&p, &url).args(words).output().unwrap();
        assert_eq!(out.status.code(), Some(64), "{words:?}: {}", said(&out));
    }
    assert!(seen.try_recv().is_err(), "a refused command asks nothing");
}
