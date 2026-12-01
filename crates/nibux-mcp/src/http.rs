//! The HTTP transport over HTTP/1.1, plain or over TLS (one connection of `nibux-tls` per POST, its host judged by
//! the session's network first: `gate.rs`): the answer read as JSON or as an event stream, the server's
//! `Mcp-Session-Id` kept and sent back.
use crate::bounded::{self, MOST_MESSAGE};
use crate::rpc::{self, Channel, Incoming};
use crate::gate::Seen;
use crate::{Contact, Gate, McpError, Reach};
use serde_json::Value;
use nibux_tls::{Address, Connection, Tls, TlsError};
use std::io::{BufRead, BufReader, ErrorKind, Read, Write};
use std::time::{Duration, Instant};

/// The longest wait for a connection, whatever the message's bound.
const CONNECT: Duration = Duration::from_secs(10);

pub(crate) struct Http {
    address: Address,
    tls: Tls,
    gate: Gate,
    /// The server's name, for the connections recorded.
    server: String,
    /// The connections to a host not on this machine since they were last taken.
    contacts: Vec<Contact>,
    headers: Vec<(String, String)>,
    session: Option<String>,
    protocol: Option<String>,
    next: u64,
}

/// What came back from one POST: its status, whether it is an event stream, and its body as it arrives.
struct Answer {
    status: u16,
    stream: bool,
    body: Box<dyn BufRead>,
}

/// The `http://` or `https://` server `server`; `reach` holds the anchors its certificate is checked against and the
/// network its host must be allowed by.
pub(crate) fn open(url: &str, headers: &[(String, String)], reach: &Reach, server: &str) -> Result<Http, McpError> {
    let address = Address::parse(url).map_err(|e| McpError::Address(e.to_string()))?;
    Ok(Http { address, tls: reach.tls.clone(), gate: reach.gate.clone(), server: server.to_string(), contacts: Vec::new(),
              headers: headers.to_vec(), session: None, protocol: None, next: 1 })
}

/// The most bytes of a refusal's body read (only its start is said).
const REFUSAL_READ: u64 = 4096;

/// An I/O error as the client's: a wait that ran out is a timeout of `method`; a bounded read gone over, `TooLarge`.
fn waited(error: std::io::Error, method: &str, wait: Duration) -> McpError {
    match error.kind() {
        ErrorKind::WouldBlock | ErrorKind::TimedOut => McpError::Timeout { method: method.to_string(), seconds: wait.as_secs_f64() },
        ErrorKind::FileTooLarge => McpError::TooLarge,
        _ => McpError::Gone(error.to_string()),
    }
}

impl Http {
    fn post(&mut self, message: &Value, method: &str, wait: Duration) -> Result<Answer, McpError> {
        let mut stream = self.connect(wait.min(CONNECT))?;
        let _ = stream.socket().set_read_timeout(Some(wait));
        let _ = stream.socket().set_write_timeout(Some(wait));    // a server that stops reading meets the same bound
        let body = message.to_string();
        let mut head = format!("POST {} HTTP/1.1\r\nHost: {}\r\nContent-Type: application/json\r\n\
                                Accept: application/json, text/event-stream\r\nConnection: close\r\nContent-Length: {}\r\n",
                               self.address.path, self.address.authority(), body.len());
        let kept = [("Mcp-Session-Id", &self.session), ("MCP-Protocol-Version", &self.protocol)];
        let kept = kept.iter().filter_map(|(name, value)| value.as_ref().map(|v| (name.to_string(), v.clone())));
        for (name, value) in self.headers.iter().cloned().chain(kept) {
            head.push_str(&format!("{name}: {value}\r\n"));
        }
        head.push_str("\r\n");
        stream.write_all(head.as_bytes()).and_then(|_| stream.write_all(body.as_bytes())).and_then(|_| stream.flush())
            .map_err(|e| waited(e, method, wait))?;
        let mut reader = BufReader::new(stream);
        let (status, stream_kind, chunked, length, session) = read_head(&mut reader).map_err(|e| waited(e, method, wait))?;
        if session.is_some() {
            self.session = session;
        }
        if length.is_some_and(|n| n > MOST_MESSAGE as u64) {
            return Err(McpError::TooLarge);                       // said by its head: never read
        }
        let body: Box<dyn BufRead> = match (chunked, length) {
            (true, _) => Box::new(BufReader::new(Chunked { inner: reader, left: 0, done: false })),
            (false, Some(n)) => Box::new(BufReader::new(reader.take(n))),
            (false, None) => Box::new(reader),
        };
        Ok(Answer { status, stream: stream_kind, body })
    }
}

impl Http {
    /// One connection. A host the person's proxy reaches is judged by its name (the proxy resolves it) and reached
    /// through the proxy. Otherwise its name is judged first (no lookup of a name the network does not open), then it
    /// is resolved and each address judged again (a host not on this machine recorded, refused by name when the network
    /// opens none of them); the allowed addresses are tried in order, the first that accepts reached.
    fn connect(&mut self, wait: Duration) -> Result<Connection, McpError> {
        let unreached = |e: TlsError, origin: String| match e {
            TlsError::Connect(why) => McpError::Start(format!("{origin} could not be reached: {why}")),
            other => McpError::Start(other.to_string()),
        };
        if self.tls.proxy_for(&self.address).is_some() {
            self.judged(Seen::Proxied)?;
            return nibux_tls::connect(&self.address, wait, &self.tls).map_err(|e| unreached(e, self.address.origin()));
        }
        if !self.gate.may_look_up(&self.address.host) {
            return Err(self.refused(crate::gate::literal(&self.address.host).map_or(Seen::Unresolved, Seen::At)));
        }
        let all = nibux_tls::resolve(&self.address).map_err(|e| unreached(e, self.address.origin()))?;
        let allowed: Vec<_> = all.iter().filter(|at| self.gate.judge(&self.address.host, Some(at.ip())) != Some(false)).copied().collect();
        let Some(first) = allowed.first() else { return Err(self.refused(Seen::At(all[0].ip()))) };
        self.judged(Seen::At(first.ip()))?;
        nibux_tls::connect_any(&self.address, &allowed, wait, &self.tls).map_err(|e| unreached(e, self.address.origin()))
    }

    /// The network's verdict on this server's host as it was `seen`, recorded when it is not this machine; a refusal,
    /// by name.
    fn judged(&mut self, seen: Seen) -> Result<(), McpError> {
        match self.gate.judge(&self.address.host, seen.address()) {
            Some(false) => Err(self.refused(seen)),
            Some(true) => {
                self.contacts.push(Contact { server: self.server.clone(), host: self.address.host.clone(), port: self.address.port,
                                             allowed: true });
                Ok(())
            }
            None => Ok(()),
        }
    }

    /// The connection refused by the network, recorded.
    fn refused(&mut self, seen: Seen) -> McpError {
        let contact = Contact { server: self.server.clone(), host: self.address.host.clone(), port: self.address.port, allowed: false };
        self.contacts.push(contact.clone());
        McpError::Network(contact, self.gate.refusal(&self.address.host, self.address.port, seen))
    }
}

type Head = (u16, bool, bool, Option<u64>, Option<String>);

/// (status, an event stream, chunked, the declared length, the session id).
fn read_head(reader: &mut impl BufRead) -> std::io::Result<Head> {
    let line = bounded::line(reader)?.unwrap_or_default();
    let status = line.split_whitespace().nth(1).and_then(|s| s.parse::<u16>().ok())
        .ok_or_else(|| std::io::Error::new(ErrorKind::InvalidData, format!("not an HTTP status line: {line:?}")))?;
    let (mut stream, mut chunked, mut length, mut session) = (false, false, None, None);
    loop {
        let line = bounded::line(reader)?.unwrap_or_default();
        if line.is_empty() || line == "\r\n" || line == "\n" {
            return Ok((status, stream, chunked, length, session));
        }
        let (name, value) = line.split_once(':').unwrap_or((&line, ""));
        let value = value.trim();
        match name.trim().to_ascii_lowercase().as_str() {
            "content-type" => stream = value.to_ascii_lowercase().starts_with("text/event-stream"),
            "transfer-encoding" => chunked = value.to_ascii_lowercase().contains("chunked"),
            "content-length" => length = value.parse().ok(),
            "mcp-session-id" => session = Some(value.to_string()),
            _ => {}
        }
    }
}

/// A chunked body: each chunk's size in hexadecimal on its own line, a zero-size chunk at the end.
struct Chunked<R> {
    inner: R,
    left: usize,
    done: bool,
}

impl<R: BufRead> Read for Chunked<R> {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        while self.left == 0 && !self.done {
            let Some(line) = bounded::line(&mut self.inner)? else {
                self.done = true;
                break;
            };
            if line.trim().is_empty() {
                continue;                                          // the CR LF that ends the chunk before
            }
            let size = usize::from_str_radix(line.trim().split(';').next().unwrap_or(""), 16)
                .map_err(|_| std::io::Error::new(ErrorKind::InvalidData, format!("not a chunk size: {line:?}")))?;
            self.left = size;
            self.done = size == 0;
        }
        if self.done {
            return Ok(0);
        }
        let most = buffer.len().min(self.left);
        let n = self.inner.read(&mut buffer[..most])?;
        self.left -= n;
        self.done = n == 0;
        Ok(n)
    }
}

/// The answer to request `id` in a JSON body (one message or a batch).
fn from_json(body: &mut dyn BufRead, id: u64, method: &str, wait: Duration) -> Result<Value, McpError> {
    let mut bytes = Vec::new();
    body.take(MOST_MESSAGE as u64 + 1).read_to_end(&mut bytes).map_err(|e| waited(e, method, wait))?;
    if bytes.len() > MOST_MESSAGE {
        return Err(McpError::TooLarge);
    }
    let text = String::from_utf8_lossy(&bytes);
    let value: Value = serde_json::from_str(&text).map_err(|e| McpError::Protocol(format!("not JSON ({e}): {text:.200}")))?;
    let messages = match value {
        Value::Array(list) => list,
        one => vec![one],
    };
    for message in &messages {
        if let Incoming::Answer(answer) = rpc::classify(message, id) {
            return answer;
        }
    }
    Err(McpError::Protocol(format!("the answer to {method} is not in the server's body: {text:.200}")))
}

/// The answer to request `id` in an event stream: the events are read until the one that answers it.
fn from_stream(body: &mut dyn BufRead, id: u64, method: &str, wait: Duration) -> Result<Value, McpError> {
    let deadline = Instant::now() + wait;
    let mut data = String::new();
    loop {
        let line = bounded::line(body).map_err(|e| waited(e, method, wait))?.unwrap_or_default();
        let n = line.len();
        if let Some(rest) = line.strip_prefix("data:") {
            data.push_str(rest.strip_prefix(' ').unwrap_or(rest).trim_end_matches(['\r', '\n']));
            if data.len() > MOST_MESSAGE {
                return Err(McpError::TooLarge);                   // one event's lines, together over the bound
            }
            continue;
        }
        if !data.is_empty() && (n == 0 || line.trim().is_empty()) {
            if let Ok(message) = serde_json::from_str::<Value>(&data) {
                if let Incoming::Answer(answer) = rpc::classify(&message, id) {
                    return answer;
                }
            }
            data.clear();
        }
        if n == 0 {
            return Err(McpError::Protocol(format!("the event stream ended without the answer to {method}")));
        }
        if Instant::now() >= deadline {
            return Err(McpError::Timeout { method: method.to_string(), seconds: wait.as_secs_f64() });
        }
    }
}

impl Channel for Http {
    fn request(&mut self, method: &str, params: Value, wait: Duration) -> Result<Value, McpError> {
        let id = self.next;
        self.next += 1;
        let mut answer = self.post(&rpc::request(id, method, params), method, wait)?;
        if !(200..300).contains(&answer.status) {
            let mut text = String::new();
            let _ = (&mut answer.body).take(REFUSAL_READ).read_to_string(&mut text);
            return Err(McpError::Protocol(format!("{method}: HTTP {}: {text:.200}", answer.status)));
        }
        if answer.stream {
            from_stream(&mut answer.body, id, method, wait)
        } else {
            from_json(&mut answer.body, id, method, wait)
        }
    }

    fn notify(&mut self, method: &str, params: Value) -> Result<(), McpError> {
        let answer = self.post(&rpc::notification(method, params), method, CONNECT)?;
        match answer.status {
            200..=299 => Ok(()),
            status => Err(McpError::Protocol(format!("{method}: HTTP {status}"))),
        }
    }

    fn negotiated(&mut self, protocol: &str) {
        self.protocol = Some(protocol.to_string());
    }

    fn take_contacts(&mut self) -> Vec<Contact> {
        std::mem::take(&mut self.contacts)
    }
}
