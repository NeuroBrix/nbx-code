//! Runs a command line to its end or to its time limit, its two outputs read as one stream.
use std::io::{Read, Write};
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
fn kept(reader: &mut impl Read) -> Kept {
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

/// The ONE builder of a process (design page §9.3 (d)): the driver's argv, the project as its directory, only the
/// environment given, its own process group (so it is stopped whole), the enforcer's hook when there is one.
fn prepared(argv: &[String], cwd: &Path, env: &[(String, String)], hook: Option<Hook>) -> Command {
    let mut command = Command::new(&argv[0]);
    command.args(&argv[1..]).current_dir(cwd).env_clear().envs(env.iter().cloned());
    own_group(&mut command, hook);
    command
}

/// Unix: its own process group, and the enforcer's hook run between fork and exec.
#[cfg(unix)]
fn own_group(command: &mut Command, hook: Option<Hook>) {
    use std::os::unix::process::CommandExt;
    command.process_group(0);
    if let Some(hook) = hook {
        // SAFETY: the hook makes system calls only, on data built before the fork (see `Hook`)
        unsafe { command.pre_exec(hook) };
    }
}

/// Windows: no driver gives a hook (the sandbox refuses by name before any start, `confined`).
#[cfg(windows)]
fn own_group(_command: &mut Command, hook: Option<Hook>) {
    debug_assert!(hook.is_none(), "no Windows driver gives a hook");
}

/// A long-lived program, its three outputs piped to the caller (design page §26).
pub(crate) fn start(argv: &[String], cwd: &Path, env: &[(String, String)], hook: Option<Hook>) -> Result<Child, String> {
    prepared(argv, cwd, env, hook).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped())
        .spawn().map_err(|e| format!("{}: {e}", argv[0]))
}

/// Stop the command and everything it started: the whole process group, so no grandchild keeps the pipe open.
#[cfg(unix)]
pub(crate) fn stop_group(leader: u32) {
    let _ = Command::new("/bin/kill").args(["-KILL", "--", &format!("-{leader}")]).status();
}

/// Windows: the process and its descendants.
#[cfg(windows)]
pub(crate) fn stop_group(leader: u32) {
    let _ = Command::new("taskkill").args(["/T", "/F", "/PID", &leader.to_string()]).status();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sh(line: &str) -> (i32, Kept, bool) {
        let argv = ["/bin/sh".to_string(), "-c".to_string(), line.to_string()];
        run(&argv, &[], Path::new("/"), &[("PATH".to_string(), "/usr/bin:/bin".to_string())], Duration::from_secs(30), None).unwrap()
    }

    /// Review note M11-4, at its root: a command's output is read whole before any cut, so a command that floods
    /// (`yes`) fills nibux's memory until its time limit. Kept: the first `HEAD` bytes and the last `TAIL` (a
    /// wrapper's last word is there), the rest counted; the pipe is still read to its end (the command never blocks).
    #[test]
    fn a_flood_of_output_keeps_its_head_and_its_last_words_and_counts_the_rest() {
        let (exit, kept, timed_out) = sh("printf FIRST; head -c 20000000 /dev/zero | tr '\\0' a; printf LAST");
        assert_eq!((exit, timed_out), (0, false));
        assert!(kept.text.len() < HEAD + TAIL + 200, "{} bytes kept in memory", kept.text.len());
        assert!(kept.text.starts_with("FIRST") && kept.text.ends_with("aaaLAST"), "the head and the last words");
        assert_eq!(kept.cut, (5 + 20_000_000 + 4 - HEAD - TAIL) as u64, "every byte not kept is counted");
        assert!(kept.text.contains(&format!("[{} bytes of output not kept]", kept.cut)), "said where it was cut");
        let (_, small, _) = sh("printf 'one\\ntwo'");
        assert_eq!((small.text.as_str(), small.cut), ("one\ntwo", 0), "an ordinary output is whole");
    }
}
