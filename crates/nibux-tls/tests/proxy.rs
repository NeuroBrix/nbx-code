//! nibux's own connections through an HTTP proxy (design page §36): a CONNECT tunnel, then TLS inside it for
//! `https://`; the proxy's credentials sent as `Proxy-Authorization` and never shown; `NO_PROXY` and this machine
//! reached directly; a proxy's refusal said by name.
mod support;
#[path = "../../../testing/skip.rs"]
mod skip;

use nibux_tls::{connect, no_proxy_entries, Address, Proxies, Proxy, Settings, Tls};
use std::io::{Read, Write};
use std::time::Duration;
use support::{connect_proxy, serve, Pki};

fn pong(served: &mut support::Served) {
    let mut buffer = [0u8; 4];
    if served.read_exact(&mut buffer).is_ok() {
        let _ = served.write_all(b"pong");
    }
}

fn through(proxy: &str, bypass: &str) -> Proxies {
    Proxies::every(Proxy::parse(proxy).unwrap(), no_proxy_entries(bypass))
}

fn exchange(url: &str, tls: &Tls) -> Result<String, nibux_tls::TlsError> {
    let mut connection = connect(&Address::parse(url).unwrap(), Duration::from_secs(5), tls)?;
    connection.write_all(b"ping").unwrap();
    let mut answer = String::new();
    connection.read_to_string(&mut answer).unwrap();
    Ok(answer)
}

#[test]
fn https_goes_through_a_connect_tunnel_with_tls_inside_and_the_credentials_as_proxy_authorization() {
    let pki = Pki::new("proxy-https");
    let port = serve(&pki.leaf(&["api.nibux.test"]), pong);         // a name that resolves nowhere: the proxy reaches it
    let (proxy, asked) = connect_proxy(None);
    let tls = Tls::new(Settings { ca_files: vec![pki.ca_file.clone()], ..Settings::default() })
        .with_proxies(through(&format!("http://alice:s3cret@127.0.0.1:{proxy}"), ""));
    assert_eq!(exchange(&format!("https://api.nibux.test:{port}/v1"), &tls).unwrap(), "pong");
    let head = asked.lock().unwrap()[0].clone();
    assert!(head.starts_with(&format!("CONNECT api.nibux.test:{port} HTTP/1.1\r\n")), "{head}");
    assert!(head.contains(&format!("Host: api.nibux.test:{port}\r\n")), "{head}");
    assert!(head.contains("Proxy-Authorization: Basic YWxpY2U6czNjcmV0\r\n"), "{head}");
    assert!(!format!("{tls:?}").contains("s3cret"), "never shown: {tls:?}");
}

#[test]
fn plain_http_goes_through_the_same_tunnel() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        let (mut s, _) = listener.accept().unwrap();
        let mut buffer = [0u8; 4];
        s.read_exact(&mut buffer).unwrap();
        s.write_all(b"pong").unwrap();
    });
    let (proxy, asked) = connect_proxy(None);
    let tls = Tls::default().with_proxies(through(&format!("http://127.0.0.1:{proxy}"), ""));
    assert_eq!(exchange(&format!("http://model.nibux.test:{port}/v1"), &tls).unwrap(), "pong");
    let head = asked.lock().unwrap()[0].clone();
    assert!(head.starts_with(&format!("CONNECT model.nibux.test:{port} HTTP/1.1\r\n")) && !head.contains("Proxy-Authorization"), "{head}");
}

#[test]
fn no_proxy_and_this_machine_are_reached_directly() {
    let pki = Pki::new("proxy-bypass");
    let (proxy, asked) = connect_proxy(None);
    let local = serve(&pki.leaf(&["localhost"]), pong);
    let tls = Tls::new(Settings { ca_files: vec![pki.ca_file.clone()], ..Settings::default() })
        .with_proxies(through(&format!("http://127.0.0.1:{proxy}"), ""));
    assert_eq!(exchange(&format!("https://localhost:{local}/"), &tls).unwrap(), "pong");
    assert!(asked.lock().unwrap().is_empty(), "this machine is never proxied");
    let Some(ip) = support::non_loopback_ip() else {
        skip::skipped("no_proxy_and_this_machine_are_reached_directly (its NO_PROXY half)", "lan",
                      "this machine has no address but loopback ones");
        return;
    };
    let listener = std::net::TcpListener::bind((ip, 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for mut s in listener.incoming().flatten() {
            let mut buffer = [0u8; 4];
            let _ = s.read_exact(&mut buffer).and_then(|()| s.write_all(b"pong"));
        }
    });
    let bypassing = Tls::default().with_proxies(through(&format!("http://127.0.0.1:{proxy}"), &format!("example.com,{ip}")));
    assert_eq!(exchange(&format!("http://{ip}:{port}/"), &bypassing).unwrap(), "pong");
    assert!(asked.lock().unwrap().is_empty(), "a NO_PROXY host is reached directly");
    let proxied = Tls::default().with_proxies(through(&format!("http://127.0.0.1:{proxy}"), "example.com"));
    assert_eq!(exchange(&format!("http://{ip}:{port}/"), &proxied).unwrap(), "pong");
    assert_eq!(asked.lock().unwrap().len(), 1, "not listed: through the proxy");
}

#[test]
fn a_proxy_that_refuses_is_said_by_name_its_credentials_never() {
    for (status, said) in [("403 Forbidden", "refused CONNECT api.nibux.test:443: HTTP 403 Forbidden"),
                           ("407 Proxy Authentication Required", "refused the credentials of its address (407)")] {
        let (proxy, _) = connect_proxy(Some(status));
        let tls = Tls::default().with_proxies(through(&format!("http://alice:s3cret@127.0.0.1:{proxy}"), ""));
        let e = exchange("https://api.nibux.test/v1", &tls).unwrap_err().to_string();
        assert!(e.contains(said) && e.contains(&format!("the proxy 127.0.0.1:{proxy}")) && !e.contains("s3cret"), "{e}");
    }
}
