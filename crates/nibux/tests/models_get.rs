//! `nibux models get <org/name>`: the hub's download asked with the person's token; a licence not yet accepted asked
//! at the terminal (typed `yes` only) and recorded on the hub, then the download asked again once; the file fetched
//! over https from the host the hub names (no token sent there), saved under the hub's file name checked to be a
//! plain `.nbx` name, its sha256 verified; then handed to `neurobrix import`. A fake hub on 127.0.0.1
//! (`common::hub_with`), a fake file host over https with a test CA given as the person's `ca_file` setting
//! (`support`), a fake `neurobrix` that records its arguments, and a terminal the test holds (`common::terminal`).
#![cfg(any(target_os = "linux", windows))]
mod common;
#[path = "../../nibux-tls/tests/support/mod.rs"]
mod support;

use common::terminal::{self, wait_for};
use common::{hub_with, HubRequest};
use serde_json::{json, Value};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Mutex};
use support::{serve, Pki, Served};

/// A token as the hub makes them (the fake's own, no real one).
const TOKEN: &str = "nbxu_0123456789abcdef0123456789abcdef0123456789abcdef";
const SLUG: &str = "acme/coder-7b";
const DOWNLOAD: &str = "/api/models/acme/coder-7b/download";
const LICENCE: &str = "/api/models/acme/coder-7b/accept-license";
const FILE_NAME: &str = "coder-7b.nbx";
/// The file the fake host serves, and its sha256.
const CONTENT: &[u8] = b"a NeuroBrix container, for the test\n";
const SHA256: &str = "e6e01bfc6ddb941d73f0b32474103c52b1b08839e99f54fff4a0da61d81f1659";

/// A test's folders: the project nibux runs in, its `~/.nibux`, the folder the file goes to, the only folder of PATH
/// (where a fake `neurobrix` is put, or none), and the file the fake writes its arguments to.
struct Place {
    project: PathBuf,
    user: PathBuf,
    folder: PathBuf,
    path: PathBuf,
    record: PathBuf,
}

/// The folders of the test `name`; the person's settings give the test CA as `ca_file`.
fn place(name: &str, pki: &Pki) -> Place {
    let dir = std::env::temp_dir().join(format!("nibux-models-get-{}-{}", name, std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    for sub in ["project", "user-nibux", "models", "path"] {
        fs::create_dir_all(dir.join(sub)).unwrap();
    }
    let dir = common::real(&dir);
    fs::write(dir.join("user-nibux/settings.json"), json!({"ca_file": [pki.ca_file]}).to_string()).unwrap();
    Place { project: dir.join("project"), user: dir.join("user-nibux"), folder: dir.join("models"), path: dir.join("path"),
            record: dir.join("argv.txt") }
}

/// A login as `nibux login` keeps it, on the hub at `url`.
fn logged_in(at: &Place, url: &str) {
    let login = json!({"hub": url, "token": TOKEN, "expires_at": 1_798_675_200u64, "scope": "models:read agent",
                       "account": {"id": "acc-7", "display_name": "Ana"}});
    fs::write(at.user.join("hub.json"), login.to_string()).unwrap();
}

/// `nibux` at the test's home, PATH its one folder, no variable of the engine's (its store is the test's to name).
fn nibux(at: &Place) -> Command {
    let mut command = common::nibux_at_home(&at.project, &at.user);
    command.env_remove("NIBUX_HUB_URL").env_remove("NEUROBRIX_STORE").env_remove("NEUROBRIX_HOME").env("PATH", &at.path);
    command
}

/// `nibux models get SLUG --download-folder <the test's folder>`, with no terminal.
fn get(at: &Place) -> Output {
    nibux(at).args(["models", "get", SLUG, "--download-folder"]).arg(&at.folder).stdin(Stdio::null()).output().unwrap()
}

/// The same on a terminal the test holds: `answer` typed when the licence is asked; the screen and the exit code.
fn get_at_terminal(at: &Place, answer: &str) -> (String, Option<i32>) {
    let mut command = nibux(at);
    command.args(["models", "get", SLUG, "--download-folder"]).arg(&at.folder);
    let mut term = terminal::start(command);
    wait_for(&term.seen, "type yes", 1);
    term.keys.write_all(format!("{answer}{}", terminal::ANSWER_END).as_bytes()).unwrap();
    let code = term.code();
    (settled(&term.seen), code)
}

/// The screen once the terminal's reader has taken all nibux wrote: nothing new for 300 ms (10 s at most).
fn settled(seen: &Mutex<Vec<u8>>) -> String {
    let (started, mut last) = (std::time::Instant::now(), (0, std::time::Instant::now()));
    loop {
        let length = seen.lock().unwrap().len();
        if length != last.0 {
            last = (length, std::time::Instant::now());
        } else if last.1.elapsed() > std::time::Duration::from_millis(300) || started.elapsed() > std::time::Duration::from_secs(10) {
            return String::from_utf8_lossy(&seen.lock().unwrap()).into_owned();
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}

fn said(out: &Output) -> String {
    format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr))
}

/// A fake `neurobrix` in the PATH folder: it writes each argument on a line of `record` (on Windows, its command line
/// as cmd.exe received it), then exits 0.
#[cfg(unix)]
fn fake_neurobrix(at: &Place) {
    use std::os::unix::fs::PermissionsExt;
    let script = at.path.join("neurobrix");
    fs::write(&script, format!("#!/bin/sh\nfor a in \"$@\"; do printf '%s\\n' \"$a\"; done > '{}'\nexit 0\n", at.record.display())).unwrap();
    fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
}

#[cfg(windows)]
fn fake_neurobrix(at: &Place) {
    fs::write(at.path.join("neurobrix.cmd"), format!("@> \"{}\" echo %*\r\n@exit /b 0\r\n", at.record.display())).unwrap();
}

/// What the file host answers on a path: the file, or a redirection.
#[derive(Clone)]
enum Hosted {
    File(&'static [u8]),
    Redirect(String),
}

/// An https file host on 127.0.0.1 (named `localhost`, as its certificate): each path answers as `routes` say (the
/// query left aside), any other 404; the head of every request it receives is kept, in order.
fn file_host(pki: &Pki, routes: Vec<(&'static str, Hosted)>) -> (String, Arc<Mutex<Vec<String>>>) {
    let heads = Arc::new(Mutex::new(Vec::new()));
    let kept = heads.clone();
    let port = serve(&pki.leaf(&["localhost"]), move |served: &mut Served| {
        let (head, _) = support::read_request(served);
        let target = head.split_whitespace().nth(1).unwrap_or_default().to_string();
        kept.lock().unwrap().push(head);
        let path = target.split('?').next().unwrap_or_default();
        let _ = match routes.iter().find(|(p, _)| *p == path).map(|(_, a)| a.clone()) {
            Some(Hosted::File(bytes)) => {
                let _ = write!(served, "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                               bytes.len());
                served.write_all(bytes)
            }
            Some(Hosted::Redirect(to)) => write!(served, "HTTP/1.1 302 Found\r\nLocation: {to}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"),
            None => write!(served, "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"),
        };
    });
    (format!("https://localhost:{port}"), heads)
}

fn ready(url: &str, sha256: &str) -> (u16, Value) {
    (200, json!({"url": url, "fileName": FILE_NAME, "sha256": sha256}))
}

fn licence_needed() -> (u16, Value) {
    (403, json!({"error": "licence_not_accepted", "message": "Accept this model's licence before downloading it.",
                 "acceptUrl": "http://hub.example/models/acme/coder-7b"}))
}

fn licence(url: Value) -> (u16, Value) {
    (200, json!({"license": "apache-2.0", "name": "Apache 2.0", "url": url, "accepted": false}))
}

fn requests(seen: &Receiver<HubRequest>) -> Vec<HubRequest> {
    seen.try_iter().collect()
}

fn lines(asked: &[HubRequest]) -> Vec<String> {
    asked.iter().map(|r| r.line.clone()).collect()
}

/// What the fake `neurobrix` was given, one argument per line (on Windows, its command line).
fn recorded(at: &Place) -> Option<String> {
    fs::read_to_string(&at.record).ok()
}

/// The names in the download folder.
fn names_in(folder: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(folder).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
    names.sort();
    names
}

/// The whole road: the licence asked and accepted at the terminal, recorded on the hub with exactly `{"accept": true}`,
/// the download asked again ONCE, the file fetched through the host's redirection, verified, saved under the hub's
/// name, and handed to `neurobrix import`. The token goes to the hub alone and is never shown.
#[test]
fn a_licence_accepted_at_the_terminal_is_recorded_then_the_file_is_fetched_verified_and_imported() {
    if !common::test_home("a_licence_accepted_at_the_terminal_is_recorded_then_the_file_is_fetched_verified_and_imported") { return; }
    let pki = Pki::new("models-get-yes");
    let at = place("yes", &pki);
    fake_neurobrix(&at);
    let (host, heads) = file_host(&pki, vec![("/resolve/coder-7b.nbx", Hosted::Redirect("/cdn/coder-7b.nbx?expires=9&sig=s".into())),
                                             ("/cdn/coder-7b.nbx", Hosted::File(CONTENT))]);
    let signed = format!("{host}/resolve/coder-7b.nbx?sig=abc");
    let page = json!("https://hub.example/licenses/apache-2.0");
    let (url, seen) = hub_with(vec![(DOWNLOAD, vec![licence_needed(), ready(&signed, SHA256)]),
                                    (LICENCE, vec![licence(page), (200, json!({"accepted": true}))])]);
    logged_in(&at, &url);
    let (screen, code) = get_at_terminal(&at, "yes");
    assert_eq!(code, Some(0), "{screen}");
    assert!(screen.contains(SLUG) && screen.contains("Apache 2.0") && screen.contains("https://hub.example/licenses/apache-2.0"), "{screen}");
    let asked = requests(&seen);
    assert_eq!(lines(&asked), [format!("GET {DOWNLOAD} HTTP/1.1"), format!("GET {LICENCE} HTTP/1.1"), format!("POST {LICENCE} HTTP/1.1"),
                               format!("GET {DOWNLOAD} HTTP/1.1")]);
    assert_eq!(asked[2].body, json!({"accept": true}), "exactly the body the hub takes");
    assert!(asked.iter().all(|r| r.authorization.as_deref() == Some(&format!("Bearer {TOKEN}"))), "{asked:?}");
    let heads = heads.lock().unwrap().clone();
    assert_eq!(heads.len(), 2, "the link, then where it redirects: {heads:?}");
    assert!(heads[0].starts_with("GET /resolve/coder-7b.nbx?sig=abc HTTP/1.1") && heads[1].starts_with("GET /cdn/coder-7b.nbx?expires=9&sig=s HTTP/1.1"),
            "{heads:?}");
    assert!(heads.iter().all(|h| !h.to_ascii_lowercase().contains("authorization") && !h.contains("nbxu_")), "no token to the file host: {heads:?}");
    let file = at.folder.join(FILE_NAME);
    assert_eq!(fs::read(&file).unwrap(), CONTENT);
    assert_eq!(names_in(&at.folder), [FILE_NAME], "nothing else left in the folder");
    let argv = recorded(&at).unwrap_or_else(|| panic!("neurobrix import was not run: {screen}"));
    #[cfg(unix)]
    assert_eq!(argv.lines().collect::<Vec<_>>(), ["import", SLUG, "--container", &file.display().to_string(), "--registry", &url,
                                                   "--accept-license"], "the person's yes of this run goes to the engine: {screen}");
    #[cfg(windows)]
    assert!(argv.contains(&format!("import {SLUG} --container {}", file.display())) && argv.contains("--accept-license"), "{argv}");
    assert!(screen.contains("neurobrix import exited with code 0"), "{screen}");
    assert!(!screen.contains(TOKEN), "the token is never shown: {screen}");
}

/// A licence recorded on the hub before this run (the download is handed out at once): the person typed nothing now,
/// so nibux never accepts for them: no `--accept-license` to the engine, which may ask its own question.
#[test]
fn a_licence_accepted_before_this_run_is_never_accepted_for_the_person_by_the_engine() {
    if !common::test_home("a_licence_accepted_before_this_run_is_never_accepted_for_the_person_by_the_engine") { return; }
    let pki = Pki::new("models-get-before");
    let at = place("before", &pki);
    fake_neurobrix(&at);
    let (host, _) = file_host(&pki, vec![("/f/coder-7b.nbx", Hosted::File(CONTENT))]);
    let (url, _) = hub_with(vec![(DOWNLOAD, vec![ready(&format!("{host}/f/coder-7b.nbx"), SHA256)])]);
    logged_in(&at, &url);
    let out = get(&at);
    assert_eq!(out.status.code(), Some(0), "{}", said(&out));
    let argv = recorded(&at).unwrap_or_else(|| panic!("neurobrix import was not run: {}", said(&out)));
    assert!(argv.contains("import") && !argv.contains("--accept-license"), "accepted for the person without a yes: {argv}");
}

/// Anything but `yes` refuses: nothing is posted, nothing fetched, exit 1 by name. A licence with no page on the hub
/// is said so.
#[test]
fn a_licence_not_accepted_posts_nothing_and_ends_1() {
    if !common::test_home("a_licence_not_accepted_posts_nothing_and_ends_1") { return; }
    let pki = Pki::new("models-get-no");
    let at = place("no", &pki);
    fake_neurobrix(&at);
    let (url, seen) = hub_with(vec![(DOWNLOAD, vec![licence_needed()]), (LICENCE, vec![licence(Value::Null)])]);
    logged_in(&at, &url);
    let (screen, code) = get_at_terminal(&at, "no");
    assert_eq!(code, Some(1), "{screen}");
    assert!(screen.contains("no licence page") && screen.contains("not accepted"), "{screen}");
    assert_eq!(lines(&requests(&seen)), [format!("GET {DOWNLOAD} HTTP/1.1"), format!("GET {LICENCE} HTTP/1.1")], "no POST");
    assert!(names_in(&at.folder).is_empty() && recorded(&at).is_none());
}

/// Without a terminal there is nobody to ask: refused by name, nothing posted, exit 1.
#[test]
fn without_a_terminal_the_licence_is_refused_by_name_and_nothing_is_posted() {
    if !common::test_home("without_a_terminal_the_licence_is_refused_by_name_and_nothing_is_posted") { return; }
    let pki = Pki::new("models-get-script");
    let at = place("script", &pki);
    let (url, seen) = hub_with(vec![(DOWNLOAD, vec![licence_needed()]), (LICENCE, vec![licence(json!("https://hub.example/l"))])]);
    logged_in(&at, &url);
    let out = get(&at);
    assert_eq!(out.status.code(), Some(1), "{}", said(&out));
    assert!(said(&out).contains("terminal") && said(&out).contains("Apache 2.0"), "{}", said(&out));
    assert!(!lines(&requests(&seen)).iter().any(|l| l.starts_with("POST")), "nothing posted");
    assert!(!said(&out).contains(TOKEN));
}

/// The hub still refuses after it recorded the acceptance: the download is asked again once, never twice; said.
#[test]
fn a_second_licence_refusal_after_accepting_is_not_retried_again_and_is_said() {
    if !common::test_home("a_second_licence_refusal_after_accepting_is_not_retried_again_and_is_said") { return; }
    let pki = Pki::new("models-get-twice");
    let at = place("twice", &pki);
    let (url, seen) = hub_with(vec![(DOWNLOAD, vec![licence_needed(), licence_needed(), licence_needed()]),
                                    (LICENCE, vec![licence(json!("https://hub.example/l")), (200, json!({"accepted": true}))])]);
    logged_in(&at, &url);
    let (screen, code) = get_at_terminal(&at, "yes");
    assert_eq!(code, Some(4), "{screen}");
    assert!(screen.contains("still"), "{screen}");
    let downloads = lines(&requests(&seen)).iter().filter(|l| l.contains("/download")).count();
    assert_eq!(downloads, 2, "the first ask, and one retry");
}

/// The hub's file name is a plain `.nbx` name or nothing is fetched: never a path, never `..`.
#[test]
fn a_file_name_that_is_not_a_plain_nbx_name_is_refused_by_name_and_nothing_is_fetched() {
    if !common::test_home("a_file_name_that_is_not_a_plain_nbx_name_is_refused_by_name_and_nothing_is_fetched") { return; }
    let pki = Pki::new("models-get-name");
    let at = place("name", &pki);
    let (host, heads) = file_host(&pki, vec![("/f.nbx", Hosted::File(CONTENT))]);
    for name in ["../coder.nbx", "sub/coder.nbx", "sub\\coder.nbx", "coder.zip", ".nbx", "..", "/tmp/coder.nbx", "C:coder.nbx", "co\u{0}der.nbx"] {
        let (url, _) = hub_with(vec![(DOWNLOAD, vec![(200, json!({"url": format!("{host}/f.nbx"), "fileName": name}))])]);
        logged_in(&at, &url);
        let out = get(&at);
        assert_eq!(out.status.code(), Some(4), "{name:?}: {}", said(&out));
        assert!(said(&out).contains("fileName"), "{name:?}: {}", said(&out));
    }
    assert!(heads.lock().unwrap().is_empty(), "the file host heard nothing");
    assert!(names_in(&at.folder).is_empty());
}

/// A file whose sha256 is not the hub's is removed and refused by name; the engine is not run.
#[test]
fn a_file_whose_sha256_differs_is_removed_and_refused_by_name() {
    if !common::test_home("a_file_whose_sha256_differs_is_removed_and_refused_by_name") { return; }
    let pki = Pki::new("models-get-sha");
    let at = place("sha", &pki);
    fake_neurobrix(&at);
    let (host, _) = file_host(&pki, vec![("/f.nbx", Hosted::File(CONTENT))]);
    let (url, _) = hub_with(vec![(DOWNLOAD, vec![ready(&format!("{host}/f.nbx"), &"0".repeat(64))])]);
    logged_in(&at, &url);
    let out = get(&at);
    assert_eq!(out.status.code(), Some(4), "{}", said(&out));
    assert!(said(&out).contains("sha256") && said(&out).contains(SHA256), "{}", said(&out));
    assert!(names_in(&at.folder).is_empty(), "the file is removed: {:?}", names_in(&at.folder));
    assert!(recorded(&at).is_none(), "neurobrix is not run");
}

/// The hub's refusals are said in its words: an unknown model, a model withdrawn (why and since when), a door that
/// cannot sign the link (its message). The file host is never asked.
#[test]
fn the_hubs_refusals_are_said_with_its_reasons() {
    if !common::test_home("the_hubs_refusals_are_said_with_its_reasons") { return; }
    let pki = Pki::new("models-get-refused");
    let at = place("refused", &pki);
    let hidden = json!({"error": "model_hidden", "message": "This model is withdrawn from distribution.", "code": "MODEL_HIDDEN",
                        "reason": "withdrawn by its publisher", "since": "2026-11-30T10:00:00.000Z"});
    let door = json!({"error": "hf_no_key", "message": "acme/coder-7b cannot be downloaded: this server has no Hugging Face key.",
                      "code": "HF_NO_KEY", "reason": "HF_NO_KEY"});
    let cases = [((404, json!({"error": "model_not_found", "message": "No model has this name."})), vec!["No model has this name"]),
                 ((403, hidden), vec!["withdrawn by its publisher", "2026-11-30"]),
                 ((503, door), vec!["this server has no Hugging Face key"])];
    for ((status, body), words) in cases {
        let (url, _) = hub_with(vec![(DOWNLOAD, vec![(status, body)])]);
        logged_in(&at, &url);
        let out = get(&at);
        assert_eq!(out.status.code(), Some(4), "{status}: {}", said(&out));
        for word in words {
            assert!(said(&out).contains(word), "{status}: {word}: {}", said(&out));
        }
    }
}

/// A link the hub gives that is not https is refused by name: the file is fetched over https only.
#[test]
fn a_link_that_is_not_https_is_refused() {
    if !common::test_home("a_link_that_is_not_https_is_refused") { return; }
    let pki = Pki::new("models-get-http");
    let at = place("http", &pki);
    let (url, _) = hub_with(vec![(DOWNLOAD, vec![ready("http://127.0.0.1:9/f.nbx", SHA256)])]);
    logged_in(&at, &url);
    let out = get(&at);
    assert_eq!(out.status.code(), Some(4), "{}", said(&out));
    assert!(said(&out).contains("https"), "{}", said(&out));
}

/// No folder named: the engine's store (`NEUROBRIX_STORE` here, the engine's own variable). A deprecated model is said
/// so. Without `neurobrix`, where the file is and the command to run are said.
#[test]
fn without_neurobrix_the_file_in_the_engines_store_and_the_command_to_run_are_said_and_a_deprecation_too() {
    if !common::test_home("without_neurobrix_the_file_in_the_engines_store_and_the_command_to_run_are_said_and_a_deprecation_too") { return; }
    let pki = Pki::new("models-get-store");
    let at = place("store", &pki);
    let store = at.folder.join("store");
    fs::create_dir_all(&store).unwrap();
    let (host, _) = file_host(&pki, vec![("/f.nbx", Hosted::File(CONTENT))]);
    let answer = json!({"url": format!("{host}/f.nbx"), "fileName": FILE_NAME, "sha256": SHA256,
                        "deprecation": {"reason": "superseded by acme/coder-8b", "since": "2026-11-01T00:00:00.000Z"}});
    let (url, _) = hub_with(vec![(DOWNLOAD, vec![(200, answer)])]);
    logged_in(&at, &url);
    let out = nibux(&at).args(["models", "get", SLUG]).env("NEUROBRIX_STORE", &store).stdin(Stdio::null()).output().unwrap();
    assert_eq!(out.status.code(), Some(0), "{}", said(&out));
    let file = store.join(FILE_NAME);
    assert_eq!(fs::read(&file).unwrap(), CONTENT);
    let shown = said(&out);
    assert!(shown.contains("deprecated") && shown.contains("superseded by acme/coder-8b") && shown.contains("2026-11-01"), "{shown}");
    assert!(shown.contains(&file.display().to_string()) && shown.contains(&format!("import {SLUG} --container")), "{shown}");
    assert!(shown.contains("pip install"), "{shown}");
}

/// A login the hub no longer accepts: the existing behaviour, the file removed and the person told to log in again.
#[test]
fn a_login_the_hub_no_longer_accepts_is_removed_and_said() {
    if !common::test_home("a_login_the_hub_no_longer_accepts_is_removed_and_said") { return; }
    let pki = Pki::new("models-get-401");
    let at = place("gone", &pki);
    let (url, _) = hub_with(vec![(DOWNLOAD, vec![(401, json!({"error": "token_expired", "message": "The token has expired."}))])]);
    logged_in(&at, &url);
    let out = get(&at);
    assert_eq!(out.status.code(), Some(1), "{}", said(&out));
    assert!(said(&out).contains("expired") && said(&out).contains("nibux login") && !at.user.join("hub.json").exists(), "{}", said(&out));
}

/// The command line: a model is `org/name`, one of each; `get` is the only word after `models`; the download folder
/// must exist. Each refused by name before anything is asked of the hub.
#[test]
fn models_get_takes_one_org_slash_name_and_a_folder_that_exists() {
    if !common::test_home("models_get_takes_one_org_slash_name_and_a_folder_that_exists") { return; }
    let pki = Pki::new("models-get-usage");
    let at = place("usage", &pki);
    let (url, seen) = hub_with(vec![]);
    logged_in(&at, &url);
    let missing = at.folder.join("missing");
    let missing = missing.to_str().unwrap();
    for words in [&["models", "get"][..], &["models", "get", "coder"], &["models", "get", "a/b/c"], &["models", "get", "../x"],
                  &["models", "get", "acme/.."], &["models", "get", "acme/coder?x=1"], &["models", "list"], &["models", "get", SLUG, "more"],
                  &["models", "--download-folder", "/tmp"], &["models", "get", SLUG, "--download-folder", missing]] {
        let out = nibux(&at).args(words).stdin(Stdio::null()).output().unwrap();
        assert_eq!(out.status.code(), Some(64), "{words:?}: {}", said(&out));
    }
    assert!(requests(&seen).is_empty(), "nothing asked of the hub");
}
