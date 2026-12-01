//! The stdio transport: a long-lived child, started CONFINED by the sandbox brick, newline-delimited JSON on its
//! stdin and stdout; its stderr kept (its last bytes) to say why it stopped. Its stdin is written on a thread of its
//! own (review finding M9-3): a server that stops reading blocks that thread, never the session.
use crate::rpc::{self, Channel, Incoming};
use crate::{bounded, McpError};
use nibux_sandbox::{Policy, Running};
use serde_json::Value;
use std::io::{BufReader, ErrorKind, Read, Write};
use std::process::ChildStdin;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, SyncSender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// The most bytes of a server's stderr kept.
const STDERR_KEPT: usize = 2048;

/// The most messages read ahead of the client: past it the reader waits, and the server's writes with it.
const QUEUED: usize = 8;

/// A message as the reader hands it on: the message, or the bound on one message gone over.
type Received = Result<Value, McpError>;

pub(crate) struct Stdio {
    running: Running,
    /// Our lines, to the writer thread.
    writer: Sender<String>,
    messages: Receiver<Received>,
    stderr: Arc<Mutex<String>>,
    next: u64,
    /// Why the server is gone, once it is.
    gone: Option<String>,
}

/// Start `command args` confined by `policy`; `env` is the parent's, `extra` the config's (added before the sandbox
/// strips the secrets). Gives the channel and the config's variables that were stripped: (name, value).
pub(crate) fn open(command: &str, args: &[String], extra: &[(String, String)], policy: &Policy, env: &[(String, String)])
                   -> Result<(Stdio, Vec<(String, String)>), McpError> {
    let argv: Vec<String> = std::iter::once(command.to_string()).chain(args.iter().cloned()).collect();
    let mut all: Vec<(String, String)> = env.iter().filter(|(k, _)| !extra.iter().any(|(e, _)| e == k)).cloned().collect();
    all.extend(extra.iter().cloned());
    let mut running = nibux_sandbox::start(&argv, policy, &all)
        .map_err(|e| McpError::Start(format!("{command} cannot be started confined: {e}")))?;
    let stripped = running.stripped.iter().filter(|(k, _)| extra.iter().any(|(e, _)| e == k)).cloned().collect();
    let (stdin, stdout, stderr) = match (running.stdin.take(), running.stdout.take(), running.stderr.take()) {
        (Some(i), Some(o), Some(e)) => (i, o, e),
        _ => return Err(McpError::Start(format!("{command}: its pipes were not given"))),
    };
    let (sender, messages) = mpsc::sync_channel(QUEUED);
    std::thread::spawn(move || read_messages(stdout, &sender));
    let (writer, lines) = mpsc::channel();
    std::thread::spawn(move || write_lines(stdin, &lines));
    let kept = Arc::new(Mutex::new(String::new()));
    let tail = kept.clone();
    std::thread::spawn(move || keep_tail(stderr, &tail));
    Ok((Stdio { running, writer, messages, stderr: kept, next: 1, gone: None }, stripped))
}

/// Read the server's stdout, one message per line, each line bounded: one over the bound is said (`TooLarge`) and
/// the rest of it passed over unkept. A line that is not JSON is skipped.
fn read_messages(stdout: impl Read, sender: &SyncSender<Received>) {
    let mut reader = BufReader::new(stdout);
    loop {
        let message = match bounded::line(&mut reader) {
            Ok(Some(line)) => match serde_json::from_str::<Value>(&line) {
                Ok(message) => Ok(message),
                Err(_) => continue,
            },
            Err(e) if e.kind() == ErrorKind::FileTooLarge => Err(McpError::TooLarge),
            Ok(None) | Err(_) => return,
        };
        let over = message.is_err();
        if sender.send(message).is_err() || (over && bounded::skip_line(&mut reader).is_err()) {
            return;
        }
    }
}

/// Write our lines to the server's stdin until it closes (a write fails) or the channel does. A server that stops
/// reading blocks this thread only: the waiting call meets its time limit as for any silence.
fn write_lines(mut stdin: ChildStdin, lines: &Receiver<String>) {
    for line in lines {
        if stdin.write_all(line.as_bytes()).and_then(|_| stdin.flush()).is_err() {
            return;
        }
    }
}

/// Read the server's stderr to its end, keeping its last bytes.
fn keep_tail(mut stderr: impl Read, tail: &Mutex<String>) {
    let mut buffer = [0u8; 1024];
    while let Ok(n) = stderr.read(&mut buffer) {
        if n == 0 {
            break;
        }
        let mut kept = tail.lock().unwrap_or_else(|e| e.into_inner());
        kept.push_str(&String::from_utf8_lossy(&buffer[..n]));
        if kept.len() > STDERR_KEPT {
            let mut cut = kept.len() - STDERR_KEPT;
            while !kept.is_char_boundary(cut) {
                cut += 1;
            }
            kept.drain(..cut);
        }
    }
}

impl Stdio {
    /// Hand a message to the writer thread; it has ended only when the server's stdin closed.
    fn send(&mut self, message: &Value) -> Result<(), McpError> {
        if self.writer.send(format!("{message}\n")).is_err() {
            return Err(self.died());
        }
        Ok(())
    }

    /// The server has stopped: its exit and the end of its stderr, said now and at every later call.
    fn died(&mut self) -> McpError {
        if self.gone.is_none() {
            let mut exit = None;
            for _ in 0..50 {
                exit = self.running.exited();
                if exit.is_some() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            std::thread::sleep(Duration::from_millis(50));       // the last of its stderr is read
            let exit = exit.map(|code| format!("exit code {code}")).unwrap_or_else(|| "its output closed".to_string());
            let said = self.stderr.lock().unwrap_or_else(|e| e.into_inner()).trim().to_string();
            self.gone = Some(if said.is_empty() { format!("{exit}; nothing on its stderr") } else { format!("{exit}; the end of its stderr: {said}") });
        }
        McpError::Gone(self.gone.clone().unwrap_or_default())
    }
}

impl Channel for Stdio {
    fn request(&mut self, method: &str, params: Value, wait: Duration) -> Result<Value, McpError> {
        if let Some(why) = &self.gone {
            return Err(McpError::Gone(why.clone()));
        }
        let id = self.next;
        self.next += 1;
        self.send(&rpc::request(id, method, params))?;
        let deadline = Instant::now() + wait;
        loop {
            match self.messages.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
                Ok(Err(over)) => return Err(over),
                Ok(Ok(message)) => match rpc::classify(&message, id) {
                    Incoming::Answer(answer) => return answer,
                    Incoming::Request { id, method } => self.send(&rpc::reply(&id, &method))?,
                    Incoming::Other => {}
                },
                Err(RecvTimeoutError::Timeout) => return Err(McpError::Timeout { method: method.to_string(), seconds: wait.as_secs_f64() }),
                Err(RecvTimeoutError::Disconnected) => return Err(self.died()),
            }
        }
    }

    fn stopper(&self) -> Option<nibux_sandbox::Stopper> {
        Some(self.running.stopper())
    }

    fn notify(&mut self, method: &str, params: Value) -> Result<(), McpError> {
        match &self.gone {
            Some(why) => Err(McpError::Gone(why.clone())),
            None => self.send(&rpc::notification(method, params)),
        }
    }
}
