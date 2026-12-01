//! An address as the clients write it: `http://host:port/path` or `https://host:port/path`.
use crate::TlsError;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scheme {
    Http,
    Https,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Address {
    pub scheme: Scheme,
    /// The host as written, without the brackets of an IPv6 address.
    pub host: String,
    /// The port written, or the scheme's (80, 443).
    pub port: u16,
    /// The path, starting with `/` (`/` when none is written).
    pub path: String,
}

impl Address {
    pub fn parse(url: &str) -> Result<Address, TlsError> {
        let (scheme, rest) = if let Some(rest) = url.strip_prefix("https://") {
            (Scheme::Https, rest)
        } else if let Some(rest) = url.strip_prefix("http://") {
            (Scheme::Http, rest)
        } else {
            return Err(TlsError::Address(format!("{url:?} is not an http:// or https:// address")));
        };
        let (authority, path) = rest.split_once('/').unwrap_or((rest, ""));
        let (host, port) = split_port(authority);
        let default = if scheme == Scheme::Https { 443 } else { 80 };
        let port = match port {
            Some(port) => port.parse::<u16>().map_err(|_| TlsError::Address(format!("{url:?}: {port:?} is not a port")))?,
            None => default,
        };
        if host.is_empty() {
            return Err(TlsError::Address(format!("{url:?} names no host")));
        }
        Ok(Address { scheme, host: host.to_string(), port, path: format!("/{path}") })
    }

    /// `host:port` as a `Host` header and a message say it (an IPv6 host in brackets).
    pub fn authority(&self) -> String {
        if self.host.contains(':') { format!("[{}]:{}", self.host, self.port) } else { format!("{}:{}", self.host, self.port) }
    }

    /// The address without its path: `https://host:port`.
    pub fn origin(&self) -> String {
        let scheme = if self.scheme == Scheme::Https { "https" } else { "http" };
        format!("{scheme}://{}", self.authority())
    }
}

/// (host, port) of `host`, `host:port`, `[v6]` or `[v6]:port`.
fn split_port(authority: &str) -> (&str, Option<&str>) {
    if let Some(rest) = authority.strip_prefix('[') {
        let (host, after) = rest.split_once(']').unwrap_or((rest, ""));
        return (host, after.strip_prefix(':'));
    }
    match authority.rsplit_once(':') {
        Some((host, port)) => (host, Some(port)),
        None => (authority, None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_address_is_read_with_its_scheme_default_port_and_path() {
        let a = Address::parse("https://api.example.com/v1").unwrap();
        assert_eq!((a.scheme, a.host.as_str(), a.port, a.path.as_str()), (Scheme::Https, "api.example.com", 443, "/v1"));
        let a = Address::parse("http://127.0.0.1:8765").unwrap();
        assert_eq!((a.scheme, a.port, a.path.as_str(), a.origin()), (Scheme::Http, 8765, "/", "http://127.0.0.1:8765".to_string()));
        let a = Address::parse("https://[::1]:9443/mcp").unwrap();
        assert_eq!((a.host.as_str(), a.port, a.authority()), ("::1", 9443, "[::1]:9443".to_string()));
    }

    #[test]
    fn an_address_of_another_scheme_no_host_or_a_bad_port_is_refused_by_name() {
        for (url, said) in [("ftp://x/", "not an http:// or https:// address"), ("127.0.0.1:80", "not an http:// or https://"),
                            ("https:///v1", "names no host"), ("http://h:port/", "\"port\" is not a port")] {
            let e = Address::parse(url).unwrap_err().to_string();
            assert!(e.contains(said), "{url}: {e}");
        }
    }
}
