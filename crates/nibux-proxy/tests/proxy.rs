//! The proxy against a local upstream (design page §22): the allow-list's matching, a tunnel through CONNECT, a
//! refusal, a plain HTTP request rewritten to origin form, and the same through the Unix socket.
use nibux_proxy::{AllowList, Proxy};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
#[cfg(unix)]
use std::os::unix::net::UnixStream;
use std::thread;
use std::time::Duration;

fn list(hosts: &[&str]) -> AllowList {
    AllowList::parse(&serde_json::json!({ "allow": hosts }).to_string(), "test").unwrap()
}

fn proxy(name: &str, hosts: &[&str]) -> Proxy {
    let socket = std::env::temp_dir().join(format!("nibux-proxy-{name}-{}.sock", std::process::id()));
    Proxy::start(list(hosts), &socket).unwrap()
}

/// An upstream that answers each connection: echoes what it reads (`echo`) or answers its request line.
fn upstream(echo: bool) -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    thread::spawn(move || {
        for s in listener.incoming().flatten() {
            thread::spawn(move || {
                let mut s = s;
                if echo {
                    let mut buf = [0u8; 4];
                    if s.read_exact(&mut buf).is_ok() {
                        let _ = s.write_all(&buf);
                    }
                } else {
                    let mut first = String::new();
                    let _ = BufReader::new(s.try_clone().unwrap()).read_line(&mut first);
                    let body = format!("saw: {}", first.trim());
                    let _ = write!(s, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
                }
            });
        }
    });
    port
}

fn read_all(mut s: impl Read) -> String {
    let mut out = String::new();
    let _ = s.read_to_string(&mut out);
    out
}

#[test]
fn the_list_matches_hosts_and_domains_and_nothing_alike() {
    let l = list(&["pypi.org", "*.pythonhosted.org"]);
    assert!(l.allows("pypi.org") && l.allows("PyPI.org") && l.allows("pypi.org."));
    assert!(l.allows("files.pythonhosted.org") && l.allows("a.b.pythonhosted.org"));
    assert!(!l.allows("evilpypi.org") && !l.allows("pypi.org.evil.com") && !l.allows("pythonhosted.org"), "a domain wildcard is not the domain itself");
    assert!(!l.allows("evilpythonhosted.org"));
    assert!(!AllowList::none().allows("pypi.org"), "no list: nothing");
    for bad in [r#"{"hosts": []}"#, r#"{"allow": [1]}"#, r#"{"allow": ["http://x.org"]}"#, r#"{"allow": ["*"]}"#, "nope"] {
        assert!(AllowList::parse(bad, "/p/.nibux/network.json").unwrap_err().starts_with("/p/.nibux/network.json"), "{bad}");
    }
}

#[test]
fn an_allowed_tunnel_carries_the_bytes_both_ways_and_is_recorded() {
    let up = upstream(true);
    let p = proxy("tunnel", &["localhost"]);
    let mut c = TcpStream::connect(("127.0.0.1", p.port)).unwrap();
    write!(c, "CONNECT localhost:{up} HTTP/1.1\r\nHost: localhost:{up}\r\n\r\n").unwrap();
    let mut reader = BufReader::new(c.try_clone().unwrap());
    let mut status = String::new();
    reader.read_line(&mut status).unwrap();
    assert!(status.starts_with("HTTP/1.1 200"), "{status}");
    let mut blank = String::new();
    reader.read_line(&mut blank).unwrap();
    c.write_all(b"ping").unwrap();
    let mut back = [0u8; 4];
    reader.read_exact(&mut back).unwrap();
    assert_eq!(&back, b"ping");
    drop(reader);
    drop(c);
    thread::sleep(Duration::from_millis(200));
    let events = p.take_events();
    assert_eq!(events.len(), 1, "{events:?}");
    assert!(events[0].allowed && events[0].host == "localhost" && events[0].bytes_down >= 4, "{events:?}");
    assert!(p.take_events().is_empty(), "each event is handed over once");
}

#[test]
fn a_host_off_the_list_is_refused_by_name_and_recorded() {
    let p = proxy("refuse", &["pypi.org"]);
    let mut c = TcpStream::connect(("127.0.0.1", p.port)).unwrap();
    c.write_all(b"CONNECT example.org:443 HTTP/1.1\r\nHost: example.org:443\r\n\r\n").unwrap();
    let answer = read_all(c);
    assert!(answer.starts_with("HTTP/1.1 403") && answer.contains("closed to example.org") && answer.contains("network.json"), "{answer}");
    let events = p.take_events();
    assert_eq!((events.len(), events[0].allowed), (1, false));
    assert!(events[0].line().contains("REFUSED"));
}

#[test]
fn a_plain_request_is_forwarded_in_origin_form() {
    let up = upstream(false);
    let p = proxy("plain", &["localhost"]);
    let mut c = TcpStream::connect(("127.0.0.1", p.port)).unwrap();
    write!(c, "GET http://localhost:{up}/index.html HTTP/1.1\r\nHost: localhost:{up}\r\n\r\n").unwrap();
    let answer = read_all(c);
    assert!(answer.contains("saw: GET /index.html HTTP/1.1"), "the upstream gets the origin form: {answer}");
}

#[cfg(unix)]
#[test]
fn the_unix_socket_serves_the_same() {
    let up = upstream(true);
    let p = proxy("unix", &["localhost"]);
    let mut c = UnixStream::connect(&p.socket).unwrap();
    write!(c, "CONNECT localhost:{up} HTTP/1.1\r\n\r\n").unwrap();
    let mut reader = BufReader::new(c.try_clone().unwrap());
    let mut status = String::new();
    reader.read_line(&mut status).unwrap();
    assert!(status.starts_with("HTTP/1.1 200"), "{status}");
    let mut blank = String::new();
    reader.read_line(&mut blank).unwrap();
    c.write_all(b"pong").unwrap();
    let mut back = [0u8; 4];
    reader.read_exact(&mut back).unwrap();
    assert_eq!(&back, b"pong");
}

#[cfg(unix)]
#[test]
fn the_bridge_passes_a_local_port_to_the_socket_and_ends_with_the_commands_code() {
    let up = upstream(true);
    let p = proxy("bridge", &["localhost"]);
    let port = { let l = TcpListener::bind("127.0.0.1:0").unwrap(); l.local_addr().unwrap().port() };
    let socket = p.socket.clone();
    let script = format!("exec 3<>/dev/tcp/127.0.0.1/{port}; printf 'CONNECT localhost:{up} HTTP/1.1\\r\\n\\r\\nping' >&3; \
                          head -c 43 <&3 >/dev/null; head -c 4 <&3; exit 7");
    let code = thread::spawn(move || nibux_proxy::bridge(&socket, port, &["/bin/bash".into(), "-c".into(), script])).join().unwrap();
    assert_eq!(code, 7, "the command's own exit code");
    thread::sleep(Duration::from_millis(200));
    assert!(p.take_events().iter().any(|e| e.allowed && e.host == "localhost"), "the bridged connection went through the proxy");
}
