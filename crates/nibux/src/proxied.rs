//! The proxy of nibux's OWN connections, the model's and the HTTP MCP servers' (design page §36): the setting `proxy`
//! (a proxy for both schemes, or `none`) above the person's `HTTPS_PROXY` / `HTTP_PROXY`; `NO_PROXY` reached
//! directly either way. Not the commands' proxy of §22, which the sandbox runs.
use crate::args::Options;
use nibux_tls::{no_proxy_entries, Proxies, Proxy};
use serde_json::{json, Value};

/// The setting `proxy`: unset (the variables decide), `none`, or one proxy.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) enum Choice {
    #[default]
    Environment,
    Off,
    Every(Proxy),
}

/// The setting's value read: `none`, or a proxy's address (refused by name, its credentials unsaid).
pub(crate) fn choice(value: &str) -> Result<Choice, String> {
    if value == "none" {
        return Ok(Choice::Off);
    }
    Proxy::parse(value).map(Choice::Every).map_err(|e| e.to_string())
}

/// The session's proxies, from its options and the process's variables.
pub(crate) fn proxies(options: &Options) -> Result<Proxies, String> {
    of(&options.proxy, |name| std::env::var(name).ok())
}

fn of(choice: &Choice, lookup: impl Fn(&str) -> Option<String>) -> Result<Proxies, String> {
    let bypass = || no_proxy_entries(&lookup("no_proxy").filter(|v| !v.is_empty()).or_else(|| lookup("NO_PROXY")).unwrap_or_default());
    match choice {
        Choice::Environment => Proxies::from_vars(&lookup).map_err(|e| e.to_string()),
        Choice::Off => Ok(Proxies::default()),
        Choice::Every(proxy) => Ok(Proxies::every(proxy.clone(), bypass())),
    }
}

/// What the header keeps: each scheme's proxy as host:port (never its credentials) and where they came from; null
/// when no proxy is in force.
pub(crate) fn recorded(options: &Options) -> Value {
    record(&options.proxy, &proxies(options).unwrap_or_default())
}

fn record(choice: &Choice, proxies: &Proxies) -> Value {
    if proxies.https.is_none() && proxies.http.is_none() {
        return Value::Null;
    }
    let from = if matches!(choice, Choice::Every(_)) { "setting proxy" } else { "HTTPS_PROXY, HTTP_PROXY, NO_PROXY" };
    json!({"https": proxies.https.as_ref().map(Proxy::authority), "http": proxies.http.as_ref().map(Proxy::authority), "from": from})
}

/// The setting as `/config` shows it: host:port only.
pub(crate) fn shown(choice: &Choice) -> String {
    match choice {
        Choice::Environment => "the variables' (HTTPS_PROXY, HTTP_PROXY, NO_PROXY)".to_string(),
        Choice::Off => "none".to_string(),
        Choice::Every(proxy) => format!("http://{}", proxy.authority()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vars(pairs: &'static [(&'static str, &'static str)]) -> impl Fn(&str) -> Option<String> {
        move |name| pairs.iter().find(|(n, _)| *n == name).map(|(_, v)| v.to_string())
    }

    #[test]
    fn the_setting_wins_over_the_variables_and_none_turns_every_proxy_off() {
        let env = vars(&[("HTTPS_PROXY", "http://env:1"), ("no_proxy", "corp.example")]);
        let set = choice("http://u:pw@set:2").unwrap();
        let p = of(&set, &env).unwrap();
        assert_eq!((p.https.as_ref().map(Proxy::authority), p.http.as_ref().map(Proxy::authority)), (Some("set:2".into()), Some("set:2".into())));
        assert_eq!(p.bypass, ["corp.example"], "NO_PROXY still holds under the setting");
        assert_eq!(of(&Choice::Off, &env).unwrap(), Proxies::default());
        assert_eq!(of(&Choice::Environment, &env).unwrap().https.map(|p| p.authority()), Some("env:1".into()));
    }

    #[test]
    fn the_record_and_the_config_say_host_and_port_never_the_credentials() {
        let set = choice("http://u:pw@set:2").unwrap();
        let p = of(&set, vars(&[])).unwrap();
        assert_eq!(record(&set, &p), json!({"https": "set:2", "http": "set:2", "from": "setting proxy"}));
        assert_eq!(record(&Choice::Off, &Proxies::default()), Value::Null);
        assert_eq!(shown(&set), "http://set:2");
        assert!(!format!("{set:?}").contains("pw"));
        let e = choice("https://u:pw@h:443").unwrap_err();
        assert!(e.contains("https:// proxy is not spoken") && !e.contains("pw"), "{e}");
    }
}
