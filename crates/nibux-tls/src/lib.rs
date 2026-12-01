//! One connection to a server, plain or over TLS: what the model's client and the MCP client both open.
//!
//! CONTRACT (brick 16 of NBX Code; it EXECUTES one connection — what is said over it is the caller's).
//! - Takes: an `Address` (`http://` or `https://`, host, port, path), a bound on the wait, and a `Tls` (the trust
//!   anchors: the system's store, or the bundled Mozilla set when asked, plus the person's `--ca-file` and
//!   `SSL_CERT_FILE`, which ADD anchors and never remove one).
//! - Gives: `connect(address, wait, tls) -> Connection`, a `Read + Write` with its socket at hand (`socket()`: the
//!   caller's read and write timeouts, and a cancel that closes it from another thread). An `https://` connection
//!   has finished its handshake when it is given: a refused certificate is never a later read error.
//!   `resolve(address)` then `connect_at(address, at, …)`: the address a caller judged is the one reached.
//! - Proxies: `Tls::with_proxies(Proxies)` (the person's `HTTPS_PROXY` / `HTTP_PROXY` / `NO_PROXY`, or one proxy for
//!   both schemes); `connect` then reaches a proxied address through a CONNECT tunnel (TLS inside it for `https://`),
//!   this machine never proxied; `connect_at` is always direct. A proxy's credentials go to it as
//!   `Proxy-Authorization` and are never shown (`Proxy::authority` is `host:port`).
//! - TLS: rustls with the `ring` provider, TLS 1.2 at least, the host's name always checked against the certificate.
//!   There is no way to turn the verification off: no option, no variable, no setting.
//! - Refuses by name: an address that is not `http://` or `https://`; a host that resolves to nothing or cannot be
//!   reached in time; a certificate refused (expired, not valid yet, not for this host, an issuer not trusted,
//!   revoked, a bad signature, ... — said with the server's host); a `--ca-file` that cannot be read or holds no
//!   certificate; a system with no trust anchor at all (and what to pass instead).

mod address;
mod connect;
mod proxy;
mod refused;
mod trust;
mod tunnel;

pub use address::{Address, Scheme};
pub use connect::{connect, connect_any, connect_at, resolve, Connection};
pub use proxy::{entries as no_proxy_entries, Proxies, Proxy};
pub use trust::{Roots, Settings, Tls};

use std::fmt;

#[derive(Debug, Clone, PartialEq)]
pub enum TlsError {
    /// The address is not one this brick opens.
    Address(String),
    /// The server could not be reached (resolution, connection, a wait that ran out).
    Connect(String),
    /// The server's certificate was refused: `host`, and why by name.
    Certificate { host: String, why: String },
    /// The handshake failed for another reason than the certificate: `host`, and what was said.
    Handshake { host: String, why: String },
    /// The trust anchors could not be made (a `--ca-file`, the system's store).
    Trust(String),
}

impl fmt::Display for TlsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            TlsError::Address(why) | TlsError::Connect(why) | TlsError::Trust(why) => write!(f, "{why}"),
            TlsError::Certificate { host, why } => write!(f, "the certificate of {host} is refused: {why}"),
            TlsError::Handshake { host, why } => write!(f, "the TLS handshake with {host} failed: {why}"),
        }
    }
}

impl std::error::Error for TlsError {}
