//! An HTTP server's connection under the session's network (review finding M9-1, design page §35): the machine's own address is
//! always reached; another one only when the network is open, or through the allow-list of `--network proxy` — the
//! proxy's own matcher (`nibux_proxy::AllowList::allows`), never a copy.
use nibux_proxy::AllowList;
use std::net::IpAddr;

/// The session's network, as nibux's own MCP connections obey it.
#[derive(Debug, Clone, Default)]
pub enum Gate {
    /// `--network none` (the default): this machine only.
    #[default]
    Isolated,
    /// `--network proxy`: this machine, and the hosts of the allow-list (`~/.nibux/network.json`, the project's).
    Proxy(AllowList),
    /// Every host.
    Open,
}

/// One connection to a host that is not this machine: the server, the host as written, the port, and the verdict.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Contact {
    pub server: String,
    pub host: String,
    pub port: u16,
    pub allowed: bool,
}

impl Contact {
    /// One line, as a proxied connection is shown in a call's result.
    pub fn line(&self) -> String {
        let verdict = if self.allowed { "allowed" } else { "REFUSED (not in the allow-list)" };
        format!("[network] {}:{} {verdict} (nibux's own connection to mcp server {})", self.host, self.port, self.server)
    }
}

impl Gate {
    /// None for this machine's own address (a loopback one: always reached, not recorded); otherwise whether the
    /// network lets `host` be reached. `at` is None for a host reached through the person's proxy: it resolves the
    /// name, so the name alone is judged (this machine is never proxied).
    pub(crate) fn judge(&self, host: &str, at: Option<IpAddr>) -> Option<bool> {
        if at.is_some_and(|ip| ip.is_loopback()) {
            return None;
        }
        Some(match self {
            Gate::Isolated => false,
            Gate::Proxy(allow) => allow.allows(host),
            Gate::Open => true,
        })
    }

    /// Why `host:port` (at `at`, or through the proxy) is refused, and the way to reach it.
    pub(crate) fn refusal(&self, host: &str, port: u16, at: Option<IpAddr>) -> String {
        let at = at.map_or("through the proxy".to_string(), |ip| ip.to_string());
        let place = format!("{host}:{port} ({at}) is not on this machine");
        match self {
            Gate::Proxy(_) => format!("{place}, and {host:?} is not in the network's allow-list; to reach it, add it to \
                                       ~/.nibux/network.json or the project's .nibux/network.json"),
            _ => format!("{place}, and the network is closed (--network none); to reach it: --network proxy, with \
                          {host:?} in ~/.nibux/network.json or the project's .nibux/network.json"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ip(text: &str) -> Option<IpAddr> {
        Some(text.parse().unwrap())
    }

    #[test]
    fn this_machine_is_always_reached_another_host_by_the_level() {
        let allow = AllowList::parse(r#"{"allow": ["mcp.example.com", "*.corp.example"]}"#, "test").unwrap();
        for gate in [Gate::Isolated, Gate::Proxy(allow.clone()), Gate::Open] {
            assert_eq!(gate.judge("localhost", ip("127.0.0.1")), None);
            assert_eq!(gate.judge("localhost", ip("::1")), None);
            assert_eq!(gate.judge("127.0.1.1", ip("127.0.1.1")), None);
        }
        assert_eq!(Gate::Isolated.judge("mcp.example.com", ip("192.0.2.7")), Some(false));
        assert_eq!(Gate::Isolated.judge("169.254.169.254", ip("169.254.169.254")), Some(false));
        assert_eq!(Gate::Open.judge("anything.example", ip("192.0.2.7")), Some(true));
        let proxy = Gate::Proxy(allow);
        assert_eq!(proxy.judge("mcp.example.com", ip("192.0.2.7")), Some(true));
        assert_eq!(proxy.judge("tools.corp.example", ip("10.0.0.2")), Some(true));
        assert_eq!(proxy.judge("evilmcp.example.com", ip("192.0.2.8")), Some(false), "the proxy's matcher: a lookalike refused");
    }

    #[test]
    fn a_refusal_says_the_host_and_the_way() {
        let closed = Gate::Isolated.refusal("mcp.example.com", 443, ip("192.0.2.7"));
        assert!(closed.contains("mcp.example.com:443 (192.0.2.7) is not on this machine") && closed.contains("--network proxy")
                && closed.contains("network.json"), "{closed}");
        let listed = Gate::Proxy(AllowList::none()).refusal("mcp.example.com", 443, ip("192.0.2.7"));
        assert!(listed.contains("not in the network's allow-list") && listed.contains("~/.nibux/network.json"), "{listed}");
        assert!(Gate::Isolated.refusal("mcp.example.com", 443, None).contains("mcp.example.com:443 (through the proxy)"));
    }

    #[test]
    fn a_host_reached_through_the_proxy_is_judged_by_its_name() {
        let allow = AllowList::parse(r#"{"allow": ["mcp.example.com"]}"#, "test").unwrap();
        assert_eq!(Gate::Isolated.judge("mcp.example.com", None), Some(false));
        assert_eq!(Gate::Proxy(allow.clone()).judge("mcp.example.com", None), Some(true));
        assert_eq!(Gate::Proxy(allow).judge("evilmcp.example.com", None), Some(false));
    }
}
