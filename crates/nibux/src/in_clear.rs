//! What would travel in clear (L12 review, MINOR-2): the model API key, or an MCP server's headers, sent over plain
//! `http://` to a host that is not this machine. Said once at the session's start, as a warning, never refused: a
//! server on another machine of the person's own network over plain http is a common local setup.
use nibux_mcp::{Config as McpConfig, Spec as McpSpec};

/// One line per secret that would go in clear: the key to the model's server, each MCP server's headers.
pub(crate) fn warnings(base_url: &str, has_key: bool, mcp: &McpConfig) -> Vec<String> {
    let key = remote_plain(base_url).filter(|_| has_key).map(|place| format!(
        "WARNING: the API key goes to {place} over plain http, in clear: anyone on the network path can read it; use \
         https:// if the server offers it"));
    let headers = mcp.servers.iter().filter_map(|entry| match &entry.spec {
        McpSpec::Http { url, headers } if !headers.is_empty() => remote_plain(url).map(|place| format!(
            "WARNING: mcp server {}'s headers go to {place} over plain http, in clear: anyone on the network path can \
             read them; use https:// if the server offers it", entry.name)),
        _ => None,
    });
    key.into_iter().chain(headers).collect()
}

/// The person's hub login (its token, and the code that gets it) sent over plain `http://` to a host that is not this
/// machine: said once by the hub's command, as the API key is.
pub(crate) fn hub_warning(hub: &str) -> Option<String> {
    remote_plain(hub).map(|place| format!(
        "WARNING: your hub login (its token) goes to {place} over plain http, in clear: anyone on the network path can read \
         it; use https:// if the hub offers it"))
}

/// The `host:port` of a plain `http://` URL whose host is not this machine (a loopback address or `localhost`), as
/// written: no lookup.
fn remote_plain(url: &str) -> Option<&str> {
    let (scheme, _) = url.split_once("://")?;
    if !scheme.eq_ignore_ascii_case("http") {
        return None;
    }
    let place = crate::args::server_place(url);
    let host = place.rsplit_once(':').filter(|(h, port)| !h.is_empty() && port.chars().all(|c| c.is_ascii_digit()))
        .map_or(place, |(h, _)| h);
    let bare = host.trim_start_matches('[').trim_end_matches(']');
    let here = host.eq_ignore_ascii_case("localhost") || bare.parse::<std::net::IpAddr>().is_ok_and(|ip| ip.is_loopback());
    (!here).then_some(place)
}

#[cfg(test)]
mod tests {
    use super::*;
    use nibux_mcp::Entry;

    fn http(name: &str, url: &str, headers: bool) -> Entry {
        let headers = if headers { vec![("Authorization".to_string(), "Bearer x".to_string())] } else { Vec::new() };
        Entry { name: name.to_string(), source: "test".to_string(), spec: McpSpec::Http { url: url.to_string(), headers } }
    }

    #[test]
    fn a_key_over_plain_http_to_another_machine_is_said_and_nothing_else() {
        let none = McpConfig::none();
        let said = warnings("http://192.168.1.5:8080/v1", true, &none);
        assert_eq!(said.len(), 1, "{said:?}");
        assert!(said[0].contains("API key") && said[0].contains("192.168.1.5:8080") && said[0].contains("in clear"), "{said:?}");
        for quiet in [("https://api.example/v1", true), ("http://127.0.0.1:8080/v1", true), ("http://localhost:8080/v1", true),
                      ("http://[::1]:8080/v1", true), ("http://192.168.1.5:8080/v1", false), ("HTTPS://api.example/v1", true)] {
            assert!(warnings(quiet.0, quiet.1, &none).is_empty(), "{quiet:?}");
        }
    }

    #[test]
    fn a_hub_login_over_plain_http_to_another_machine_is_said_and_nothing_else() {
        let said = hub_warning("http://hub.example:8080").unwrap();
        assert!(said.contains("hub login") && said.contains("hub.example:8080") && said.contains("in clear"), "{said}");
        for quiet in ["https://neurobrix.org", "http://127.0.0.1:8080", "http://localhost:9", "http://[::1]:9"] {
            assert_eq!(hub_warning(quiet), None, "{quiet}");
        }
    }

    #[test]
    fn an_mcp_servers_headers_over_plain_http_to_another_machine_are_said() {
        let config = McpConfig { servers: vec![http("far", "http://mcp.example:9000/mcp", true), http("near", "http://localhost:9/mcp", true),
                                               http("bare", "http://mcp.example/mcp", false), http("safe", "https://mcp.example/mcp", true)],
                                 ..McpConfig::none() };
        let said = warnings("http://127.0.0.1:8080/v1", true, &config);
        assert_eq!(said.len(), 1, "{said:?}");
        assert!(said[0].contains("mcp server far") && said[0].contains("headers") && said[0].contains("mcp.example:9000"), "{said:?}");
    }
}
