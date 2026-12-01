//! A connection against a local https server: a certificate trusted through an added CA file passes; an expired
//! one, one for another host and one from an unknown issuer are refused, each BY NAME with the server's host.
mod support;

use nibux_tls::{connect, Address, Roots, Settings, Tls, TlsError};
use std::io::{Read, Write};
use std::net::TcpListener;
use std::time::{Duration, Instant};
use support::{serve, serve_versions, stranger, Pki};

/// Each connection: reads a line's worth, answers `pong`.
fn pong(served: &mut support::Served) {
    let mut buffer = [0u8; 4];
    if served.read_exact(&mut buffer).is_ok() {
        let _ = served.write_all(b"pong");
    }
}

fn trusting(pki: &Pki, roots: Roots) -> Tls {
    Tls::new(Settings { roots, ca_files: vec![pki.ca_file.clone()] })
}

fn at(port: u16) -> Address {
    Address::parse(&format!("https://localhost:{port}/")).unwrap()
}

fn exchange(address: &Address, tls: &Tls) -> Result<String, TlsError> {
    let mut connection = connect(address, Duration::from_secs(5), tls)?;
    connection.write_all(b"ping").unwrap();
    let mut answer = String::new();
    connection.read_to_string(&mut answer).unwrap();
    Ok(answer)
}

#[test]
fn a_certificate_for_the_host_signed_by_an_added_ca_is_trusted_with_the_system_roots_or_the_bundled_ones() {
    let pki = Pki::new("valid");
    let port = serve(&pki.leaf(&["localhost"]), pong);
    assert_eq!(exchange(&at(port), &trusting(&pki, Roots::System)).unwrap(), "pong");
    assert_eq!(exchange(&at(port), &trusting(&pki, Roots::Bundled)).unwrap(), "pong");
}

#[test]
fn a_server_speaking_tls_1_2_only_is_reached_its_minimum() {
    let pki = Pki::new("tls12");
    let port = serve_versions(&pki.leaf(&["localhost"]), &[&rustls::version::TLS12], pong);
    assert_eq!(exchange(&at(port), &trusting(&pki, Roots::System)).unwrap(), "pong");
}

fn refused(port: u16, tls: &Tls) -> String {
    let e = exchange(&at(port), tls).unwrap_err();
    assert!(matches!(e, TlsError::Certificate { .. }), "{e:?}");
    let said = e.to_string();
    assert!(said.contains(&format!("localhost:{port}")), "the server's host is said: {said}");
    said
}

#[test]
fn an_expired_certificate_is_refused_by_name() {
    let pki = Pki::new("expired");
    let port = serve(&pki.expired(&["localhost"]), pong);
    let said = refused(port, &trusting(&pki, Roots::System));
    assert!(support::refused_for(&said, "it has expired") && (!support::NAMES_GIVEN || said.contains("2021-01-01")), "{said}");
}

#[test]
fn a_certificate_for_another_host_is_refused_by_name() {
    let pki = Pki::new("wronghost");
    let port = serve(&pki.leaf(&["other.example"]), pong);
    let said = refused(port, &trusting(&pki, Roots::System));
    assert!(said.contains("not for this host") && (!support::NAMES_GIVEN || said.contains("other.example")), "{said}");
}

#[test]
fn a_certificate_of_an_unknown_issuer_is_refused_by_name_and_so_is_the_test_ca_when_not_added() {
    let pki = Pki::new("unknown");
    let port = serve(&stranger(&["localhost"]), pong);
    let said = refused(port, &trusting(&pki, Roots::System));
    assert!(support::refused_for(&said, "its issuer is unknown"), "{said}");
    let trusted_nowhere = serve(&pki.leaf(&["localhost"]), pong);
    for roots in [Roots::System, Roots::Bundled] {
        let said = refused(trusted_nowhere, &Tls::new(Settings { roots, ca_files: Vec::new() }));
        assert!(support::refused_for(&said, "its issuer is unknown"), "{said}");
    }
}

#[test]
fn a_plain_address_is_a_plain_connection_and_an_unreachable_one_is_said_by_name() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let connection = connect(&Address::parse(&format!("http://127.0.0.1:{port}/")).unwrap(), Duration::from_secs(2), &Tls::default()).unwrap();
    assert!(!connection.is_tls());
    drop(listener);
    let e = connect(&Address::parse(&format!("https://127.0.0.1:{port}/")).unwrap(), Duration::from_secs(2), &Tls::default()).unwrap_err();
    assert!(matches!(e, TlsError::Connect(_)) && e.to_string().contains(&format!("127.0.0.1:{port}")), "{e}");
}

#[test]
fn a_server_that_never_answers_the_handshake_is_left_within_the_wait() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let started = Instant::now();
    let e = connect(&at(port), Duration::from_millis(500), &Tls::default()).unwrap_err();
    assert!(started.elapsed() < Duration::from_secs(3), "{:?}", started.elapsed());
    assert!(e.to_string().contains("did not finish in time"), "{e}");
    drop(listener);
}

/// A name may resolve to several addresses, and the first one may refuse (a container's `localhost` is `::1` first while
/// a server listens on `127.0.0.1` only, as llama.cpp does by default). Each address is tried in order, as curl does:
/// the first that accepts is reached, the certificate still checked against the name.
#[test]
fn every_address_a_name_resolves_to_is_tried_in_order_until_one_accepts() {
    let pki = Pki::new("several");
    let port = serve(&pki.leaf(&["localhost"]), pong);
    let refusing = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap();   // dropped: nothing listens there now
    let listening: std::net::SocketAddr = format!("127.0.0.1:{port}").parse().unwrap();
    let mut connection = nibux_tls::connect_any(&at(port), &[refusing, listening], Duration::from_secs(5), &trusting(&pki, Roots::System))
        .expect("the second address is reached when the first refuses");
    connection.write_all(b"ping").unwrap();
    let mut answer = String::new();
    connection.read_to_string(&mut answer).unwrap();
    assert_eq!(answer, "pong");
    let none = nibux_tls::connect_any(&at(port), &[refusing], Duration::from_secs(5), &trusting(&pki, Roots::System)).err().unwrap();
    assert!(none.to_string().contains(&format!("localhost:{port}")), "every address refused: said by the name: {none}");
}
