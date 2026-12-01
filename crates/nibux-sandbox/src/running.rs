//! A long-lived program started confined (design page §26), and the ONE way it is stopped: its whole process group
//! killed, the leader reaped, then what was made for it removed. Its drop stops it; so does a `Stopper`, from another
//! thread (a second Ctrl-C, which exits without running any drop: review finding M9-4).
use crate::{placeholder, process};
use std::process::{Child, ChildStderr, ChildStdin, ChildStdout};
use std::sync::{Arc, Mutex, MutexGuard, Weak};

/// A long-lived program started confined: its pipes, and what was stripped from its environment.
/// Dropped, it stops the program and everything it started (its process group), then removes its scratch directory.
pub struct Running {
    pub stdin: Option<ChildStdin>,
    pub stdout: Option<ChildStdout>,
    pub stderr: Option<ChildStderr>,
    /// The variables removed from its environment: (name, value).
    pub stripped: Vec<(String, String)>,
    group: Arc<Mutex<Group>>,
}

/// The program and what was made for it, removed once it is stopped.
struct Group {
    child: Child,
    stopped: bool,
    scratch: Option<process::Scratch>,
    /// The empty directories made for it: removed after the program is stopped.
    held: Option<placeholder::Held>,
}

/// Stops a `Running` from any thread, the same stop as its drop; nothing once it is already stopped or dropped.
#[derive(Clone)]
pub struct Stopper(Weak<Mutex<Group>>);

impl Group {
    fn exited(&mut self) -> Option<i32> {
        self.child.try_wait().ok().flatten().map(|status| status.code().unwrap_or(-1))
    }

    fn stop(&mut self) {
        if self.stopped {
            return;
        }
        if self.exited().is_none() {
            process::stop_group(self.child.id());
        }
        let _ = self.child.wait();
        self.held = None;
        self.scratch = None;
        self.stopped = true;
    }
}

fn locked(group: &Mutex<Group>) -> MutexGuard<'_, Group> {
    group.lock().unwrap_or_else(|e| e.into_inner())
}

impl Running {
    pub(crate) fn new(mut child: Child, scratch: process::Scratch, held: placeholder::Held, stripped: Vec<(String, String)>) -> Running {
        let (stdin, stdout, stderr) = (child.stdin.take(), child.stdout.take(), child.stderr.take());
        let group = Group { child, stopped: false, scratch: Some(scratch), held: Some(held) };
        Running { stdin, stdout, stderr, stripped, group: Arc::new(Mutex::new(group)) }
    }

    /// The program's exit code when it has ended (-1: ended by a signal); None while it runs.
    pub fn exited(&mut self) -> Option<i32> {
        locked(&self.group).exited()
    }

    /// A handle that stops this program from another thread.
    pub fn stopper(&self) -> Stopper {
        Stopper(Arc::downgrade(&self.group))
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        locked(&self.group).stop();
    }
}

impl Stopper {
    /// Stop the program as its drop would: its process group killed, reaped, what was made for it removed.
    pub fn stop(&self) {
        if let Some(group) = self.0.upgrade() {
            locked(&group).stop();
        }
    }
}
