//! The transport over HTTP/1.1, plain or over TLS (`nibux-tls`): one POST, the answer read as it arrives.
use crate::stream::Assembly;
use crate::{wire, ApiError, Cancel, Completion, Delta, Request, Timeouts, Transport};
use nibux_tls::{Address, Connection, Tls, TlsError};
use std::io::{BufRead, BufReader, ErrorKind, Read, Write};

pub struct HttpTransport {
    address: Address,
    /// The path prefix of the API (`/v1`), without a trailing slash.
    prefix: String,
    api_key: Option<String>,
    timeouts: Timeouts,
    tls: Tls,
}

/// The key is never printed.
impl std::fmt::Debug for HttpTransport {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "HttpTransport({}{}, key {})", self.address.origin(), self.prefix,
               if self.api_key.is_some() { "set" } else { "none" })
    }
}

impl HttpTransport {
    /// `base_url`: `http://host:port/v1` or `https://host/v1`. The key comes from a file read by the caller, never
    /// from the arguments. An `https://` server is checked against the system's anchors until `with_tls` says more.
    pub fn new(base_url: &str, api_key: Option<String>, timeouts: Timeouts) -> Result<HttpTransport, ApiError> {
        let address = Address::parse(base_url).map_err(|e| ApiError::Address(format!(
            "this build speaks to a server at http://host:port/v1 or https://host/v1; {e}")))?;
        let prefix = address.path.trim_end_matches('/').to_string();
        Ok(HttpTransport { address, prefix, api_key, timeouts, tls: Tls::default() })
    }

    /// The trust anchors of an `https://` server (the session's `--tls-roots`, `--ca-file`, `SSL_CERT_FILE`).
    pub fn with_tls(mut self, tls: Tls) -> HttpTransport {
        self.tls = tls;
        self
    }

    fn connect(&self) -> Result<Connection, ApiError> {
        nibux_tls::connect(&self.address, self.timeouts.connect, &self.tls).map_err(|e| match e {
            TlsError::Address(why) => ApiError::Address(why),
            other => ApiError::Connect(other.to_string()),
        })
    }

    fn send(&self, connection: &mut Connection, body: &[u8], accept_slow: bool) -> std::io::Result<()> {
        let mut head = format!("POST {}/chat/completions HTTP/1.1\r\nHost: {}\r\nContent-Type: application/json\r\n\
                                Accept: text/event-stream\r\nConnection: close\r\nContent-Length: {}\r\n",
                               self.prefix, self.address.authority(), body.len());
        if let Some(key) = &self.api_key {
            head.push_str(&format!("Authorization: Bearer {key}\r\n"));
        }
        if accept_slow {
            head.push_str("X-NeuroBrix-Accept-Slow: 1\r\n");
        }
        head.push_str("\r\n");
        connection.write_all(head.as_bytes())?;
        connection.write_all(body)?;
        connection.flush()
    }
}

impl HttpTransport {
    /// Who the server says serves `model`: the `owned_by` of its entry in `/v1/models` (`vllm`, `llamacpp`,
    /// `neurobrix`…); `None` when the list names nobody.
    pub fn owned_by(&self, model: &str) -> Result<Option<String>, ApiError> {
        Ok(self.model_entry(model)?.and_then(|e| e["owned_by"].as_str().map(str::to_string)))
    }

    /// The entry of `model` in the server's `/v1/models`; a name the list does not hold takes the list's only entry (a
    /// server of one model, named otherwise), never another model's: `None` then. The wait is the connect's.
    pub fn model_entry(&self, model: &str) -> Result<Option<serde_json::Value>, ApiError> {
        let body = self.get("models")?;
        let list: serde_json::Value = serde_json::from_slice(&body).map_err(|e| ApiError::Protocol(format!("/models is not JSON: {e}")))?;
        let entries = list["data"].as_array().cloned().unwrap_or_default();
        let only = if entries.len() == 1 { entries.first() } else { None };
        Ok(entries.iter().find(|e| e["id"] == model).or(only).cloned())
    }

    /// One GET under the API's prefix: the body of a 200, the server's refusal otherwise.
    fn get(&self, path: &str) -> Result<Vec<u8>, ApiError> {
        let mut connection = self.connect()?;
        let _ = connection.set_write_timeout(Some(self.timeouts.connect));
        let _ = connection.set_read_timeout(Some(self.timeouts.connect));
        let mut head = format!("GET {}/{path} HTTP/1.1\r\nHost: {}\r\nAccept: application/json\r\nConnection: close\r\n",
                               self.prefix, self.address.authority());
        if let Some(key) = &self.api_key {
            head.push_str(&format!("Authorization: Bearer {key}\r\n"));
        }
        head.push_str("\r\n");
        connection.write_all(head.as_bytes()).and_then(|()| connection.flush()).map_err(|e| waited(e, "while the request was sent"))?;
        let mut reader = BufReader::new(&mut connection);
        let (status, chunked, length) = read_head(&mut reader).map_err(|e| waited(e, "before the first byte of the answer"))?;
        let body = read_body(&mut reader, chunked, length).map_err(|e| waited(e, "while the answer was read"))?;
        if status != 200 {
            return Err(wire::refusal(status, &body));
        }
        Ok(body)
    }
}

/// A whole body: chunked, of a declared length, or to the end of the connection.
fn read_body(reader: &mut impl BufRead, chunked: bool, length: Option<usize>) -> std::io::Result<Vec<u8>> {
    let mut body = Vec::new();
    if !chunked {
        match length {
            Some(n) => reader.take(n as u64).read_to_end(&mut body)?,
            None => reader.read_to_end(&mut body)?,
        };
        return Ok(body);
    }
    loop {
        let mut size_line = String::new();
        reader.read_line(&mut size_line)?;
        let size = usize::from_str_radix(size_line.trim().split(';').next().unwrap_or(""), 16)
            .map_err(|_| std::io::Error::new(ErrorKind::InvalidData, format!("not a chunk size: {size_line:?}")))?;
        if size == 0 {
            return Ok(body);
        }
        let mut chunk = vec![0u8; size + 2];
        reader.read_exact(&mut chunk)?;
        body.extend_from_slice(&chunk[..size]);
    }
}

impl Transport for HttpTransport {
    fn complete(&self, request: &Request, on_delta: &mut dyn FnMut(&Delta), cancel: &Cancel) -> Result<Completion, ApiError> {
        if cancel.is_cancelled() {
            return Err(ApiError::Cancelled);
        }
        let mut connection = self.connect()?;
        if !cancel.watch(connection.socket()) {
            return Err(ApiError::Cancelled);
        }
        let answer = self.exchange(&mut connection, request, on_delta);
        cancel.forget();
        match answer {
            Err(_) if cancel.is_cancelled() => Err(ApiError::Cancelled),   // the read broke because it was told to
            other => other,
        }
    }
}

impl HttpTransport {
    fn exchange(&self, connection: &mut Connection, request: &Request, on_delta: &mut dyn FnMut(&Delta)) -> Result<Completion, ApiError> {
        // the bounds are set on the connection's own handle: on Windows a second handle's would not bound its reads
        let _ = connection.set_write_timeout(Some(self.timeouts.first_byte));   // a server that stops reading
        self.send(connection, &wire::body(request), request.accept_slow).map_err(|e| waited(e, "while the request was sent"))?;
        let _ = connection.set_read_timeout(Some(self.timeouts.first_byte));
        let mut reader = BufReader::new(connection);
        let (status, chunked, length) = read_head(&mut reader).map_err(|e| waited(e, "before the first byte of the answer"))?;
        let _ = reader.get_ref().set_read_timeout(Some(self.timeouts.between_bytes));
        if status != 200 {
            let mut body = Vec::new();
            let _ = match length {
                Some(n) => reader.by_ref().take(n as u64).read_to_end(&mut body),
                None => reader.read_to_end(&mut body),
            };
            return Err(wire::refusal(status, &body));
        }
        let mut assembly = Assembly::default();
        let read = if chunked { read_chunked(&mut reader, &mut assembly, on_delta) } else { read_plain(&mut reader, &mut assembly, on_delta) };
        read.map_err(|e| waited(e, "between two parts of the answer"))??;
        assembly.finish(on_delta)
    }
}

/// An I/O error as the API's: a wait that ran out says which; anything else is the connection.
fn waited(error: std::io::Error, which: &str) -> ApiError {
    match error.kind() {
        ErrorKind::WouldBlock | ErrorKind::TimedOut => ApiError::Timeout(which.to_string()),
        _ => ApiError::Connect(error.to_string()),
    }
}

/// (status, whether the body is chunked, its declared length).
fn read_head(reader: &mut impl BufRead) -> std::io::Result<(u16, bool, Option<usize>)> {
    let mut line = String::new();
    reader.read_line(&mut line)?;
    let status = line.split_whitespace().nth(1).and_then(|s| s.parse::<u16>().ok())
        .ok_or_else(|| std::io::Error::new(ErrorKind::InvalidData, format!("not an HTTP status line: {line:?}")))?;
    let (mut chunked, mut length) = (false, None);
    loop {
        line.clear();
        if reader.read_line(&mut line)? == 0 || line == "\r\n" || line == "\n" {
            return Ok((status, chunked, length));
        }
        let lower = line.to_ascii_lowercase();
        if let Some(value) = lower.strip_prefix("transfer-encoding:") {
            chunked = value.contains("chunked");
        } else if let Some(value) = lower.strip_prefix("content-length:") {
            length = value.trim().parse().ok();
        }
    }
}

type Fed = Result<(), ApiError>;

/// A body that runs to the end of the connection, or to the answer's end marker: what the connection does after
/// `data: [DONE]` (held open, or reset as it closes, as Windows does with bytes left unread) is not waited for.
fn read_plain(reader: &mut impl BufRead, assembly: &mut Assembly, on_delta: &mut dyn FnMut(&Delta)) -> std::io::Result<Fed> {
    let mut buffer = [0u8; 8192];
    while !assembly.ended() {
        let n = reader.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        if let Err(e) = assembly.feed(&buffer[..n], on_delta) {
            return Ok(Err(e));
        }
    }
    Ok(Ok(()))
}

/// A chunked body: each chunk's size in hexadecimal on its own line, a zero-size chunk at the end (or the answer's
/// end marker, as above).
fn read_chunked(reader: &mut impl BufRead, assembly: &mut Assembly, on_delta: &mut dyn FnMut(&Delta)) -> std::io::Result<Fed> {
    while !assembly.ended() {
        let mut size_line = String::new();
        if reader.read_line(&mut size_line)? == 0 {
            return Ok(Ok(()));
        }
        let size = usize::from_str_radix(size_line.trim().split(';').next().unwrap_or(""), 16)
            .map_err(|_| std::io::Error::new(ErrorKind::InvalidData, format!("not a chunk size: {size_line:?}")))?;
        if size == 0 {
            return Ok(Ok(()));
        }
        let mut chunk = vec![0u8; size + 2];                          // the chunk and its trailing CR LF
        reader.read_exact(&mut chunk)?;
        if let Err(e) = assembly.feed(&chunk[..size], on_delta) {
            return Ok(Err(e));
        }
    }
    Ok(Ok(()))
}
