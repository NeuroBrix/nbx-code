//! The macOS driver: a Seatbelt profile built from the policy, applied by `/usr/bin/sandbox-exec`.
//!
//! Known risk, written in the design page: Apple marks `sandbox-exec` deprecated while it is still what ships
//! elsewhere; if it goes, the same profile is applied through the sandbox API by this module, contract unchanged.
//! In a profile the LAST matching rule wins: the order of the sections below is the policy.
use crate::{Level, Network, Policy};
use std::path::Path;

const SANDBOX_EXEC: &str = "/usr/bin/sandbox-exec";

/// The command line that runs `command` confined by `policy`.
pub(crate) fn argv(command: &str, policy: &Policy, scratch: &Path) -> Vec<String> {
    let define = |name: &str, path: &Path| format!("{name}={}", path.display());
    [SANDBOX_EXEC.to_string(), "-p".to_string(), profile(policy),
         "-D".to_string(), define("PROJECT", &policy.project),
         "-D".to_string(), define("HOME", &policy.home),
         "-D".to_string(), define("SCRATCH", scratch)]
        .into_iter()
        .chain(policy.opened.iter().enumerate().flat_map(|(i, f)| ["-D".to_string(), define(&format!("OPENED{i}"), f)]))
        .chain(["/bin/sh".to_string(), "-c".to_string(), command.to_string()])
        .collect()
}

/// The profile's text. Paths arrive as parameters (PROJECT, HOME, SCRATCH), never pasted into the text.
pub(crate) fn profile(policy: &Policy) -> String {
    let mut p = String::from(BASE);
    p.push_str(&reads(policy));
    p.push_str(&writes(policy));
    match (policy.network, &policy.proxy) {
        (Network::Open, _) => p.push_str("(allow network*)\n"),
        // the proxy alone: a program that ignores the proxy variables reaches nothing
        (Network::Proxy, Some(place)) => p.push_str(&format!("(allow network-outbound (remote ip \"localhost:{}\"))\n", place.port)),
        _ => {}
    }
    p
}

/// Nothing is allowed unless a rule says so; a process may run programs, fork, and signal its own kind.
const BASE: &str = "(version 1)\n(deny default)\n(allow process-exec*)\n(allow process-fork)\n\
(allow signal (target same-sandbox))\n(allow sysctl-read)\n\
(allow file-write-data (literal \"/dev/null\") (literal \"/dev/tty\") (literal \"/dev/dtracehelper\"))\n\
(allow file-ioctl (literal \"/dev/null\") (literal \"/dev/tty\"))\n";

/// Reads: everywhere; not the person's folders, nor (network opened) the home; then the project, the scratch
/// directory and the folders the person opened are readable again; last, so that nothing above re-opens them, the
/// home's secrets and the project's secret files.
fn reads(policy: &Policy) -> String {
    let mut p = String::from("(allow file-read*)\n");
    if policy.network.reaches_out() {
        p.push_str("(deny file-read* (subpath (param \"HOME\")))\n");
    }
    for folder in &policy.home_personal {
        p.push_str(&format!("(deny file-read* (subpath (string-append (param \"HOME\") \"/{folder}\")))\n"));
    }
    p.push_str("(allow file-read* (subpath (param \"PROJECT\")) (subpath (param \"SCRATCH\")))\n");
    for (i, _) in policy.opened.iter().enumerate() {
        p.push_str(&format!("(allow file-read* (subpath (param \"OPENED{i}\")))\n"));
    }
    for secret in &policy.home_secrets {
        p.push_str(&format!("(deny file-read* (subpath (string-append (param \"HOME\") \"/{secret}\")))\n"));
    }
    for name in &policy.project_secrets {
        p.push_str(&format!(
            "(deny file-read* (regex (string-append \"^\" (regex-quote (param \"PROJECT\")) \"/(.*/)?{}$\")))\n",
            name.replace('\\', "\\\\")));
    }
    p
}

/// Writes: the scratch directory; at the project level the project too, less what is read-only inside it.
fn writes(policy: &Policy) -> String {
    let mut p = String::from("(allow file-write* (subpath (param \"SCRATCH\")))\n");
    if policy.level == Level::Project {
        p.push_str("(allow file-write* (subpath (param \"PROJECT\")))\n");
        for name in &policy.project_read_only {
            p.push_str(&format!("(deny file-write* (subpath (string-append (param \"PROJECT\") \"/{name}\")))\n"));
        }
    }
    p
}
