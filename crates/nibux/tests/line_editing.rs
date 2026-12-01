//! The chat's line editor on a real terminal (a pseudo-terminal the test holds, design page §19): keys move and edit
//! the line, Up recalls the project's history, a y/N answer is never recorded in it, Ctrl-D on an empty line quits.
//! The same keys on each system; the terminal differs (`terminal`): a Unix pseudo-terminal, or a Windows pseudo-console
//! (ConPTY), which draws the screen again its own way, so there the test waits for what was said, not for how it was
//! drawn.
#![cfg(any(target_os = "linux", windows))]
mod common;

use serde_json::{json, Value};
use std::fs;
use std::io::{Read, Write};
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

fn project(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("nibux-editing-{}-{}", name, std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    common::real(&dir)
}

/// Everything the terminal showed so far, read by a thread.
fn shown(mut screen: impl Read + Send + 'static) -> Arc<Mutex<Vec<u8>>> {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let kept = seen.clone();
    std::thread::spawn(move || {
        let mut buffer = [0u8; 4096];
        while let Ok(n) = screen.read(&mut buffer) {
            if n == 0 {
                break;
            }
            kept.lock().unwrap().extend_from_slice(&buffer[..n]);
        }
    });
    seen
}

/// Waits until `needle` was shown `times` times.
fn wait_for(seen: &Mutex<Vec<u8>>, needle: &str, times: usize) {
    let started = Instant::now();
    loop {
        let text = String::from_utf8_lossy(&seen.lock().unwrap()).into_owned();
        if text.matches(needle).count() >= times {
            return;
        }
        assert!(started.elapsed() < Duration::from_secs(20), "never shown {times}× {needle:?}: {text:?}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// A Unix pseudo-terminal: nibux's standard input, output and error are its side; the test types on the other and
/// reads exactly what nibux drew.
#[cfg(unix)]
mod terminal {
    use std::fs::File;
    use std::os::fd::{FromRawFd, OwnedFd};
    use std::process::{Child, Command, Stdio};
    use std::sync::{Arc, Mutex};

    /// What ends the line a plain question reads (the terminal turns it into a line's end).
    pub const ANSWER_END: &str = "\n";

    pub struct Terminal {
        pub keys: File,
        pub seen: Arc<Mutex<Vec<u8>>>,
        child: Child,
    }

    pub fn start(mut command: Command) -> Terminal {
        let (mut master, mut slave) = (0, 0);
        // SAFETY: two out-parameters; no name, settings or size asked
        let made = unsafe { libc::openpty(&mut master, &mut slave, std::ptr::null_mut(), std::ptr::null(), std::ptr::null()) };
        assert_eq!(made, 0, "openpty");
        // SAFETY: both descriptors were just opened and are owned here only
        let (master, slave) = unsafe { (File::from_raw_fd(master), OwnedFd::from_raw_fd(slave)) };
        let child = command.stdin(Stdio::from(slave.try_clone().unwrap())).stdout(Stdio::from(slave.try_clone().unwrap()))
            .stderr(Stdio::from(slave)).spawn().unwrap();
        Terminal { seen: super::shown(master.try_clone().unwrap()), keys: master, child }
    }

    impl Terminal {
        /// Waits until the editor drew its empty line for the `times`-th time (`said`, the words before it, is
        /// shown by then).
        pub fn wait_ready(&self, times: usize, _said: &str) {
            super::wait_for(&self.seen, "\r› \x1b[K", times);
        }

        /// Whether nibux ended with success.
        pub fn wait(&mut self) -> bool {
            self.child.wait().unwrap().success()
        }
    }
}

/// A Windows pseudo-console (ConPTY): nibux is started attached to it (the standard library cannot give a process
/// one), the test types on its input pipe and reads its output pipe, which ConPTY draws itself.
#[cfg(windows)]
mod terminal {
    use std::ffi::OsString;
    use std::io::{PipeReader, PipeWriter};
    use std::os::windows::ffi::OsStrExt;
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use std::process::Command;
    use std::sync::{Arc, Mutex};
    use std::time::Duration;
    use windows_sys::Win32::System::Console::{ClosePseudoConsole, CreatePseudoConsole, COORD, HPCON};
    use windows_sys::Win32::System::Threading::{
        CreateProcessW, DeleteProcThreadAttributeList, GetExitCodeProcess, InitializeProcThreadAttributeList, UpdateProcThreadAttribute,
        WaitForSingleObject, CREATE_UNICODE_ENVIRONMENT, EXTENDED_STARTUPINFO_PRESENT, INFINITE, PROCESS_INFORMATION,
        PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE, STARTF_USESTDHANDLES, STARTUPINFOEXW,
    };

    /// What ends the line a plain question reads: the Enter key (a console reads a line up to it).
    pub const ANSWER_END: &str = "\r";

    pub struct Terminal {
        pub keys: PipeWriter,
        pub seen: Arc<Mutex<Vec<u8>>>,
        process: OwnedHandle,
        console: HPCON,
    }

    /// `text` as a NUL-ended wide string.
    fn wide(text: &std::ffi::OsStr) -> Vec<u16> {
        text.encode_wide().chain([0]).collect()
    }

    /// `arg` quoted as the C runtime splits a command line back (backslashes doubled before a quote).
    fn quoted(arg: &str) -> String {
        if !arg.is_empty() && !arg.contains([' ', '\t', '"']) {
            return arg.to_string();
        }
        let mut out = String::from("\"");
        let mut slashes = 0;
        for c in arg.chars() {
            if c == '\\' {
                slashes += 1;
                continue;
            }
            let doubled = if c == '"' { slashes * 2 + 1 } else { slashes };
            out.push_str(&"\\".repeat(doubled));
            out.push(c);
            slashes = 0;
        }
        out.push_str(&"\\".repeat(slashes * 2));
        out.push('"');
        out
    }

    /// The environment `command` gives, as a block for `CreateProcessW`: this process's own, changed as it says.
    fn environment(command: &Command) -> Vec<u16> {
        let mut vars: Vec<(OsString, OsString)> = std::env::vars_os().collect();
        for (key, value) in command.get_envs() {
            vars.retain(|(k, _)| !k.eq_ignore_ascii_case(key));
            if let Some(value) = value {
                vars.push((key.to_os_string(), value.to_os_string()));
            }
        }
        let mut block = Vec::new();
        for (key, value) in vars {
            block.extend(key.encode_wide().chain("=".encode_utf16()).chain(value.encode_wide()).chain([0]));
        }
        block.push(0);
        block
    }

    pub fn start(command: Command) -> Terminal {
        let (theirs_in, keys): (PipeReader, PipeWriter) = std::io::pipe().unwrap();
        let (screen, theirs_out): (PipeReader, PipeWriter) = std::io::pipe().unwrap();
        let mut console: HPCON = 0;
        // SAFETY: two pipe ends alive across the call (ConPTY keeps its own copies), and a valid out-parameter
        let made = unsafe {
            CreatePseudoConsole(COORD { X: 160, Y: 50 }, theirs_in.as_raw_handle(), theirs_out.as_raw_handle(), 0, &mut console)
        };
        assert_eq!(made, 0, "CreatePseudoConsole: {made:#x}");
        drop((theirs_in, theirs_out));
        let mut size = 0usize;
        // SAFETY: the first call only asks the size of a list of one attribute
        unsafe { InitializeProcThreadAttributeList(std::ptr::null_mut(), 1, 0, &mut size) };
        let mut list = vec![0u8; size];
        let mut startup = STARTUPINFOEXW::default();
        startup.StartupInfo.cb = std::mem::size_of::<STARTUPINFOEXW>() as u32;
        // the pseudo-console's own standard handles, never this process's (which a child would otherwise inherit)
        startup.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
        startup.lpAttributeList = list.as_mut_ptr().cast();
        // SAFETY: a buffer of the size asked; the console handle is passed by value, as the attribute expects
        unsafe {
            assert_ne!(InitializeProcThreadAttributeList(startup.lpAttributeList, 1, 0, &mut size), 0, "the attribute list");
            assert_ne!(UpdateProcThreadAttribute(startup.lpAttributeList, 0, PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE as usize, console as _,
                                                 std::mem::size_of::<HPCON>(), std::ptr::null_mut(), std::ptr::null()), 0, "the pseudo-console attribute");
        }
        let mut line: Vec<u16> = std::iter::once(command.get_program()).chain(command.get_args())
            .map(|a| quoted(&a.to_string_lossy())).collect::<Vec<_>>().join(" ").encode_utf16().chain([0]).collect();
        let program = wide(command.get_program());
        let directory = wide(command.get_current_dir().expect("a working directory").as_os_str());
        let block = environment(&command);
        let mut made = PROCESS_INFORMATION::default();
        // SAFETY: every pointer is to a NUL-ended buffer or a structure alive across the call; the command line is
        // writable; no handle is inherited
        let created = unsafe {
            CreateProcessW(program.as_ptr(), line.as_mut_ptr(), std::ptr::null(), std::ptr::null(), 0,
                           EXTENDED_STARTUPINFO_PRESENT | CREATE_UNICODE_ENVIRONMENT, block.as_ptr().cast(), directory.as_ptr(),
                           &startup.StartupInfo, &mut made)
        };
        let error = std::io::Error::last_os_error();
        // SAFETY: the list initialised above, deleted once
        unsafe { DeleteProcThreadAttributeList(startup.lpAttributeList) };
        assert_ne!(created, 0, "nibux could not be started on the pseudo-console: {error}");
        // SAFETY: the two handles `CreateProcessW` gave, owned by nothing else
        let (process, _thread) = unsafe { (OwnedHandle::from_raw_handle(made.hProcess), OwnedHandle::from_raw_handle(made.hThread)) };
        Terminal { keys, seen: super::shown(screen), process, console }
    }

    impl Terminal {
        /// Waits until `said` (the last words before the editor's empty line) was shown, then a moment for the editor
        /// to take the keys again: ConPTY draws the line its own way, so its drawing is no sign.
        pub fn wait_ready(&self, _times: usize, said: &str) {
            super::wait_for(&self.seen, said, 1);
            std::thread::sleep(Duration::from_millis(700));
        }

        /// Whether nibux ended with success.
        pub fn wait(&mut self) -> bool {
            let mut code = 1u32;
            // SAFETY: the process handle this terminal owns, and a valid out-parameter
            unsafe {
                WaitForSingleObject(self.process.as_raw_handle(), INFINITE);
                GetExitCodeProcess(self.process.as_raw_handle(), &mut code);
            }
            code == 0
        }
    }

    impl Drop for Terminal {
        fn drop(&mut self) {
            // SAFETY: the pseudo-console made in `start`, closed once
            unsafe { ClosePseudoConsole(self.console) };
        }
    }
}

fn call(id: &str, name: &str, arguments: Value) -> Value {
    json!({"tool_calls": [{"index": 0, "id": id, "type": "function", "function": {"name": name, "arguments": arguments.to_string()}}]})
}

fn user_texts(requests: &[Value]) -> Vec<String> {
    let last = requests.last().cloned().unwrap_or_default();
    last["messages"].as_array().into_iter().flatten().filter(|m| m["role"] == "user")
        .filter_map(|m| m["content"].as_str().map(str::to_string)).collect()
}

#[test]
fn keys_edit_the_line_up_recalls_the_history_a_yes_is_not_recorded_and_ctrl_d_quits() {
    if !common::test_home("keys_edit_the_line_up_recalls_the_history_a_yes_is_not_recorded_and_ctrl_d_quits") { return; }
    let p = project("keys");
    let (url, requests) = common::model(vec![call("c1", "create", json!({"path": "x.txt", "content": "x"})),
                                             common::says("Created."), common::says("Bye.")]);
    let mut command = common::nibux_in(&p);
    command.args(["chat", "--base-url", &url, "--model", "m"]).env("NO_COLOR", "1");
    let mut term = terminal::start(command);
    term.wait_ready(1, "›");                                             // an empty line drawn: the editor waits
    // "make helo", ← then "l", Home then "please ", Ctrl-E then "!": "please make hello!"
    term.keys.write_all(b"make helo\x1b[Dl\x1b[Hplease \x05!\r").unwrap();
    wait_for(&term.seen, "[y/N]", 1);
    term.keys.write_all(format!("y{}", terminal::ANSWER_END).as_bytes()).unwrap();   // the question reads a plain line
    term.wait_ready(2, "Created.");
    // ↑ recalls it, Ctrl-W takes "hello!" away, then "bye": "please make bye"
    term.keys.write_all(b"\x1b[A\x17bye\r").unwrap();
    term.wait_ready(3, "Bye.");
    term.keys.write_all(b"\x04").unwrap();                                  // Ctrl-D on an empty line: the chat ends
    let ended = term.wait();
    wait_for(&term.seen, "session: ", 1);
    assert!(ended, "{}", String::from_utf8_lossy(&term.seen.lock().unwrap()));
    let all: Vec<Value> = requests.try_iter().collect();
    assert_eq!(user_texts(&all), ["please make hello!", "please make bye"]);
    assert_eq!(fs::read_to_string(p.join(".nibux/history")).unwrap(), "please make hello!\nplease make bye\n",
               "the lines typed, never the y answering the question");
    assert!(fs::read_to_string(p.join(".nibux/.gitignore")).unwrap().contains("history"));
}

#[test]
fn a_chat_whose_input_is_no_terminal_reads_plain_lines_and_keeps_no_history() {
    if !common::test_home("a_chat_whose_input_is_no_terminal_reads_plain_lines_and_keeps_no_history") { return; }
    let p = project("piped");
    let (url, _requests) = common::model(vec![common::says("Hi.")]);
    let mut child = common::nibux_in(&p).args(["chat", "--base-url", &url, "--model", "m"])
        .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
    child.stdin.take().unwrap().write_all(b"Hello \x1b[D there.\n/quit\n").unwrap();
    let out = child.wait_with_output().unwrap();
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(out.status.success() && text.contains("Hello \x1b[D there."), "taken as typed: {text:?}");
    assert!(!p.join(".nibux/history").exists(), "no history from a pipe");
}
