//! One request to the hub (or to the package index, `index.rs`) over HTTP/1.1, plain or over TLS (`nibux-tls`): one
//! connection, `Connection: close`, a JSON body sent with its Content-Length, the answer read within a bound of time
//! and of size.
use crate::{HubError, Token};
use nibux_tls::{Address, Connection, Scheme, Tls};
use serde_json::Value;
use std::io::{BufRead, BufReader, ErrorKind, Read, Write};
use std::time::Duration;

/// The longest wait for a connection.
const CONNECT: Duration = Duration::from_secs(10);

/// The longest wait for each read and each write once connected.
const WAIT: Duration = Duration::from_secs(30);

/// The most bytes of an answer's body read (the model list is the largest).
const MOST_BODY: usize = 4 << 20;

/// The most bytes of one line of an answer's head.
const MOST_LINE: u64 = 8192;

/// What the hub answered: its status and its body as text.
#[derive(Debug)]
pub(crate) struct Answer {
    pub(crate) status: u16,
    pub(crate) text: String,
}

impl Answer {
    /// The body as JSON; `Null` when it is not JSON.
    pub(crate) fn json(&self) -> Value {
        serde_json::from_str(&self.text).unwrap_or(Value::Null)
    }
}

/// The hub's address as the person writes it: its scheme and host, its port only when it is not the scheme's own,
/// and its path when it has one (`https://neurobrix.org`, `http://127.0.0.1:8080`).
pub(crate) fn name_of(hub: &Address) -> String {
    let default = if hub.scheme == Scheme::Https { 443 } else { 80 };
    let origin = if hub.port == default {
        let host = if hub.host.contains(':') { format!("[{}]", hub.host) } else { hub.host.clone() };
        format!("{}://{host}", if hub.scheme == Scheme::Https { "https" } else { "http" })
    } else {
        hub.origin()
    };
    format!("{origin}{}", hub.path.trim_end_matches('/'))
}

/// One request: `method path` under the hub's address, a JSON body when given, the token as a Bearer when given.
pub(crate) fn request(hub: &Address, tls: &Tls, method: &str, path: &str, body: Option<&Value>, bearer: Option<&Token>)
                      -> Result<Answer, HubError> {
    let unreached = |why: String| HubError::Unreached { hub: name_of(hub), why };
    let mut connection = nibux_tls::connect(hub, CONNECT, tls).map_err(|e| unreached(e.to_string()))?;
    let _ = connection.set_read_timeout(Some(WAIT));
    let _ = connection.set_write_timeout(Some(WAIT));
    let text = body.map(Value::to_string).unwrap_or_default();
    let mut head = format!("{method} {}{path} HTTP/1.1\r\nHost: {}\r\nAccept: application/json\r\nConnection: close\r\n\
                            User-Agent: nibux/{}\r\n", hub.path.trim_end_matches('/'), hub.authority(), crate::index::version());
    if body.is_some() {
        head.push_str(&format!("Content-Type: application/json\r\nContent-Length: {}\r\n", text.len()));
    }
    if let Some(token) = bearer {
        head.push_str(&format!("Authorization: Bearer {}\r\n", token.secret()));
    }
    head.push_str("\r\n");
    send(&mut connection, head.as_bytes(), text.as_bytes()).map_err(|e| unreached(said(&e, "while the request was sent")))?;
    let mut reader = BufReader::new(connection);
    let (status, chunked, length) = read_head(&mut reader).map_err(|e| unreached(said(&e, "before its answer")))?;
    let bytes = read_body(&mut reader, chunked, length).map_err(|e| match e.kind() {
        ErrorKind::FileTooLarge => HubError::Protocol(format!("the hub's answer is larger than {} MiB", MOST_BODY >> 20)),
        _ => unreached(said(&e, "while its answer was read")),
    })?;
    Ok(Answer { status, text: String::from_utf8_lossy(&bytes).into_owned() })
}

fn send(connection: &mut Connection, head: &[u8], body: &[u8]) -> std::io::Result<()> {
    connection.write_all(head)?;
    connection.write_all(body)?;
    connection.flush()
}

/// An I/O error in words: a wait that ran out says when.
fn said(error: &std::io::Error, when: &str) -> String {
    match error.kind() {
        ErrorKind::WouldBlock | ErrorKind::TimedOut => format!("no answer within {} s {when}", WAIT.as_secs()),
        _ => format!("{error} ({when})"),
    }
}

/// One line of the head, within its bound.
fn line(reader: &mut impl BufRead) -> std::io::Result<String> {
    let mut bytes = Vec::new();
    reader.take(MOST_LINE).read_until(b'\n', &mut bytes)?;
    if bytes.len() as u64 >= MOST_LINE && bytes.last() != Some(&b'\n') {
        return Err(std::io::Error::new(ErrorKind::InvalidData, "a line of the hub's answer is too long"));
    }
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

/// (status, whether the body is chunked, its declared length).
fn read_head(reader: &mut impl BufRead) -> std::io::Result<(u16, bool, Option<usize>)> {
    let first = line(reader)?;
    let status = first.split_whitespace().nth(1).and_then(|s| s.parse::<u16>().ok())
        .ok_or_else(|| std::io::Error::new(ErrorKind::InvalidData, format!("not an HTTP status line: {:?}", crate::plain(&first))))?;
    let (mut chunked, mut length) = (false, None);
    loop {
        let header = line(reader)?;
        if header.trim().is_empty() {
            return Ok((status, chunked, length));
        }
        let lower = header.to_ascii_lowercase();
        if let Some(value) = lower.strip_prefix("transfer-encoding:") {
            chunked = value.contains("chunked");
        } else if let Some(value) = lower.strip_prefix("content-length:") {
            length = value.trim().parse().ok();
        }
    }
}

fn too_large() -> std::io::Error {
    std::io::Error::new(ErrorKind::FileTooLarge, "the hub's answer is too large")
}

/// A whole body (chunked, of a declared length, or to the end of the connection), at most `MOST_BODY` bytes.
fn read_body(reader: &mut impl BufRead, chunked: bool, length: Option<usize>) -> std::io::Result<Vec<u8>> {
    let mut body = Vec::new();
    if !chunked {
        if length.is_some_and(|n| n > MOST_BODY) {
            return Err(too_large());
        }
        reader.take(length.unwrap_or(MOST_BODY + 1) as u64).read_to_end(&mut body)?;
        return if body.len() > MOST_BODY { Err(too_large()) } else { Ok(body) };
    }
    loop {
        let size_line = line(reader)?;
        if size_line.is_empty() {
            return Ok(body);                                       // the connection ended
        }
        let size = usize::from_str_radix(size_line.trim().split(';').next().unwrap_or(""), 16)
            .map_err(|_| std::io::Error::new(ErrorKind::InvalidData, "not a chunk size"))?;
        if size == 0 {
            return Ok(body);
        }
        if body.len() + size > MOST_BODY {
            return Err(too_large());
        }
        let mut chunk = vec![0u8; size + 2];                          // the chunk and its CR LF
        reader.read_exact(&mut chunk)?;
        body.extend_from_slice(&chunk[..size]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_chunked_body_is_read_whole_and_a_body_over_the_bound_is_refused() {
        let mut chunked = BufReader::new(&b"4\r\nnbx \r\n4\r\ncode\r\n0\r\n\r\n"[..]);
        assert_eq!(read_body(&mut chunked, true, None).unwrap(), b"nbx code");
        let big = vec![b'x'; MOST_BODY + 10];
        let e = read_body(&mut BufReader::new(&big[..]), false, None).unwrap_err();
        assert_eq!(e.kind(), ErrorKind::FileTooLarge);
        let e = read_body(&mut BufReader::new(&b""[..]), false, Some(MOST_BODY + 1)).unwrap_err();
        assert_eq!(e.kind(), ErrorKind::FileTooLarge, "said by its head: never read");
    }

    #[test]
    fn the_hub_is_named_as_the_person_writes_it_its_default_port_left_out() {
        for (url, name) in [("https://neurobrix.org", "https://neurobrix.org"), ("https://neurobrix.org:443/", "https://neurobrix.org"),
                            ("http://127.0.0.1:8080", "http://127.0.0.1:8080"), ("https://hub.example:8443/nbx", "https://hub.example:8443/nbx"),
                            ("http://[::1]", "http://[::1]")] {
            assert_eq!(name_of(&Address::parse(url).unwrap()), name, "{url}");
        }
    }

    #[test]
    fn a_head_line_over_its_bound_is_refused() {
        let long = format!("HTTP/1.1 200 OK\r\nX: {}\r\n\r\n", "a".repeat(MOST_LINE as usize));
        assert!(read_head(&mut BufReader::new(long.as_bytes())).is_err());
        let ok = "HTTP/1.1 401 Unauthorized\r\nContent-Length: 2\r\n\r\n{}";
        assert_eq!(read_head(&mut BufReader::new(ok.as_bytes())).unwrap(), (401, false, Some(2)));
    }
}
