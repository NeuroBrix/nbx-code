//! The child's environment: the parent's, less the secrets, with the private temporary directory.
use crate::Policy;
use std::path::Path;

/// The variables every common tool reads for its proxy (design page §22).
const PROXY_VARS: [&str; 6] = ["HTTP_PROXY", "HTTPS_PROXY", "ALL_PROXY", "http_proxy", "https_proxy", "all_proxy"];

/// Variables as (name, value).
pub(crate) type Pairs = Vec<(String, String)>;

/// (the child's environment, the variables stripped from it).
pub(crate) fn for_child(parent: &[(String, String)], policy: &Policy, scratch: &Path) -> (Pairs, Pairs) {
    let (stripped, mut kept): (Vec<_>, Vec<_>) = parent.iter().cloned().partition(|(name, _)| policy.strips(name));
    kept.retain(|(name, _)| name != "TMPDIR");
    kept.push(("TMPDIR".to_string(), scratch.display().to_string()));
    // The person's own proxy settings never reach a command (they may carry credentials, and they name a way out the
    // sandbox does not grant): with the network isolated there is no way out; with the proxy, only nibux's local one.
    kept.retain(|(name, _)| !PROXY_VARS.contains(&name.as_str()) && name != "NO_PROXY" && name != "no_proxy");
    if let Some(place) = &policy.proxy {
        let url = format!("http://127.0.0.1:{}", place.port);
        kept.extend(PROXY_VARS.iter().map(|v| (v.to_string(), url.clone())));
    }
    (kept, stripped)
}
