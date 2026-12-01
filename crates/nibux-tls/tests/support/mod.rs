//! What the tests of an `https://` client share (this brick's, nibux-api's, nibux-mcp's and the binary's, each
//! through `#[path]`): a test CA and certificates made at test time with rcgen — a valid one for `localhost`, an
//! EXPIRED one (its dates in the past, really expired), one for another host, one signed by a CA nobody trusts —
//! and a local https server (rustls's server side) answering each connection with a handler.
#![allow(dead_code)]                                                    // each test file uses part of it
use rcgen::{BasicConstraints, Certificate, CertificateParams, IsCa, KeyPair};
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
use rustls::{ServerConfig, ServerConnection, StreamOwned};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::thread;

/// The MCP methods a server was sent, in order.
pub type Seen = Arc<Mutex<Vec<String>>>;

/// The server's side of one connection.
pub type Served = StreamOwned<ServerConnection, TcpStream>;

/// A certificate and its key, as a server presents them.
pub struct Leaf {
    chain: Vec<CertificateDer<'static>>,
    key: Vec<u8>,
}

/// A test CA: its certificate written to `ca_file`, what a client is told to trust with `--ca-file`.
pub struct Pki {
    ca: Certificate,
    ca_key: KeyPair,
    pub ca_file: PathBuf,
}

fn ca(name: &str) -> (Certificate, KeyPair) {
    let key = KeyPair::generate().unwrap();
    let mut params = CertificateParams::new(Vec::<String>::new()).unwrap();
    params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
    params.distinguished_name.push(rcgen::DnType::CommonName, name);
    (params.self_signed(&key).unwrap(), key)
}

impl Pki {
    /// A new CA; `tag` names its folder under the system's temporary directory.
    pub fn new(tag: &str) -> Pki {
        let (ca, ca_key) = ca(&format!("nibux test CA {tag}"));
        let dir = std::env::temp_dir().join(format!("nibux-tls-{tag}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let ca_file = dir.join("ca.pem");
        std::fs::write(&ca_file, ca.pem()).unwrap();
        Pki { ca, ca_key, ca_file }
    }

    /// A server certificate for `names`, signed by this CA, valid today.
    pub fn leaf(&self, names: &[&str]) -> Leaf {
        self.signed(names, false)
    }

    /// A server certificate for `names` whose validity ended on 2021-01-01: really expired.
    pub fn expired(&self, names: &[&str]) -> Leaf {
        self.signed(names, true)
    }

    fn signed(&self, names: &[&str], expired: bool) -> Leaf {
        let key = KeyPair::generate().unwrap();
        let mut params = CertificateParams::new(names.iter().map(|n| n.to_string()).collect::<Vec<_>>()).unwrap();
        if expired {
            params.not_before = rcgen::date_time_ymd(2020, 1, 1);
            params.not_after = rcgen::date_time_ymd(2021, 1, 1);
        }
        let cert = params.signed_by(&key, &self.ca, &self.ca_key).unwrap();
        Leaf { chain: vec![cert.der().clone(), self.ca.der().clone()], key: key.serialize_der() }
    }
}

/// A certificate for `names` signed by a CA of its own, trusted by nobody: its issuer is unknown.
pub fn stranger(names: &[&str]) -> Leaf {
    Pki::new("stranger").leaf(names)
}

fn config(leaf: &Leaf, versions: &[&'static rustls::SupportedProtocolVersion]) -> Arc<ServerConfig> {
    let key = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(leaf.key.clone()));
    let config = ServerConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider()))
        .with_protocol_versions(versions).unwrap()
        .with_no_client_auth().with_single_cert(leaf.chain.clone(), key).unwrap();
    Arc::new(config)
}

/// An https server on 127.0.0.1 presenting `leaf`: each connection whose handshake ends is given to `handle`, then
/// closed cleanly (`close_notify`); a handshake the client refuses ends that connection. Gives the port.
pub fn serve(leaf: &Leaf, handle: impl Fn(&mut Served) + Send + Sync + 'static) -> u16 {
    serve_versions(leaf, rustls::ALL_VERSIONS, handle)
}

/// The same, speaking only `versions` (TLS 1.2 alone, to see the client accept its minimum).
pub fn serve_versions(leaf: &Leaf, versions: &[&'static rustls::SupportedProtocolVersion],
                      handle: impl Fn(&mut Served) + Send + Sync + 'static) -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let (config, handle) = (config(leaf, versions), Arc::new(handle));
    thread::spawn(move || {
        for socket in listener.incoming().flatten() {
            let (config, handle) = (config.clone(), handle.clone());
            thread::spawn(move || one(socket, config, &*handle));
        }
    });
    port
}

fn one(mut socket: TcpStream, config: Arc<ServerConfig>, handle: &(dyn Fn(&mut Served) + Send + Sync)) {
    let _ = socket.set_read_timeout(Some(std::time::Duration::from_secs(10)));
    let mut connection = ServerConnection::new(config).unwrap();
    while connection.is_handshaking() {
        if connection.complete_io(&mut socket).is_err() {
            return;                                                     // the client refused the certificate
        }
    }
    let mut served = StreamOwned::new(connection, socket);
    handle(&mut served);
    served.conn.send_close_notify();
    let _ = served.flush();
}

/// One HTTP request read off `stream`: its head (without the blank line) and its body.
pub fn read_request(stream: &mut impl Read) -> (String, Vec<u8>) {
    let mut reader = BufReader::new(stream);
    let (mut head, mut length) = (String::new(), 0usize);
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" {
            break;
        }
        if let Some(v) = line.to_ascii_lowercase().strip_prefix("content-length:") {
            length = v.trim().parse().unwrap_or(0);
        }
        head.push_str(&line);
    }
    let mut body = vec![0u8; length];
    let _ = reader.read_exact(&mut body);
    (head, body)
}

/// An MCP server's answers over one connection each: `initialize`, the notification (202), one tool `echo` whose
/// call answers `https echo: <text>`. Keeps the methods it was sent, in order.
pub fn mcp_echo(seen: Arc<Mutex<Vec<String>>>) -> impl Fn(&mut Served) + Send + Sync + 'static {
    move |served: &mut Served| mcp_answer(served, &seen)
}

/// One MCP message read off `stream` and answered (see `mcp_echo`), over TLS or not.
pub fn mcp_answer(stream: &mut (impl Read + Write), seen: &Mutex<Vec<String>>) {
    let (_, body) = read_request(stream);
    let request: serde_json::Value = serde_json::from_slice(&body).unwrap_or_default();
    let method = request["method"].as_str().unwrap_or("").to_string();
    seen.lock().unwrap().push(method.clone());
    let result = match method.as_str() {
        "initialize" => serde_json::json!({"protocolVersion": "2025-06-18", "capabilities": {"tools": {}}, "serverInfo": {"name": "tls"}}),
        "tools/list" => serde_json::json!({"tools": [{"name": "echo", "description": "Echo over https.", "inputSchema": {"type": "object"}}]}),
        "tools/call" => {
            let text = request["params"]["arguments"]["text"].as_str().unwrap_or("").to_string();
            serde_json::json!({"content": [{"type": "text", "text": format!("https echo: {text}")}]})
        }
        _ => {
            let _ = write!(stream, "HTTP/1.1 202 Accepted\r\nContent-Length: 0\r\n\r\n");
            return;
        }
    };
    let body = serde_json::json!({"jsonrpc": "2.0", "id": request["id"], "result": result}).to_string();
    let _ = write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}", body.len());
}

/// A plain HTTP MCP server (`mcp_answer`) listening on `ip`; gives its port.
pub fn serve_mcp_plain(ip: std::net::IpAddr, seen: Arc<Mutex<Vec<String>>>) -> u16 {
    let listener = TcpListener::bind((ip, 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    thread::spawn(move || {
        for mut socket in listener.incoming().flatten() {
            mcp_answer(&mut socket, &seen);
        }
    });
    port
}

/// An address of this machine that is not a loopback one (the interface of its default route), when it has one: what
/// a remote host looks like to a client, without leaving the machine.
pub fn non_loopback_ip() -> Option<std::net::IpAddr> {
    let probe = std::net::UdpSocket::bind("0.0.0.0:0").ok()?;
    probe.connect("192.0.2.1:9").ok()?;                                 // no packet is sent: only the route is chosen
    let ip = probe.local_addr().ok()?.ip();
    (!ip.is_loopback() && !ip.is_unspecified() && TcpListener::bind((ip, 0)).is_ok()).then_some(ip)
}

/// What a test proxy was asked: each request's head, in order.
pub type Asked = Arc<Mutex<Vec<String>>>;

/// A tiny HTTP CONNECT proxy on 127.0.0.1: each request's head is kept; a `CONNECT host:port` is tunnelled to
/// host:port when the host is an address, else to 127.0.0.1:port (it stands for the proxy's own name resolution), or
/// answered `refuse` (`"403 Forbidden"`) when given. Gives its port and what it was asked.
pub fn connect_proxy(refuse: Option<&'static str>) -> (u16, Asked) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let asked: Asked = Arc::default();
    let kept = asked.clone();
    thread::spawn(move || {
        for client in listener.incoming().flatten() {
            let kept = kept.clone();
            thread::spawn(move || tunnel(client, &kept, refuse));
        }
    });
    (port, asked)
}

fn tunnel(mut client: TcpStream, asked: &Mutex<Vec<String>>, refuse: Option<&str>) {
    let head = proxy_head(&mut client);
    asked.lock().unwrap().push(head.clone());
    if let Some(status) = refuse {
        let _ = write!(client, "HTTP/1.1 {status}\r\nContent-Length: 0\r\n\r\n");
        return;
    }
    let target = head.split_whitespace().nth(1).unwrap_or("");
    let (host, port) = target.rsplit_once(':').unwrap_or((target, "0"));
    let ip = host.trim_matches(['[', ']']).parse().unwrap_or(std::net::IpAddr::from([127, 0, 0, 1]));
    let Ok(upstream) = TcpStream::connect((ip, port.parse().unwrap_or(0))) else {
        let _ = write!(client, "HTTP/1.1 502 Bad Gateway\r\n\r\n");
        return;
    };
    let _ = write!(client, "HTTP/1.1 200 Connection established\r\n\r\n");
    let (mut up_read, mut client_write) = (upstream.try_clone().unwrap(), client.try_clone().unwrap());
    thread::spawn(move || {
        let _ = std::io::copy(&mut up_read, &mut client_write);
        let _ = client_write.shutdown(std::net::Shutdown::Write);
    });
    let mut up_write = upstream;
    let _ = std::io::copy(&mut client, &mut up_write);
    let _ = up_write.shutdown(std::net::Shutdown::Write);
}

/// A request's head read byte by byte (nothing after it is taken from the stream).
fn proxy_head(stream: &mut TcpStream) -> String {
    let mut head = Vec::new();
    let mut byte = [0u8; 1];
    while !head.ends_with(b"\r\n\r\n") && stream.read(&mut byte).unwrap_or(0) == 1 {
        head.push(byte[0]);
    }
    String::from_utf8_lossy(&head).into_owned()
}

/// Whether `said` gives the refusal's reason as `words` (nibux's own, from a typed reason) or — on macOS and Windows,
/// where the system's own verifier checks a certificate against the system's store — as that verifier's own text,
/// which nibux says as such ("the system's verifier refused it: …"). The refusal, the host and nothing sent are checked
/// by each test on every system.
pub fn refused_for(said: &str, words: &str) -> bool {
    said.contains(words) || (cfg!(any(target_os = "macos", windows)) && said.contains("the system's verifier refused it: "))
}

/// Whether the names a certificate presents can be in a refusal: the system's verifier on macOS and Windows does not
/// give them.
pub const NAMES_GIVEN: bool = !cfg!(any(target_os = "macos", windows));
