//! Runs a command line to its end or to its time limit, its two outputs read as one stream.
//! One builder of a process per system: `prepared` here on Unix, `windows::spawn` on Windows (the standard
//! library's `Command` cannot start a process in an AppContainer).
use std::io::Read;
#[cfg(unix)]
use std::io::Write;
use std::path::{Path, PathBuf};
#[cfg(unix)]
use std::process::{Child, Command, Stdio};
use std::process::{ChildStderr, ChildStdin, ChildStdout};
use std::sync::atomic::{AtomicU64, Ordering};
#[cfg(unix)]
use std::time::{Duration, Instant};

#[cfg(windows)]
pub(crate) use crate::windows::spawn::{run, start, Hook, Leader};

/// What the child runs between fork and exec (an enforcer that confines the process itself: Landlock, seccomp).
/// It allocates nothing: everything it reads was made before the fork.
#[cfg(unix)]
pub(crate) type Hook = Box<dyn Fn() -> std::io::Result<()> + Send + Sync>;

/// A long-lived program as it was started: its pipes, and the handle by which it is stopped.
pub(crate) struct Started {
    pub(crate) stdin: Option<ChildStdin>,
    pub(crate) stdout: Option<ChildStdout>,
    pub(crate) stderr: Option<ChildStderr>,
    pub(crate) leader: Leader,
}

/// Unix: the leader of the program's process group.
#[cfg(unix)]
pub(crate) struct Leader(Child);

#[cfg(unix)]
impl Leader {
    /// The exit code when the program has ended (-1: ended by a signal); None while it runs.
    pub(crate) fn exited(&mut self) -> Option<i32> {
        self.0.try_wait().ok().flatten().map(|status| status.code().unwrap_or(-1))
    }

    /// Kill the whole process group, then reap the leader.
    pub(crate) fn stop(&mut self) {
        if self.exited().is_none() {
            stop_group(self.0.id());
        }
        let _ = self.0.wait();
    }
}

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

/// The most bytes kept of the start of a command's output (as nibux-trust's bound of one file), and of its end.
pub(crate) const HEAD: usize = 16 * 1024 * 1024;
pub(crate) const TAIL: usize = 8 * 1024;

/// What was kept of a command's combined output.
pub(crate) struct Kept {
    pub(crate) text: String,
    /// The bytes not kept.
    pub(crate) cut: u64,
}

/// (exit code, combined output, stopped by the time limit).
#[cfg(unix)]
pub(crate) fn run(argv: &[String], input: &[u8], cwd: &Path, env: &[(String, String)], limit: Duration, hook: Option<Hook>)
                  -> Result<(i32, Kept, bool), String> {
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
    let collector = std::thread::spawn(move || kept(&mut reader));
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

/// `reader` read to its end (the command never blocks on a full pipe), keeping its first `HEAD` bytes and its last
/// `TAIL`: what lies between is counted, and said where it was cut.
pub(crate) fn kept(reader: &mut impl Read) -> Kept {
    let (mut head, mut tail, mut cut) = (Vec::new(), Vec::new(), 0u64);
    let mut chunk = vec![0u8; 64 * 1024];
    loop {
        let n = match reader.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => break,
        };
        let into_head = n.min(HEAD - head.len());
        head.extend_from_slice(&chunk[..into_head]);
        tail.extend_from_slice(&chunk[into_head..n]);
        if tail.len() > 2 * TAIL {                       // drop the oldest, keeping the last TAIL
            let over = tail.len() - TAIL;
            tail.drain(..over);
            cut += over as u64;
        }
    }
    if tail.len() > TAIL {
        let over = tail.len() - TAIL;
        tail.drain(..over);
        cut += over as u64;
    }
    let mut text = String::from_utf8_lossy(&head).into_owned();
    if cut > 0 {
        text.push_str(&format!("\n[{cut} bytes of output not kept]\n"));
    }
    text.push_str(&String::from_utf8_lossy(&tail));
    Kept { text, cut }
}

/// The ONE builder of a process on Unix (design page §9.3 (d)): the driver's argv, the project as its directory, only the
/// environment given, its own process group (so it is stopped whole), the enforcer's hook when there is one.
#[cfg(unix)]
fn prepared(argv: &[String], cwd: &Path, env: &[(String, String)], hook: Option<Hook>) -> Command {
    use std::os::unix::process::CommandExt;
    let mut command = Command::new(&argv[0]);
    command.args(&argv[1..]).current_dir(cwd).env_clear().envs(env.iter().cloned()).process_group(0);
    if let Some(hook) = hook {
        // SAFETY: the hook makes system calls only, on data built before the fork (see `Hook`)
        unsafe { command.pre_exec(hook) };
    }
    command
}

/// A long-lived program, its three outputs piped to the caller (design page §26).
#[cfg(unix)]
pub(crate) fn start(argv: &[String], cwd: &Path, env: &[(String, String)], hook: Option<Hook>) -> Result<Started, String> {
    let mut child = prepared(argv, cwd, env, hook).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped())
        .spawn().map_err(|e| format!("{}: {e}", argv[0]))?;
    Ok(Started { stdin: child.stdin.take(), stdout: child.stdout.take(), stderr: child.stderr.take(), leader: Leader(child) })
}

/// Stop the command and everything it started: the whole process group, so no grandchild keeps the pipe open.
#[cfg(unix)]
pub(crate) fn stop_group(leader: u32) {
    let _ = Command::new("/bin/kill").args(["-KILL", "--", &format!("-{leader}")]).status();
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    /// Review note M11-4, at its root: a command's output is read whole before any cut, so a command that floods
    /// (`yes`) fills nibux's memory until its time limit. Kept: the first `HEAD` bytes and the last `TAIL` (a
    /// wrapper's last word is there), the rest counted; the reader is still read to its end (the command never blocks).
    #[test]
    fn a_flood_of_output_keeps_its_head_and_its_last_words_and_counts_the_rest() {
        let mut flood = Cursor::new("FIRST").chain(std::io::repeat(b'a').take(20_000_000)).chain(Cursor::new("LAST"));
        let kept = kept(&mut flood);
        assert!(kept.text.len() < HEAD + TAIL + 200, "{} bytes kept in memory", kept.text.len());
        assert!(kept.text.starts_with("FIRST") && kept.text.ends_with("aaaLAST"), "the head and the last words");
        assert_eq!(kept.cut, (5 + 20_000_000 + 4 - HEAD - TAIL) as u64, "every byte not kept is counted");
        assert!(kept.text.contains(&format!("[{} bytes of output not kept]", kept.cut)), "said where it was cut");
        assert_eq!(flood.read(&mut [0u8; 1]).unwrap(), 0, "read to its end");
        let small = super::kept(&mut Cursor::new("one\ntwo"));
        assert_eq!((small.text.as_str(), small.cut), ("one\ntwo", 0), "an ordinary output is whole");
    }
}
