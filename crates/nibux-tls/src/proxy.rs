//! The proxy of nibux's OWN connections (design page §36, "A proxy for nibux's own connections"): the person's
//! `HTTPS_PROXY` / `HTTP_PROXY` / `NO_PROXY`, or the setting `proxy`. Which address goes through which proxy is
//! decided here; the tunnel itself is `tunnel.rs`.
use crate::{Address, Scheme, TlsError};
use std::net::IpAddr;

/// One proxy: `http://[user[:password]@]host[:port]`. Its credentials are kept only as the `Proxy-Authorization`
/// value; they are never shown (`Debug`, `authority`) nor recorded.
#[derive(Clone, PartialEq, Eq)]
pub struct Proxy {
    host: String,
    port: u16,
    /// `Basic <base64(user:password)>`, when the address carries credentials.
    authorization: Option<String>,
}

impl Proxy {
    /// `http://host:port` (port 80 when none is written, as `http://`'s), with credentials or not; `host:port` alone
    /// is taken as `http://`. An `https://` proxy (TLS to the proxy itself) is refused by name: not spoken.
    pub fn parse(url: &str) -> Result<Proxy, TlsError> {
        let refused = |why: &str| TlsError::Address(format!("the proxy {}: {why}", shown(url)));
        if url.starts_with("https://") {
            return Err(refused("an https:// proxy is not spoken (TLS to the proxy itself); give it as http://"));
        }
        let rest = url.strip_prefix("http://").unwrap_or(url);
        if rest.contains("://") {
            return Err(refused("not an http:// proxy address"));
        }
        let rest = rest.trim_end_matches('/');
        let (credentials, place) = match rest.rsplit_once('@') {
            Some((credentials, place)) => (Some(credentials), place),
            None => (None, rest),
        };
        let address = Address::parse(&format!("http://{place}")).map_err(|_| refused("not host:port"))?;
        if address.path != "/" {
            return Err(refused("a proxy address has no path"));
        }
        let authorization = credentials.map(|c| format!("Basic {}", base64(percent_decoded(c).as_bytes())));
        Ok(Proxy { host: address.host, port: address.port, authorization })
    }

    /// `host:port`: all that is ever shown or recorded of a proxy.
    pub fn authority(&self) -> String {
        if self.host.contains(':') { format!("[{}]:{}", self.host, self.port) } else { format!("{}:{}", self.host, self.port) }
    }

    pub(crate) fn address(&self) -> Address {
        Address { scheme: Scheme::Http, host: self.host.clone(), port: self.port, path: "/".to_string() }
    }

    pub(crate) fn authorization(&self) -> Option<&str> {
        self.authorization.as_deref()
    }
}

/// The credentials are never printed.
impl std::fmt::Debug for Proxy {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Proxy({}, credentials {})", self.authority(), if self.authorization.is_some() { "set" } else { "none" })
    }
}

/// A proxy address as a message may say it: its credentials cut away.
fn shown(url: &str) -> String {
    match url.rsplit_once('@') {
        Some((before, place)) => {
            let scheme = before.split_once("://").map_or("", |(scheme, _)| scheme);
            if scheme.is_empty() { format!("<credentials>@{place}") } else { format!("{scheme}://<credentials>@{place}") }
        }
        None => url.to_string(),
    }
}

/// The proxies of a session: one for `https://` addresses, one for `http://` ones, and the hosts reached directly.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Proxies {
    pub https: Option<Proxy>,
    pub http: Option<Proxy>,
    /// `NO_PROXY`'s entries, lower case.
    pub bypass: Vec<String>,
}

impl Proxies {
    /// From the variables `lookup` gives: `https_proxy` then `HTTPS_PROXY`, `http_proxy` then `HTTP_PROXY`,
    /// `no_proxy` then `NO_PROXY` (the lower-case one first, as curl and wget read them; an empty one is not set).
    /// A variable that is not a proxy address is refused by name.
    pub fn from_vars(lookup: impl Fn(&str) -> Option<String>) -> Result<Proxies, TlsError> {
        let var = |lower: &str, upper: &str| lookup(lower).filter(|v| !v.is_empty()).or_else(|| lookup(upper).filter(|v| !v.is_empty()));
        let proxy = |lower: &str, upper: &str| var(lower, upper).map(|url| Proxy::parse(&url)
            .map_err(|e| TlsError::Address(format!("{upper}: {e}")))).transpose();
        Ok(Proxies { https: proxy("https_proxy", "HTTPS_PROXY")?, http: proxy("http_proxy", "HTTP_PROXY")?,
                     bypass: entries(&var("no_proxy", "NO_PROXY").unwrap_or_default()) })
    }

    /// One proxy for both schemes (the setting `proxy`), `NO_PROXY`'s entries still reached directly.
    pub fn every(proxy: Proxy, bypass: Vec<String>) -> Proxies {
        Proxies { https: Some(proxy.clone()), http: Some(proxy), bypass }
    }

    /// The proxy `address` goes through: none for this machine (a proxy's loopback is not ours), none for a host of
    /// `NO_PROXY`; else the proxy of its scheme.
    pub fn for_address(&self, address: &Address) -> Option<&Proxy> {
        let proxy = match address.scheme {
            Scheme::Https => self.https.as_ref(),
            Scheme::Http => self.http.as_ref(),
        }?;
        (!loopback(&address.host) && !bypassed(&address.host, &self.bypass)).then_some(proxy)
    }
}

/// `NO_PROXY`'s entries: separated by commas (or spaces), lower case, a bracketed IPv6 address unbracketed.
pub fn entries(text: &str) -> Vec<String> {
    text.split([',', ' ']).map(|e| e.trim().trim_matches(['[', ']']).to_ascii_lowercase()).filter(|e| !e.is_empty()).collect()
}

/// This machine by its name: `localhost`, a `.localhost` name, a loopback address. Judged without resolving: a
/// proxied host may not resolve here.
fn loopback(host: &str) -> bool {
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    host == "localhost" || host.ends_with(".localhost") || host.parse::<IpAddr>().is_ok_and(|ip| ip.is_loopback())
}

/// Whether `host` is one of `NO_PROXY`'s entries: `*` is every host; `example.com`, `.example.com` and
/// `*.example.com` are that domain and every name under it (never `badexample.com`); an address is that address.
fn bypassed(host: &str, bypass: &[String]) -> bool {
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    bypass.iter().any(|entry| {
        if entry == "*" {
            return true;
        }
        let domain = entry.trim_start_matches("*.").trim_start_matches('.').trim_end_matches('.');
        if let (Ok(a), Ok(b)) = (domain.parse::<IpAddr>(), host.parse::<IpAddr>()) {
            return a == b;
        }
        !domain.is_empty() && (host == domain || host.ends_with(&format!(".{domain}")))
    })
}

/// `%40` and the like in a URL's credentials, as they are written when they hold a reserved character.
fn percent_decoded(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let hex = bytes.get(i + 1..i + 3).and_then(|h| std::str::from_utf8(h).ok()).and_then(|h| u8::from_str_radix(h, 16).ok());
        match (bytes[i], hex) {
            (b'%', Some(byte)) => {
                out.push(byte);
                i += 3;
            }
            (byte, _) => {
                out.push(byte);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Standard base64 with padding (RFC 4648), what `Basic` credentials are written in.
fn base64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n = chunk.iter().enumerate().fold(0u32, |n, (i, b)| n | u32::from(*b) << (16 - 8 * i));
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(char::from(ALPHABET[(n >> (18 - 6 * i) & 63) as usize]));
            } else {
                out.push('=');
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(url: &str) -> Address {
        Address::parse(url).unwrap()
    }

    #[test]
    fn base64_is_the_rfc_s() {
        for (plain, coded) in [("", ""), ("f", "Zg=="), ("fo", "Zm8="), ("foo", "Zm9v"), ("foobar", "Zm9vYmFy"),
                               ("alice:s3cret", "YWxpY2U6czNjcmV0")] {
            assert_eq!(base64(plain.as_bytes()), coded, "{plain}");
        }
    }

    #[test]
    fn a_proxy_is_read_with_its_port_and_credentials_which_are_never_shown() {
        let p = Proxy::parse("http://alice:s3cret@proxy.corp:3128").unwrap();
        assert_eq!((p.authority(), p.authorization()), ("proxy.corp:3128".to_string(), Some("Basic YWxpY2U6czNjcmV0")));
        assert!(!format!("{p:?}").contains("s3cret") && format!("{p:?}").contains("credentials set"));
        assert_eq!(Proxy::parse("http://proxy.corp/").unwrap().authority(), "proxy.corp:80", "http://'s port");
        assert_eq!(Proxy::parse("192.0.2.1:8080").unwrap().authority(), "192.0.2.1:8080", "host:port alone is http://");
        assert_eq!(Proxy::parse("http://a%40b:p%3Aw@h:1").unwrap().authorization(), Some(format!("Basic {}", base64(b"a@b:p:w")).as_str()));
        for (url, said) in [("https://h:443", "an https:// proxy is not spoken"), ("socks5://h:1080", "not an http:// proxy"),
                            ("http://u:pw@h:port", "not host:port"), ("http://h:1/path", "has no path")] {
            let e = Proxy::parse(url).unwrap_err().to_string();
            assert!(e.contains(said) && !e.contains("pw@"), "{url}: {e}");
        }
    }

    #[test]
    fn the_variables_lower_case_first_an_empty_one_unset_a_bad_one_refused_by_name() {
        let vars = |pairs: &'static [(&'static str, &'static str)]| move |name: &str| pairs.iter().find(|(n, _)| *n == name).map(|(_, v)| v.to_string());
        let p = Proxies::from_vars(vars(&[("https_proxy", "http://low:1"), ("HTTPS_PROXY", "http://up:2"), ("http_proxy", ""),
                                          ("HTTP_PROXY", "http://plain:3"), ("NO_PROXY", "a.example, .b.example")])).unwrap();
        assert_eq!(p.https.unwrap().authority(), "low:1");
        assert_eq!(p.http.unwrap().authority(), "plain:3", "an empty lower-case variable is not set");
        assert_eq!(p.bypass, ["a.example", ".b.example"]);
        assert_eq!(Proxies::from_vars(|_| None).unwrap(), Proxies::default());
        let e = Proxies::from_vars(vars(&[("HTTPS_PROXY", "ftp://u:pw@h")])).unwrap_err().to_string();
        assert!(e.starts_with("HTTPS_PROXY: ") && !e.contains("pw"), "{e}");
    }

    #[test]
    fn which_address_goes_through_which_proxy() {
        let proxies = Proxies { https: Some(Proxy::parse("http://s:1").unwrap()), http: Some(Proxy::parse("http://p:2").unwrap()),
                                bypass: entries("corp.example,*.internal,10.1.2.3,[::5]") };
        let via = |url: &str| proxies.for_address(&at(url)).map(Proxy::authority);
        assert_eq!(via("https://api.example.com/v1"), Some("s:1".to_string()));
        assert_eq!(via("http://api.example.com/v1"), Some("p:2".to_string()));
        for direct in ["https://localhost:8443", "http://127.0.0.1:8765", "http://[::1]:1", "https://app.localhost",
                       "https://corp.example", "https://git.corp.example", "https://a.b.internal", "http://10.1.2.3:80", "http://[::5]:80"] {
            assert_eq!(via(direct), None, "{direct}");
        }
        assert_eq!(via("https://badcorp.example"), Some("s:1".to_string()), "a lookalike is not the domain");
        assert_eq!(via("http://10.1.2.4"), Some("p:2".to_string()));
        let every = Proxies { bypass: entries("*"), ..proxies.clone() };
        assert_eq!(every.for_address(&at("https://api.example.com")), None);
        let https_only = Proxies { http: None, ..proxies };
        assert_eq!(https_only.for_address(&at("http://api.example.com")), None, "no proxy for that scheme: direct");
    }
}
