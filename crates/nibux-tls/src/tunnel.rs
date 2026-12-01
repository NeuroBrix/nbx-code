//! A CONNECT tunnel through an HTTP proxy: the request, its credentials when the proxy's address carries them, and
//! the proxy's answer read to its blank line (nothing past it: what follows is the server's). Both schemes use it, so
//! a connection through a proxy is one path whatever the address.
use crate::{Address, Proxy, TlsError};
use std::io::{ErrorKind, Read, Write};
use std::net::TcpStream;

/// The longest proxy answer read before its blank line.
const MOST_HEAD: usize = 8192;

/// Ask `proxy` (already connected, `socket`) for a tunnel to `target`; a refusal is said by name with the proxy's
/// host:port, never its credentials.
pub(crate) fn open(socket: &mut TcpStream, proxy: &Proxy, target: &Address) -> Result<(), TlsError> {
    let place = proxy.authority();
    let failed = |e: std::io::Error| match e.kind() {
        ErrorKind::WouldBlock | ErrorKind::TimedOut => TlsError::Connect(format!("the proxy {place} did not answer CONNECT in time")),
        _ => TlsError::Connect(format!("the proxy {place}: {e}")),
    };
    let mut request = format!("CONNECT {0} HTTP/1.1\r\nHost: {0}\r\n", target.authority());
    if let Some(authorization) = proxy.authorization() {
        request.push_str(&format!("Proxy-Authorization: {authorization}\r\n"));
    }
    request.push_str("\r\n");
    socket.write_all(request.as_bytes()).and_then(|()| socket.flush()).map_err(failed)?;
    let status = head(socket).map_err(failed)?;
    judged(&status, &place, &target.authority(), proxy.authorization().is_some())
}

/// The answer's status line; the rest of its head read and passed over, byte by byte.
fn head(socket: &mut TcpStream) -> std::io::Result<String> {
    let mut read = Vec::new();
    let mut byte = [0u8; 1];
    while !read.ends_with(b"\r\n\r\n") && !read.ends_with(b"\n\n") {
        if socket.read(&mut byte)? == 0 {
            return Err(std::io::Error::new(ErrorKind::UnexpectedEof, "it closed the connection before answering CONNECT"));
        }
        read.push(byte[0]);
        if read.len() > MOST_HEAD {
            return Err(std::io::Error::new(ErrorKind::InvalidData, "its answer to CONNECT has no end"));
        }
    }
    Ok(String::from_utf8_lossy(&read).lines().next().unwrap_or("").to_string())
}

/// A 2xx opens the tunnel; a 407 asks for credentials (or refused those given); anything else is a refusal.
fn judged(status: &str, place: &str, target: &str, credentials: bool) -> Result<(), TlsError> {
    let mut words = status.splitn(3, ' ');
    let code = words.nth(1).and_then(|c| c.parse::<u16>().ok());
    let reason = words.next().unwrap_or("").trim();
    match code {
        Some(200..=299) => Ok(()),
        Some(407) if credentials => Err(TlsError::Connect(format!("the proxy {place} refused the credentials of its address (407)"))),
        Some(407) => Err(TlsError::Connect(format!("the proxy {place} asks for credentials (407): give them in its address, \
                                                    http://user:password@host:port"))),
        Some(code) => Err(TlsError::Connect(format!("the proxy {place} refused CONNECT {target}: HTTP {code} {reason}"))),
        None => Err(TlsError::Connect(format!("the proxy {place} did not answer CONNECT as HTTP: {status:.80}"))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_proxy_s_answer_is_judged_by_its_status() {
        assert!(judged("HTTP/1.1 200 Connection established", "p:1", "t:443", false).is_ok());
        assert!(judged("HTTP/1.0 200 OK", "p:1", "t:443", true).is_ok());
        let said = |s: &str, c: bool| judged(s, "p:1", "t:443", c).unwrap_err().to_string();
        assert_eq!(said("HTTP/1.1 403 Forbidden", false), "the proxy p:1 refused CONNECT t:443: HTTP 403 Forbidden");
        assert!(said("HTTP/1.1 407 Proxy Authentication Required", false).contains("asks for credentials"));
        assert!(said("HTTP/1.1 407 Proxy Authentication Required", true).contains("refused the credentials"));
        assert!(said("SSH-2.0-OpenSSH", false).contains("did not answer CONNECT as HTTP"));
    }
}
