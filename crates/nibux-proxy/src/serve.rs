//! Serving one connection: read the request's head, match its host, then copy bytes both ways or refuse.
use crate::{AllowList, Event};
use std::io::{self, Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

/// The most bytes a request's head may take before it is refused.
const HEAD_MOST: usize = 16 * 1024;
const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);

type Shared = (Arc<AllowList>, Arc<Mutex<Vec<Event>>>);

pub(crate) fn accept_tcp(listener: TcpListener, allow: Arc<AllowList>, events: Arc<Mutex<Vec<Event>>>) {
    thread::spawn(move || {
        for client in listener.incoming().flatten() {
            let shared = (Arc::clone(&allow), Arc::clone(&events));
            thread::spawn(move || {
                if let (Ok(reader), Ok(writer)) = (client.try_clone(), client.try_clone()) {
                    serve(Box::new(reader), Box::new(writer), &shared, move || { let _ = client.shutdown(Shutdown::Both); });
                }
            });
        }
    });
}

#[cfg(unix)]
pub(crate) fn accept_unix(listener: std::os::unix::net::UnixListener, allow: Arc<AllowList>, events: Arc<Mutex<Vec<Event>>>) {
    thread::spawn(move || {
        for client in listener.incoming().flatten() {
            let shared = (Arc::clone(&allow), Arc::clone(&events));
            thread::spawn(move || {
                if let (Ok(reader), Ok(writer)) = (client.try_clone(), client.try_clone()) {
                    serve(Box::new(reader), Box::new(writer), &shared, move || { let _ = client.shutdown(Shutdown::Both); });
                }
            });
        }
    });
}

/// The request's first line, and the rest of its head (its header lines and the blank line that ends it).
fn read_head(reader: &mut dyn Read) -> io::Result<(String, Vec<u8>)> {
    let mut head = Vec::new();
    let mut byte = [0u8; 1];
    while !head.ends_with(b"\r\n\r\n") {
        if head.len() > HEAD_MOST || reader.read(&mut byte)? == 0 {
            return Err(io::Error::other("the request's head could not be read"));
        }
        head.push(byte[0]);
    }
    let end = head.iter().position(|b| *b == b'\n').unwrap_or(head.len());
    Ok((String::from_utf8_lossy(&head[..end]).trim().to_string(), head[end + 1..].to_vec()))
}

/// The host and port a request names: `CONNECT host:port`, or `METHOD http://host[:port]/path`.
pub(crate) fn target(first: &str) -> Option<(String, u16, Option<String>)> {
    let mut parts = first.split_whitespace();
    let (method, uri, version) = (parts.next()?, parts.next()?, parts.next()?);
    if method == "CONNECT" {
        let (host, port) = uri.rsplit_once(':')?;
        return Some((host.trim_matches(['[', ']']).to_string(), port.parse().ok()?, None));
    }
    let rest = uri.strip_prefix("http://")?;
    let (authority, path) = rest.split_once('/').map_or((rest, "/".to_string()), |(a, p)| (a, format!("/{p}")));
    let (host, port) = authority.rsplit_once(':').and_then(|(h, p)| Some((h, p.parse().ok()?))).unwrap_or((authority, 80));
    if host.is_empty() {
        return None;
    }
    Some((host.to_string(), port, Some(format!("{method} {path} {version}\r\n"))))
}

fn serve(mut reader: Box<dyn Read + Send>, mut writer: Box<dyn Write + Send>, shared: &Shared, close: impl FnOnce()) {
    let Ok((first, rest)) = read_head(&mut reader) else { return close() };
    let Some((host, port, origin_line)) = target(&first) else {
        let _ = writer.write_all(b"HTTP/1.1 400 Bad Request\r\nConnection: close\r\nContent-Length: 0\r\n\r\n");
        return close();
    };
    let allowed = shared.0.allows(&host);
    if !allowed {
        let body = format!("nibux: the network is closed to {host}. To open it, add \"{host}\" to \"allow\" in \
                            ~/.nibux/network.json or <project>/.nibux/network.json, and start nibux with --network proxy.\n");
        let _ = write!(writer, "HTTP/1.1 403 Forbidden\r\nContent-Type: text/plain\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{body}", body.len());
        record(shared, Event { host, port, allowed: false, bytes_up: 0, bytes_down: 0 });
        return close();
    }
    let addr = format!("{host}:{port}");
    // every address the name resolves to, in order, until one answers (localhost is often ::1 before 127.0.0.1)
    let upstream = std::net::ToSocketAddrs::to_socket_addrs(&addr).ok()
        .and_then(|mut all| all.find_map(|a| TcpStream::connect_timeout(&a, CONNECT_TIMEOUT).ok()));
    let Some(upstream) = upstream else {
        let _ = writer.write_all(b"HTTP/1.1 502 Bad Gateway\r\nConnection: close\r\nContent-Length: 0\r\n\r\n");
        record(shared, Event { host, port, allowed: true, bytes_up: 0, bytes_down: 0 });
        return close();
    };
    let mut up = upstream.try_clone().expect("a connected stream can be cloned");
    let first_bytes = match origin_line {
        // a tunnel: the head was the proxy's; nothing of it goes upstream
        None => { let _ = writer.write_all(b"HTTP/1.1 200 Connection Established\r\n\r\n"); Vec::new() }
        Some(line) => [line.into_bytes(), rest].concat(),
    };
    let _ = up.write_all(&first_bytes);
    let mut down = upstream;
    let pump = thread::spawn(move || {
        let n = io::copy(&mut reader, &mut up).unwrap_or(0);
        let _ = up.shutdown(Shutdown::Write);
        n
    });
    let bytes_down = io::copy(&mut down, &mut writer).unwrap_or(0);
    close();
    let bytes_up = first_bytes.len() as u64 + pump.join().unwrap_or(0);
    record(shared, Event { host, port, allowed: true, bytes_up, bytes_down });
}

fn record(shared: &Shared, event: Event) {
    if let Ok(mut e) = shared.1.lock() {
        e.push(event);
    }
}

/// One bridged connection: the client's bytes to the proxy's socket and back, until either side closes.
#[cfg(unix)]
pub(crate) fn splice_to_unix(client: TcpStream, socket: &std::path::Path) {
    let Ok(proxy) = std::os::unix::net::UnixStream::connect(socket) else {
        let _ = client.shutdown(Shutdown::Both);
        return;
    };
    let (Ok(mut client_in), Ok(mut proxy_out)) = (client.try_clone(), proxy.try_clone()) else { return };
    let pump = thread::spawn(move || {
        let _ = io::copy(&mut client_in, &mut proxy_out);
        let _ = proxy_out.shutdown(Shutdown::Write);
    });
    let (mut proxy_in, mut client_out) = (proxy, client);
    let _ = io::copy(&mut proxy_in, &mut client_out);
    let _ = client_out.shutdown(Shutdown::Both);
    let _ = pump.join();
}
