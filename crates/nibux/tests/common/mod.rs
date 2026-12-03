//! What the binary's tests share: a test's own `~/.nibux`, the person's real files (`trusted.json`, `mcp.json`,
//! `hooks.json`) kept out of reach whatever the test sets:
//! - Linux: a test folder is bound over the person's `~/.nibux` with bubblewrap;
//! - macOS and Windows: only on a machine a CI job declares disposable (`NIBUX_TEST_HOME=disposable`, never set on a
//!   person's machine): the profile's own `~/.nibux` is emptied and made a link to the test folder, one test at a time
//!   (a lock held until the test's thread ends), and emptied again after. Elsewhere the test is skipped by name.
#![allow(dead_code)]                                                    // each test file uses part of it
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc;
use std::thread;

#[path = "../../../../testing/skip.rs"]
mod skip;
pub use skip::skipped;

pub mod stdio_server;
#[cfg(any(target_os = "linux", target_os = "macos", windows))]
pub mod terminal;

/// Whether this test can have a `~/.nibux` of its own here; when not, it is said skipped by name.
pub fn test_home(test: &str) -> bool {
    let (present, need, why) = home::available();
    if !present {
        skipped(test, need, why);
    }
    present
}

/// The person's home, as the system names it.
pub fn home() -> PathBuf {
    home::person()
}

/// The variable a person's environment names the home with (the home nibux takes when it names an absolute path).
pub const HOME_VARIABLE: &str = if cfg!(windows) { "USERPROFILE" } else { "HOME" };

/// `path` as the file system names it: canonical, and on Windows without the `\\?\` prefix `canonicalize` gives (a
/// person's path, as nibux and the commands it runs read it).
pub fn real(path: &Path) -> PathBuf {
    let real = path.canonicalize().unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    match real.to_str().and_then(|text| text.strip_prefix(r"\\?\")) {
        Some(plain) if cfg!(windows) && plain.as_bytes().get(1) == Some(&b':') => PathBuf::from(plain),
        _ => real,
    }
}

/// `text` with each `\` written `/`, on Windows only: a path nibux joined from its parts holds the system's own
/// separator, and the file it names is compared whichever separator it was written with.
pub fn slashed(text: &str) -> String {
    if cfg!(windows) { text.replace('\\', "/") } else { text.to_string() }
}

/// The chat `command` will start, made ready for `interrupt`: on Windows it gets a console of its own (a console
/// control event reaches every process of a console, and the test's own must not get it); nothing elsewhere.
pub fn interruptible(command: &mut Command) -> &mut Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NEW_CONSOLE: u32 = 0x0000_0010;
        command.creation_flags(CREATE_NEW_CONSOLE);
    }
    command
}

/// Ctrl-C, as a person presses it, to the nibux a `nibux_at_home` command started (made `interruptible`):
/// - Unix: SIGINT to nibux itself (bubblewrap, on Linux, forwards no signal);
/// - Windows: CTRL_C_EVENT on nibux's own console, sent by a helper attached to that console alone
///   (`examples/console_ctrl_c.rs`): the same event a person's Ctrl-C raises there.
pub fn interrupt(started: &std::process::Child) {
    let pid = nibux_pid(started.id()).to_string();
    let asked = std::time::Instant::now();
    loop {
        #[cfg(unix)]
        let sent = Command::new("/bin/kill").args(["-INT", &pid]).output().unwrap();
        #[cfg(windows)]
        let sent = Command::new(example("console_ctrl_c")).arg(&pid).output().unwrap();
        if sent.status.success() {
            return;
        }
        let why = String::from_utf8_lossy(&sent.stderr).to_string();
        // Windows: a console just made, or still raising the previous event, can refuse the attach for a moment
        // ("the handle is invalid", os error 6): asked again, within a bound
        if cfg!(windows) && why.contains("os error 6") && asked.elapsed() < std::time::Duration::from_secs(10) {
            thread::sleep(std::time::Duration::from_millis(100));
            continue;
        }
        panic!("Ctrl-C to {pid}: {why}");
    }
}

/// What a child writes on its standard output, read as it comes on a thread of its own: a test waits for the sign of
/// the state it needs, within a bound, never a fixed time a slow runner can outlast.
pub struct Said {
    text: std::sync::Arc<std::sync::Mutex<Vec<u8>>>,
    reader: thread::JoinHandle<()>,
}

impl Said {
    /// The child's standard output (piped), read from now on.
    pub fn of(child: &mut std::process::Child) -> Said {
        let mut out = child.stdout.take().expect("the child's standard output is piped");
        let text = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let kept = text.clone();
        let reader = thread::spawn(move || {
            let mut chunk = [0u8; 4096];
            while let Ok(n @ 1..) = out.read(&mut chunk) {
                kept.lock().unwrap().extend_from_slice(&chunk[..n]);
            }
        });
        Said { text, reader }
    }

    /// What it has said so far.
    pub fn so_far(&self) -> String {
        String::from_utf8_lossy(&self.text.lock().unwrap()).to_string()
    }

    /// Waits until what it has said `holds`, at most `within`; the test fails by `sign`'s name otherwise.
    pub fn wait_until(&self, sign: &str, holds: impl Fn(&str) -> bool, within: std::time::Duration) {
        let started = std::time::Instant::now();
        while !holds(&self.so_far()) {
            assert!(started.elapsed() < within, "{sign}: not seen within {within:?}; said: {}", self.so_far());
            thread::sleep(std::time::Duration::from_millis(50));
        }
    }

    /// All it said, once its standard output closed.
    pub fn all(self) -> String {
        self.reader.join().unwrap();
        String::from_utf8_lossy(&self.text.lock().unwrap()).to_string()
    }
}

/// The child's exit, waited for at most `within`: killed and failed by name past it, never a test that hangs.
pub fn ended(child: &mut std::process::Child, within: std::time::Duration) -> std::process::ExitStatus {
    let started = std::time::Instant::now();
    loop {
        if let Some(status) = child.try_wait().unwrap() {
            return status;
        }
        if started.elapsed() > within {
            let _ = child.kill();
            panic!("the child did not end within {within:?}");
        }
        thread::sleep(std::time::Duration::from_millis(50));
    }
}

/// An example of this package, built by cargo with the tests (`cargo build --examples` before the tests alone).
pub fn example(name: &str) -> PathBuf {
    let exe = std::env::current_exe().unwrap();
    let examples = exe.parent().unwrap().parent().unwrap().join("examples");
    let built = examples.join(format!("{name}{}", std::env::consts::EXE_SUFFIX));
    assert!(built.exists(), "{} is not built: run `cargo build --examples` first", built.display());
    built
}

/// `nibux` started in `project` with `user` (a test folder) as its `~/.nibux`; arguments follow. Its daily update
/// check is turned off (`NIBUX_UPDATE_CHECK=false`, the person's own switch): a test never reaches a real index. The
/// tests of the check remove the variable and name a fake index on 127.0.0.1.
pub fn nibux_at_home(project: &Path, user: &Path) -> Command {
    nibux_exe_at_home(Path::new(env!("CARGO_BIN_EXE_nibux")), project, user)
}

/// The same with another copy of the binary (`exe`): what is installed next to it is then the test's to choose.
pub fn nibux_exe_at_home(exe: &Path, project: &Path, user: &Path) -> Command {
    std::fs::create_dir_all(user).unwrap();
    let mut command = home::nibux(exe, project, user);
    command.env("NIBUX_UPDATE_CHECK", "false");
    command
}

/// `nibux` started in `project` with its own test home beside it (`<project>.user-nibux`) as `~/.nibux`.
pub fn nibux_in(project: &Path) -> Command {
    nibux_at_home(project, &project.with_extension("user-nibux"))
}

#[cfg(target_os = "linux")]
mod home {
    use std::path::{Path, PathBuf};
    use std::process::Command;

    const BWRAP: &str = "/usr/bin/bwrap";

    pub(super) fn available() -> (bool, &'static str, &'static str) {
        (Path::new(BWRAP).exists(), "bubblewrap", "the test's ~/.nibux is bound by bubblewrap, absent here")
    }

    pub(super) fn person() -> PathBuf {
        let out = Command::new("/bin/sh").arg("-c").arg("echo ~").output().unwrap();
        PathBuf::from(String::from_utf8(out.stdout).unwrap().trim())
    }

    /// bubblewrap binds `user` over `~/.nibux` (made first: the mount point) and starts nibux in `project`.
    pub(super) fn nibux(exe: &Path, project: &Path, user: &Path) -> Command {
        let nibux = person().join(".nibux");
        std::fs::create_dir_all(&nibux).unwrap();
        let mut command = Command::new(BWRAP);
        command.args(["--dev-bind", "/", "/", "--bind"]).arg(user).arg(&nibux)
            .arg("--chdir").arg(project).arg(exe);
        command
    }
}

#[cfg(not(target_os = "linux"))]
mod home {
    use std::cell::RefCell;
    use std::fs::File;
    use std::path::{Path, PathBuf};
    use std::process::Command;
    use std::sync::{Mutex, MutexGuard};

    /// The only value that lets the tests use the profile's own `~/.nibux`: a CI job sets it, on a machine thrown
    /// away after the job.
    const DISPOSABLE: &str = "disposable";

    pub(super) fn available() -> (bool, &'static str, &'static str) {
        let declared = std::env::var("NIBUX_TEST_HOME").is_ok_and(|v| v == DISPOSABLE);
        (declared, "test home", "the test's ~/.nibux replaces the profile's own only on a machine declared disposable")
    }

    pub(super) fn person() -> PathBuf {
        #[cfg(windows)]
        let home = std::env::var_os("USERPROFILE");
        #[cfg(not(windows))]
        let home = std::env::var_os("HOME");
        PathBuf::from(home.expect("the profile's home"))
    }

    /// One test at a time in this process (each test runs on a thread of its own)...
    static ONE: Mutex<()> = Mutex::new(());

    /// ...and across processes (a lock file in the profile's home), until the thread ends: then `~/.nibux` is
    /// emptied again.
    struct Held {
        _here: MutexGuard<'static, ()>,
        _there: File,
    }

    impl Drop for Held {
        fn drop(&mut self) {
            empty(&person().join(".nibux"));
        }
    }

    thread_local! {
        static HELD: RefCell<Option<Held>> = const { RefCell::new(None) };
    }

    /// `~/.nibux` is gone after this, whether it was a link or a folder (on a disposable machine only).
    fn empty(nibux: &Path) {
        match std::fs::symlink_metadata(nibux) {
            Ok(found) if found.is_dir() && !found.file_type().is_symlink() => std::fs::remove_dir_all(nibux).unwrap(),
            Ok(_) => remove_link(nibux),
            Err(_) => {}
        }
        assert!(std::fs::symlink_metadata(nibux).is_err(), "{} could not be emptied", nibux.display());
    }

    #[cfg(windows)]
    fn remove_link(link: &Path) {
        // a junction is removed as a folder, its target untouched
        std::fs::remove_dir(link).or_else(|_| std::fs::remove_file(link)).unwrap();
    }

    #[cfg(not(windows))]
    fn remove_link(link: &Path) {
        std::fs::remove_file(link).unwrap();
    }

    #[cfg(windows)]
    fn link(target: &Path, link: &Path) {
        // a junction: no privilege needed, unlike a symbolic link
        let made = Command::new("cmd").arg("/d").arg("/c").arg("mklink").arg("/J").arg(link).arg(target).output().unwrap();
        assert!(made.status.success(), "junction {} -> {}: {}", link.display(), target.display(), String::from_utf8_lossy(&made.stderr));
    }

    #[cfg(not(windows))]
    fn link(target: &Path, link: &Path) {
        std::os::unix::fs::symlink(target, link).unwrap();
    }

    /// nibux started in `project` with the profile's `~/.nibux` pointing at `user`, held for this test.
    pub(super) fn nibux(exe: &Path, project: &Path, user: &Path) -> Command {
        assert!(available().0, "a test asked for a test home on a machine not declared disposable");
        let nibux = person().join(".nibux");
        HELD.with(|held| {
            let mut held = held.borrow_mut();
            if held.is_none() {
                let here = ONE.lock().unwrap_or_else(|e| e.into_inner());
                let there = File::create(person().join(".nibux-test.lock")).unwrap();
                there.lock().unwrap();
                *held = Some(Held { _here: here, _there: there });
            }
        });
        empty(&nibux);
        link(&super::real(user), &nibux);
        let mut command = Command::new(exe);
        command.current_dir(project);
        command
    }
}

/// The nibux process started by `nibux_at_home` (under bubblewrap on Linux, which forwards no signal: a Ctrl-C is
/// sent to nibux itself). Waits up to 5 s for it to appear.
pub fn nibux_pid(started: u32) -> u32 {
    if cfg!(not(target_os = "linux")) {
        return started;                                                 // nibux itself
    }
    for _ in 0..100 {
        if let Some(pid) = descendant_named(started, "nibux") {
            return pid;
        }
        thread::sleep(std::time::Duration::from_millis(50));
    }
    panic!("no nibux process under bubblewrap {started}");
}

fn descendant_named(pid: u32, name: &str) -> Option<u32> {
    let children = std::fs::read_to_string(format!("/proc/{pid}/task/{pid}/children")).ok()?;
    children.split_whitespace().filter_map(|c| c.parse().ok()).find_map(|child: u32| {
        let comm = std::fs::read_to_string(format!("/proc/{child}/comm")).unwrap_or_default();
        if comm.trim() == name { Some(child) } else { descendant_named(child, name) }
    })
}

/// A model answering each completion with the next scripted answer; each request's body goes to the receiver. A GET
/// (`/v1/models`) is answered with `models` and is not an answer of the script.
pub fn model_with(answers: Vec<Value>, models: Value) -> (String, mpsc::Receiver<Value>) {
    model_on("127.0.0.1".parse().unwrap(), answers, models)
}

/// The models list a server with nothing to say about its models answers: no entry.
pub fn no_models() -> Value {
    json!({"object": "list", "data": []})
}

/// A session reads the server's `/v1/models` once at its start (the calls mode, `calls::resolve`): when the request
/// whose first line is `first` is that GET, it is answered with `models` and true is returned; a scripted server then
/// waits for the next request without spending an answer.
pub fn answered_models_list(stream: &mut impl Write, first: &str, models: &Value) -> bool {
    if !first.starts_with("GET") {
        return false;
    }
    let text = models.to_string();
    let out = format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{text}", text.len());
    stream.write_all(out.as_bytes()).unwrap();
    true
}

/// `model_with`, listening on `ip`.
pub fn model_on(ip: std::net::IpAddr, answers: Vec<Value>, models: Value) -> (String, mpsc::Receiver<Value>) {
    let listener = TcpListener::bind((ip, 0)).unwrap();
    let url = format!("http://{}/v1", std::net::SocketAddr::new(ip, listener.local_addr().unwrap().port()));
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let mut answers = answers.into_iter();
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let (first, body) = read_request(&mut stream);
            if answered_models_list(&mut stream, &first, &models) {
                continue;
            }
            let _ = tx.send(body);
            let Some(answer) = answers.next() else { return };
            let finish = if answer["tool_calls"].is_array() { "tool_calls" } else { "stop" };
            let chunk = json!({"choices": [{"index": 0, "delta": answer, "finish_reason": finish}]});
            let usage = json!({"choices": [], "usage": {"prompt_tokens": 50, "completion_tokens": 10}});
            let out = format!("HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\ndata: {chunk}\n\ndata: {usage}\n\ndata: [DONE]\n\n");
            stream.write_all(out.as_bytes()).unwrap();
        }
    });
    (url, rx)
}

pub fn model(answers: Vec<Value>) -> (String, mpsc::Receiver<Value>) {
    model_with(answers, no_models())
}

/// `model`'s URL alone (a test that does not read the bodies).
pub fn model_url(answers: Vec<Value>) -> String {
    model(answers).0
}

/// The request line and the JSON body (null when there is none).
pub fn read_request(stream: &mut std::net::TcpStream) -> (String, Value) {
    let mut reader = BufReader::new(stream.try_clone().unwrap());
    let (mut first, mut length) = (String::new(), 0usize);
    reader.read_line(&mut first).unwrap();
    loop {
        let mut line = String::new();
        reader.read_line(&mut line).unwrap();
        if line == "\r\n" || line.is_empty() { break; }
        if let Some(v) = line.to_ascii_lowercase().strip_prefix("content-length:") { length = v.trim().parse().unwrap(); }
    }
    let mut body = vec![0u8; length];
    reader.read_exact(&mut body).unwrap();
    (first, serde_json::from_slice(&body).unwrap_or(Value::Null))
}

/// The session journal an `exec`'s last JSON line names.
pub fn session_of(out: &std::process::Output) -> PathBuf {
    let stdout = String::from_utf8_lossy(&out.stdout);
    let last: Value = serde_json::from_str(stdout.lines().last().unwrap_or("{}")).unwrap();
    PathBuf::from(last["session"].as_str().unwrap_or_else(|| panic!("no session in {stdout}")))
}

/// A journal's header.
pub fn header_of(journal: &Path) -> Value {
    let text = std::fs::read_to_string(journal).unwrap();
    serde_json::from_str::<Value>(text.lines().next().unwrap()).unwrap()["data"]["header"].clone()
}

/// The journal with its header changed by `change` (an older nibux's header, say): written beside it, its path returned.
pub fn with_header(journal: &Path, name: &str, change: impl FnOnce(&mut serde_json::Map<String, Value>)) -> PathBuf {
    let text = std::fs::read_to_string(journal).unwrap();
    let mut lines: Vec<String> = text.lines().map(str::to_string).collect();
    let mut first: Value = serde_json::from_str(&lines[0]).unwrap();
    change(first["data"]["header"].as_object_mut().unwrap());
    lines[0] = first.to_string();
    let path = journal.with_file_name(format!("{name}.jsonl"));
    std::fs::write(&path, lines.join("\n") + "\n").unwrap();
    path
}

/// Whether `nibux verify` (with this command's home) says the journal verifies; its output when not.
pub fn verified(verify: Command, journal: &Path) -> Result<(), String> {
    verified_with(verify, journal, &[])
}

/// The same with options after the journal (those `verify` takes from the command line, as `--max-tokens`).
pub fn verified_with(mut verify: Command, journal: &Path, more: &[&str]) -> Result<(), String> {
    let out = verify.arg("verify").arg(journal).args(more).output().unwrap();
    let said = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    if out.status.code() == Some(0) { Ok(()) } else { Err(said) }
}

/// The text answer a scripted model gives.
pub fn says(text: &str) -> Value {
    json!({"content": text})
}

/// One request a fake hub received: its request line (`POST /api/auth/device/code HTTP/1.1`), its Authorization
/// header, its JSON body (null when there is none).
#[derive(Debug, Clone)]
pub struct HubRequest {
    pub line: String,
    pub authorization: Option<String>,
    pub body: Value,
}

/// A fake NeuroBrix hub on 127.0.0.1: each path answers with its next scripted (status, JSON body), a path with no
/// answer left 404; every request goes to the receiver.
pub fn hub_with(routes: Vec<(&str, Vec<(u16, Value)>)>) -> (String, mpsc::Receiver<HubRequest>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
    let mut routes: std::collections::HashMap<String, std::vec::IntoIter<(u16, Value)>> =
        routes.into_iter().map(|(path, answers)| (path.to_string(), answers.into_iter())).collect();
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { return };
            let request = read_hub_request(&mut stream);
            let path = request.line.split_whitespace().nth(1).unwrap_or_default().to_string();
            let (status, body) = routes.get_mut(&path).and_then(Iterator::next).unwrap_or((404, json!({"error": "not_found"})));
            let _ = tx.send(request);
            let text = body.to_string();
            let out = format!("HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{text}",
                              text.len());
            let _ = stream.write_all(out.as_bytes());
        }
    });
    (url, rx)
}

fn read_hub_request(stream: &mut std::net::TcpStream) -> HubRequest {
    let mut reader = BufReader::new(stream.try_clone().unwrap());
    let (mut line, mut length, mut authorization) = (String::new(), 0usize, None);
    reader.read_line(&mut line).unwrap();
    loop {
        let mut header = String::new();
        reader.read_line(&mut header).unwrap();
        if header == "\r\n" || header.is_empty() { break; }
        let (name, value) = header.split_once(':').unwrap_or((&header, ""));
        match name.to_ascii_lowercase().as_str() {
            "content-length" => length = value.trim().parse().unwrap(),
            "authorization" => authorization = Some(value.trim().to_string()),
            _ => {}
        }
    }
    let mut body = vec![0u8; length];
    reader.read_exact(&mut body).unwrap();
    HubRequest { line: line.trim_end().to_string(), authorization, body: serde_json::from_slice(&body).unwrap_or(Value::Null) }
}
