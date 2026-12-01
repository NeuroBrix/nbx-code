//! One connection: TCP within the wait (to the server, or to its proxy and a tunnel through it), then for `https://`
//! the TLS handshake, finished before it is given.
use crate::{refused, tunnel, Address, Scheme, Tls, TlsError};
use rustls::pki_types::ServerName;
use rustls::{ClientConnection, StreamOwned};
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream, ToSocketAddrs};
use std::time::Duration;

/// A connection to a server: plain or TLS, read and written the same way.
pub struct Connection {
    inner: Inner,
    /// The same socket as the stream's (a second handle): timeouts and a cancel act on it.
    socket: TcpStream,
}

enum Inner {
    Plain(TcpStream),
    Tls(Box<StreamOwned<ClientConnection, TcpStream>>),
}

impl Connection {
    /// A second handle on the socket under the stream: a shutdown through it ends the connection (a cancel holds it).
    /// Its timeouts are its own on Windows, where each handle keeps its own: `set_read_timeout` and
    /// `set_write_timeout` bound the connection's reads and writes.
    pub fn socket(&self) -> &TcpStream {
        &self.socket
    }

    /// The bound of each read of the connection, set on the very handle the stream reads through.
    pub fn set_read_timeout(&self, wait: Option<Duration>) -> std::io::Result<()> {
        self.stream().set_read_timeout(wait)
    }

    /// The bound of each write of the connection, set on the very handle the stream writes through.
    pub fn set_write_timeout(&self, wait: Option<Duration>) -> std::io::Result<()> {
        self.stream().set_write_timeout(wait)
    }

    fn stream(&self) -> &TcpStream {
        match &self.inner {
            Inner::Plain(stream) => stream,
            Inner::Tls(stream) => stream.get_ref(),
        }
    }

    pub fn is_tls(&self) -> bool {
        matches!(self.inner, Inner::Tls(_))
    }
}

impl std::fmt::Debug for Connection {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Connection({}, {:?})", if self.is_tls() { "tls" } else { "plain" }, self.socket.peer_addr().ok())
    }
}

impl Read for Connection {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        match &mut self.inner {
            Inner::Plain(stream) => stream.read(buffer),
            Inner::Tls(stream) => stream.read(buffer),
        }
    }
}

impl Write for Connection {
    fn write(&mut self, buffer: &[u8]) -> std::io::Result<usize> {
        match &mut self.inner {
            Inner::Plain(stream) => stream.write(buffer),
            Inner::Tls(stream) => stream.write(buffer),
        }
    }

    fn flush(&mut self) -> std::io::Result<()> {
        match &mut self.inner {
            Inner::Plain(stream) => stream.flush(),
            Inner::Tls(stream) => stream.flush(),
        }
    }
}

/// Reach `address` within `wait` (the TCP connection, then the handshake, each bounded by it): directly, or through
/// the proxy `tls` names for it (a CONNECT tunnel, then TLS inside it for `https://`). The socket's read and write
/// timeouts are left at `wait`: the caller sets its own.
pub fn connect(address: &Address, wait: Duration, tls: &Tls) -> Result<Connection, TlsError> {
    match tls.proxy_for(address) {
        Some(proxy) => {
            let mut socket = tcp_any(&proxy.address(), &resolve(&proxy.address())?, wait)?;
            tunnel::open(&mut socket, proxy, address)?;
            over(socket, address, tls)
        }
        None => connect_any(address, &resolve(address)?, wait, tls),
    }
}

/// Every address `address`'s host resolves to, in the system's order: what a caller judges before `connect_any`.
pub fn resolve(address: &Address) -> Result<Vec<SocketAddr>, TlsError> {
    let all: Vec<SocketAddr> = (address.host.as_str(), address.port).to_socket_addrs()
        .map_err(|e| TlsError::Connect(format!("{}: {e}", address.authority())))?.collect();
    if all.is_empty() {
        return Err(TlsError::Connect(format!("{} resolves to no address", address.host)));
    }
    Ok(all)
}

/// `connect` DIRECTLY (never through a proxy) to addresses already resolved (and judged), tried in order as curl does:
/// a name's first address may refuse (`localhost` is `::1` first on many systems while a server listens on
/// `127.0.0.1`). The first that accepts the TCP connection is the one reached; its handshake is final (a certificate
/// refused is about the host, not the address).
pub fn connect_any(address: &Address, ats: &[SocketAddr], wait: Duration, tls: &Tls) -> Result<Connection, TlsError> {
    over(tcp_any(address, ats, wait)?, address, tls)
}

/// `connect` directly to the one address `at`: the one judged is the one reached. The certificate is still checked
/// against `address`'s host.
pub fn connect_at(address: &Address, at: SocketAddr, wait: Duration, tls: &Tls) -> Result<Connection, TlsError> {
    connect_any(address, &[at], wait, tls)
}

/// The TCP connection to the first of `ats` that accepts (`address` names them in a refusal); every one refused:
/// the last refusal.
fn tcp_any(address: &Address, ats: &[SocketAddr], wait: Duration) -> Result<TcpStream, TlsError> {
    let mut last = TlsError::Connect(format!("{} resolves to no address", address.host));
    for at in ats {
        match tcp(address, *at, wait) {
            Ok(socket) => return Ok(socket),
            Err(e) => last = e,
        }
    }
    Err(last)
}

/// The TCP connection to `at` (`address` names it in a refusal), its timeouts at `wait`.
fn tcp(address: &Address, at: SocketAddr, wait: Duration) -> Result<TcpStream, TlsError> {
    let socket = TcpStream::connect_timeout(&at, wait).map_err(|e| TlsError::Connect(format!("{}: {e}", address.authority())))?;
    let _ = socket.set_nodelay(true);
    let _ = socket.set_read_timeout(Some(wait));
    let _ = socket.set_write_timeout(Some(wait));
    Ok(socket)
}

/// The connection over a TCP socket just opened (directly, or a tunnel through a proxy): plain, or after the handshake.
fn over(socket: TcpStream, address: &Address, tls: &Tls) -> Result<Connection, TlsError> {
    let handle = socket.try_clone().map_err(|e| TlsError::Connect(format!("{}: {e}", address.authority())))?;
    let inner = match address.scheme {
        Scheme::Http => Inner::Plain(socket),
        Scheme::Https => Inner::Tls(Box::new(handshake(socket, address, tls)?)),
    };
    Ok(Connection { inner, socket: handle })
}

/// The handshake, to its end: the certificate is checked here (chain, dates, the host's name), refused by name.
fn handshake(mut socket: TcpStream, address: &Address, tls: &Tls) -> Result<StreamOwned<ClientConnection, TcpStream>, TlsError> {
    let name = ServerName::try_from(address.host.clone())
        .map_err(|e| TlsError::Address(format!("{}: not a host name TLS can check ({e})", address.host)))?;
    let mut client = ClientConnection::new(tls.config()?, name)
        .map_err(|e| TlsError::Handshake { host: address.authority(), why: e.to_string() })?;
    while client.is_handshaking() {
        client.complete_io(&mut socket).map_err(|e| refused::handshake(e, &address.authority()))?;
    }
    Ok(StreamOwned::new(client, socket))
}
