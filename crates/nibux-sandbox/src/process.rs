//! Runs a command line to its end or to its time limit, its two outputs read as one stream.
use std::io::{Read, Write};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

/// What the child runs between fork and exec (an enforcer that confines the process itself: Landlock, seccomp).
/// It allocates nothing: everything it reads was made before the fork.
pub(crate) type Hook = Box<dyn Fn() -> std::io::Result<()> + Send + Sync>;

/// A private temporary directory for one command, removed when dropped.
pub(crate) struct Scratch(PathBuf);

static COUNTER: AtomicU64 = AtomicU64::new(0);

impl Scratch {
    pub(crate) fn new() -> std::io::Result<Scratch> {
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("nibux-scratch-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&dir)?;
        Ok(Scratch(dir.canonicalize()?))
    }

    pub(crate) fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// (exit code, combined output, stopped by the time limit).
pub(crate) fn run(argv: &[String], input: &[u8], cwd: &Path, env: &[(String, String)], limit: Duration, hook: Option<Hook>)
                  -> Result<(i32, String, bool), String> {
    let (mut reader, writer) = std::io::pipe().map_err(|e| e.to_string())?;
    let mut command = prepared(argv, cwd, env, hook);
    command.stdin(if input.is_empty() { Stdio::null() } else { Stdio::piped() }).stdout(writer.try_clone().map_err(|e| e.to_string())?).stderr(writer);
    let mut child = command.spawn().map_err(|e| format!("{}: {e}", argv[0]))?;
    drop(command);                                   // closes this process's copies of the pipe's write end
    let feeder = child.stdin.take().map(|mut stdin| {
        let bytes = input.to_vec();
        std::thread::spawn(move || {
            let _ = stdin.write_all(&bytes);         // a command that does not read its input closes the pipe: not ours to fail
        })
    });
    let collector = std::thread::spawn(move || {
        let mut bytes = Vec::new();
        let _ = reader.read_to_end(&mut bytes);
        String::from_utf8_lossy(&bytes).into_owned()
    });
    let started = Instant::now();
    let (status, timed_out) = loop {
        if let Some(status) = child.try_wait().map_err(|e| e.to_string())? {
            break (status, false);
        }
        if started.elapsed() >= limit {
            stop_group(child.id());
            break (child.wait().map_err(|e| e.to_string())?, true);
        }
        std::thread::sleep(Duration::from_millis(10));
    };
    if let Some(feeder) = feeder {
        let _ = feeder.join();
    }
    let output = collector.join().map_err(|_| "the output reader failed".to_string())?;
    Ok((status.code().unwrap_or(-1), output, timed_out))
}

/// The ONE builder of a process (design page §9.3 (d)): the driver's argv, the project as its directory, only the
/// environment given, its own process group (so it is stopped whole), the enforcer's hook when there is one.
fn prepared(argv: &[String], cwd: &Path, env: &[(String, String)], hook: Option<Hook>) -> Command {
    let mut command = Command::new(&argv[0]);
    command.args(&argv[1..]).current_dir(cwd).env_clear().envs(env.iter().cloned()).process_group(0);
    if let Some(hook) = hook {
        // SAFETY: the hook makes system calls only, on data built before the fork (see `Hook`)
        unsafe { command.pre_exec(hook) };
    }
    command
}

/// A long-lived program, its three outputs piped to the caller (design page §26).
pub(crate) fn start(argv: &[String], cwd: &Path, env: &[(String, String)], hook: Option<Hook>) -> Result<Child, String> {
    prepared(argv, cwd, env, hook).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped())
        .spawn().map_err(|e| format!("{}: {e}", argv[0]))
}

/// Stop the command and everything it started: the whole process group, so no grandchild keeps the pipe open.
pub(crate) fn stop_group(leader: u32) {
    let _ = Command::new("/bin/kill").args(["-KILL", "--", &format!("-{leader}")]).status();
}
