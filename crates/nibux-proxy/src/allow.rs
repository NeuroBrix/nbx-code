//! The allow-list: data the person writes; the proxy only matches against it.
use serde_json::{json, Value};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AllowList(pub Vec<String>);

impl AllowList {
    pub fn none() -> AllowList {
        AllowList(Vec::new())
    }

    /// `{"allow": ["host", "*.domain", …]}`; anything else refused by name with its source.
    pub fn parse(text: &str, source: &str) -> Result<AllowList, String> {
        let doc: Value = serde_json::from_str(text).map_err(|e| format!("{source}: not JSON ({e})"))?;
        let list = doc.get("allow").and_then(Value::as_array)
            .ok_or_else(|| format!("{source}: no list `allow` (the shape is {{\"allow\": [\"pypi.org\", \"*.pythonhosted.org\"]}})"))?;
        list.iter().enumerate().map(|(i, v)| {
            let host = v.as_str().ok_or_else(|| format!("{source}: entry {i} is not a string"))?;
            let bare = host.strip_prefix("*.").unwrap_or(host);
            if bare.is_empty() || bare.contains(['/', ':', ' ', '*']) {
                return Err(format!("{source}: entry {i} {host:?} is not a host or `*.domain`"));
            }
            Ok(host.to_ascii_lowercase())
        }).collect::<Result<Vec<_>, _>>().map(AllowList)
    }

    pub fn then(mut self, other: AllowList) -> AllowList {
        self.0.extend(other.0);
        self
    }

    /// Whether `host` is allowed: an exact entry, or `*.domain` matching a host under that domain (not the domain).
    pub fn allows(&self, host: &str) -> bool {
        let host = host.trim_end_matches('.').to_ascii_lowercase();
        self.0.iter().any(|entry| match entry.strip_prefix("*.") {
            Some(domain) => host.len() > domain.len() + 1 && host.ends_with(domain) && host[..host.len() - domain.len()].ends_with('.'),
            None => *entry == host,
        })
    }

    pub fn to_json(&self) -> Value {
        json!(self.0)
    }
}
