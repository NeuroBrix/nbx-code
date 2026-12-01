//! One connection: TCP within the wait, then for `https://` the TLS handshake, finished before it is given.
use crate::{refused, Address, Scheme, Tls, TlsError};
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
    /// The socket under the stream: its read and write timeouts are the connection's; a shutdown ends it.
    pub fn socket(&self) -> &TcpStream {
        &self.socket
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

/// Reach `address` within `wait` (the TCP connection, then the handshake, each bounded by it). The socket's read
/// and write timeouts are left at `wait`: the caller sets its own.
pub fn connect(address: &Address, wait: Duration, tls: &Tls) -> Result<Connection, TlsError> {
    connect_at(address, resolve(address)?, wait, tls)
}

/// The address `address`'s host resolves to (the first one): what a caller judges before `connect_at`.
pub fn resolve(address: &Address) -> Result<SocketAddr, TlsError> {
    (address.host.as_str(), address.port).to_socket_addrs()
        .map_err(|e| TlsError::Connect(format!("{}: {e}", address.authority())))?.next()
        .ok_or_else(|| TlsError::Connect(format!("{} resolves to no address", address.host)))
}

/// `connect` to the address already resolved, `at`: the one judged is the one reached. The certificate is still
/// checked against `address`'s host.
pub fn connect_at(address: &Address, at: SocketAddr, wait: Duration, tls: &Tls) -> Result<Connection, TlsError> {
    let socket = TcpStream::connect_timeout(&at, wait).map_err(|e| TlsError::Connect(format!("{}: {e}", address.authority())))?;
    let _ = socket.set_nodelay(true);
    let _ = socket.set_read_timeout(Some(wait));
    let _ = socket.set_write_timeout(Some(wait));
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
