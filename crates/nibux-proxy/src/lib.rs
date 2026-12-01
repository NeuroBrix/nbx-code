//! The network, opened only through a local proxy with an allow-list (design page §22).
//!
//! CONTRACT (brick 15 of NBX Code; it EXECUTES — it decides nothing beyond matching a host against the list it was
//! given; std only).
//! - `AllowList::parse(text, source)`: `{"allow": ["pypi.org", "*.pythonhosted.org"]}`; a file not of that shape is
//!   refused by name. `allows(host)`: an exact host or a `*.` domain (any case); `evilpypi.org` is not `pypi.org`.
//! - `Proxy::start(allow, socket)`: listens on 127.0.0.1 (an ephemeral port) and on the Unix socket `socket` (the
//!   Linux sandbox's bridge reaches it there). `CONNECT host:port` (HTTPS: the content is never seen) and absolute-form
//!   HTTP requests (`GET http://host/…`). An allowed host: a connection upstream, the bytes copied both ways until a
//!   side closes. Any other: `403`, its body naming the host and the files that would allow it.
//! - Every connection is one `Event` (host, port, allowed, bytes each way); `take_events` hands over those since the
//!   last call (the session appends them to the result of the call that made them).
//! - Refuses by name: a request it cannot read, a target without a host.

mod allow;
mod serve;

pub use allow::AllowList;

use std::io;
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// One connection asked of the proxy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Event {
    pub host: String,
    pub port: u16,
    pub allowed: bool,
    pub bytes_up: u64,
    pub bytes_down: u64,
}

impl Event {
    /// One line, as the call's result shows it.
    pub fn line(&self) -> String {
        if self.allowed {
            format!("[network] {}:{} allowed ({} bytes out, {} bytes in)", self.host, self.port, self.bytes_up, self.bytes_down)
        } else {
            format!("[network] {}:{} REFUSED (not in the allow-list)", self.host, self.port)
        }
    }
}

pub struct Proxy {
    pub port: u16,
    pub socket: PathBuf,
    events: Arc<Mutex<Vec<Event>>>,
}

impl Proxy {
    /// Start listening (TCP on 127.0.0.1 and, on Unix, the socket); each connection is served on its own thread.
    pub fn start(allow: AllowList, socket: &Path) -> io::Result<Proxy> {
        let tcp = TcpListener::bind("127.0.0.1:0")?;
        let port = tcp.local_addr()?.port();
        let events = Arc::new(Mutex::new(Vec::new()));
        let allow = Arc::new(allow);
        serve::accept_tcp(tcp, Arc::clone(&allow), Arc::clone(&events));
        #[cfg(unix)]
        {
            let _ = std::fs::remove_file(socket);
            let unix = std::os::unix::net::UnixListener::bind(socket)?;
            serve::accept_unix(unix, allow, Arc::clone(&events));
        }
        Ok(Proxy { port, socket: socket.to_path_buf(), events })
    }

    /// The connections asked since the last call, in order.
    pub fn take_events(&self) -> Vec<Event> {
        self.events.lock().map(|mut e| std::mem::take(&mut *e)).unwrap_or_default()
    }
}

/// Inside a Linux sandbox's own network (design page §22): listen on its 127.0.0.1:`port`, pass every connection to
/// the proxy's Unix `socket`, run `command` meanwhile, and end with its exit code. Bound BEFORE the command starts,
/// so the command never races the bridge.
#[cfg(unix)]
pub fn bridge(socket: &Path, port: u16, command: &[String]) -> i32 {
    let listener = match TcpListener::bind(("127.0.0.1", port)) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("nibux bridge: 127.0.0.1:{port} cannot be listened on: {e}");
            return 126;
        }
    };
    let socket = socket.to_path_buf();
    std::thread::spawn(move || {
        for client in listener.incoming().flatten() {
            let socket = socket.clone();
            std::thread::spawn(move || serve::splice_to_unix(client, &socket));
        }
    });
    let Some((program, args)) = command.split_first() else { return 127 };
    match std::process::Command::new(program).args(args).status() {
        Ok(status) => status.code().unwrap_or(128),
        Err(e) => {
            eprintln!("nibux bridge: {program}: {e}");
            127
        }
    }
}

impl Drop for Proxy {
    /// The socket's file goes with the session (the listening threads end with the process).
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.socket);
    }
}
