//! A model's container as the hub hands it out: the signed link to its `.nbx` file (`GET
//! /api/models/{org}/{name}/download`), and the licence the person accepts first (`/accept-license`: read with GET,
//! recorded with POST `{"accept": true}`). Every answer read exactly as the hub publishes it: an unknown field, a
//! field of another type, a file name that is not a plain `.nbx` name, are refused by name.
use crate::client::{missing, only, refused, text};
use crate::http::Answer;
use crate::{Expiry, Hub, HubError, Token};
use serde_json::{json, Value};

/// What the download asks gives: the link, or the licence to accept first.
#[derive(Debug, Clone, PartialEq)]
pub enum Download {
    Ready(Container),
    /// `403 license_not_accepted` (the hub's one spelling: any other is a refusal nibux does not know): the person's
    /// account has not accepted the model's licence.
    LicenceNotAccepted,
}

/// The link to a model's file and what the hub says of it.
#[derive(Debug, Clone, PartialEq)]
pub struct Container {
    /// Signed, short-lived, on another host than the hub's (no token is ever sent there).
    pub url: String,
    /// A plain `.nbx` file name (`plain_file_name`): what nibux names the file, never a path.
    pub file_name: String,
    /// The file's sha256 in lowercase hexadecimal, as the hub states it: required, a file is only fetched to be verified.
    pub sha256: String,
    pub deprecation: Option<Deprecation>,
}

/// A model the hub marks deprecated: why (when it says) and since when.
#[derive(Debug, Clone, PartialEq)]
pub struct Deprecation {
    pub reason: Option<String>,
    pub since: Expiry,
}

/// A model's licence as the hub states it: its id, its name, its page (each null when the hub has none), and whether
/// the person's account accepted it.
#[derive(Debug, Clone, PartialEq)]
pub struct Licence {
    pub id: Option<String>,
    pub name: Option<String>,
    pub url: Option<String>,
    pub accepted: bool,
}

/// Whether `slug` is a model's `org/name` as nibux puts it in an address and on the engine's command line: two parts,
/// each letters, digits, `.`, `_` or `-`, neither starting with `.` (no `..`, nothing the path or the query would read)
/// nor with `-` (`dashed`).
pub fn plain_slug(slug: &str) -> bool {
    let part = |p: &str| !p.is_empty() && !p.starts_with('.') && p.chars().all(|c| c.is_ascii_alphanumeric() || "._-".contains(c));
    !dashed(slug) && matches!(slug.split_once('/'), Some((org, name)) if part(org) && part(name))
}

/// Whether `slug`'s org or name starts with `-`: on a command line it would read as an option (`neurobrix import`).
pub fn dashed(slug: &str) -> bool {
    slug.split('/').any(|part| part.starts_with('-'))
}

/// Whether `name` is a plain `.nbx` file name: letters, digits, `.`, `_`, `+` or `-`, not starting with `.`, ending with
/// `.nbx` after a name — no separator of any system, no `..`, no drive, nothing a terminal would read, and no name
/// Windows reads as a device (`device_name`), on every system: a file name is valid everywhere or nowhere.
pub fn plain_file_name(name: &str) -> bool {
    let allowed = name.chars().all(|c| c.is_ascii_alphanumeric() || "._+-".contains(c));
    allowed && !name.starts_with('.') && name.len() <= 255 && name.strip_suffix(".nbx").is_some_and(|stem| !stem.is_empty())
        && !device_name(name)
}

/// Whether Windows reads `name` as a device rather than a file: its stem before the first dot is, in any case, `CON`,
/// `PRN`, `AUX`, `NUL`, or `COM` or `LPT` followed by one digit `0`-`9` or one of the superscripts `¹` `²` `³`, which
/// Windows reserves the same way (`nul.nbx` and `COM1.model.nbx` are devices there).
pub fn device_name(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or_default().to_ascii_uppercase();
    if ["CON", "PRN", "AUX", "NUL"].contains(&stem.as_str()) {
        return true;
    }
    let numbered = stem.strip_prefix("COM").or_else(|| stem.strip_prefix("LPT"));
    let mut rest = numbered.unwrap_or_default().chars();
    numbered.is_some() && matches!((rest.next(), rest.next()), (Some('0'..='9' | '\u{b9}' | '\u{b2}' | '\u{b3}'), None))
}

impl Hub {
    /// The link to `slug`'s file (`GET /api/models/{slug}/download`), or `LicenceNotAccepted`. A model withdrawn
    /// (`403 model_hidden`) is refused with why and since when; the others with the hub's `error: message`.
    pub fn download(&self, token: &Token, slug: &str) -> Result<Download, HubError> {
        let answer = self.call("GET", &path(slug, "download")?, None, Some(token))?;
        match (answer.status, answer.json()["error"].as_str()) {
            (403, Some("license_not_accepted")) => return Ok(Download::LicenceNotAccepted),
            (403, Some("model_hidden")) => return Err(hidden(&answer)),
            _ => {}
        }
        container(&self.accepted(answer)?).map(Download::Ready)
    }

    /// `slug`'s licence and whether the person accepted it (`GET /api/models/{slug}/accept-license`).
    pub fn licence(&self, token: &Token, slug: &str) -> Result<Licence, HubError> {
        let v = self.accepted(self.call("GET", &path(slug, "accept-license")?, None, Some(token))?)?;
        const WHAT: &str = "the licence";
        only(&v, WHAT, &["license", "name", "url", "accepted"])?;
        let maybe = |key: &str| match &v[key] {
            Value::Null if v.get(key).is_some() => Ok(None),
            Value::String(text) => Ok(Some(text.clone())),
            _ => Err(missing(WHAT, &format!("{key} (a string or null)"))),
        };
        let accepted = v["accepted"].as_bool().ok_or_else(|| missing(WHAT, "accepted (true or false)"))?;
        Ok(Licence { id: maybe("license")?, name: maybe("name")?, url: maybe("url")?, accepted })
    }

    /// The person's acceptance of `slug`'s licence recorded on the hub (`POST /api/models/{slug}/accept-license` with
    /// exactly `{"accept": true}`; the hub answers `{"accepted": true}`).
    pub fn accept_licence(&self, token: &Token, slug: &str) -> Result<(), HubError> {
        let answer = self.call("POST", &path(slug, "accept-license")?, Some(&json!({"accept": true})), Some(token))?;
        let v = self.accepted(answer)?;
        only(&v, "the licence's acceptance", &["accepted"])?;
        match v["accepted"].as_bool() {
            Some(true) => Ok(()),
            _ => Err(missing("the licence's acceptance", "accepted: true")),
        }
    }
}

/// `/api/models/{slug}/{what}`, for a slug that is one (`plain_slug`).
fn path(slug: &str, what: &str) -> Result<String, HubError> {
    if !plain_slug(slug) {
        return Err(HubError::Address(format!("{:?} is not a model's org/name", crate::plain(slug))));
    }
    Ok(format!("/api/models/{slug}/{what}"))
}

/// `403 model_hidden`: the hub's words, why and since when.
fn hidden(answer: &Answer) -> HubError {
    let v = answer.json();
    let mut error = refused(403, answer);
    if let HubError::Refused { said, .. } = &mut error {
        if let Some(reason) = v["reason"].as_str() {
            said.push_str(&format!(" (reason: {})", crate::scrub(&crate::plain(reason))));
        }
        if let Some(since) = v["since"].as_str() {
            said.push_str(&format!(" (since {})", crate::scrub(&crate::plain(since))));
        }
    }
    error
}

/// The download's answer: `url`, `fileName`, `sha256` (required: nibux fetches only a file it can verify), and
/// `deprecation` when the hub gives it; no other field.
fn container(v: &Value) -> Result<Container, HubError> {
    const WHAT: &str = "the download";
    only(v, WHAT, &["url", "fileName", "sha256", "deprecation"])?;
    let (url, file_name) = (text(v, WHAT, "url")?, text(v, WHAT, "fileName")?);
    if device_name(&file_name) {
        return Err(HubError::Protocol(format!("the hub's fileName {} is a name Windows reserves for a device (CON, PRN, AUX, \
                                               NUL, COM0-9, LPT0-9, before the first dot): refused on every system, nothing \
                                               is fetched", nibux_trust::safe(&file_name))));
    }
    if !plain_file_name(&file_name) {
        return Err(HubError::Protocol(format!("the hub's fileName {} is not a plain .nbx file name (letters, digits, . _ + -, \
                                               ending with .nbx, no folder): nothing is fetched", nibux_trust::safe(&file_name))));
    }
    let sha256 = match v.get("sha256") {
        Some(Value::String(hex)) if hex.len() == 64 && hex.chars().all(|c| c.is_ascii_hexdigit()) => hex.to_ascii_lowercase(),
        _ => return Err(HubError::Protocol("the download the hub gave has no sha256 (64 hexadecimal digits) for the file: nibux \
                                            fetches only a file it can verify, and nothing is fetched".to_string())),
    };
    let deprecation = match v.get("deprecation") {
        None => None,
        Some(d) => Some(deprecation(d)?),
    };
    Ok(Container { url, file_name, sha256, deprecation })
}

fn deprecation(v: &Value) -> Result<Deprecation, HubError> {
    const WHAT: &str = "the deprecation";
    only(v, WHAT, &["reason", "since"])?;
    let reason = match &v["reason"] {
        Value::Null if v.get("reason").is_some() => None,
        Value::String(reason) => Some(reason.clone()),
        _ => return Err(missing(WHAT, "reason (a string or null)")),
    };
    let since = v["since"].as_str().and_then(Expiry::parse).ok_or_else(|| missing(WHAT, "since (RFC 3339 UTC, as 2026-12-31T15:06:46.357Z)"))?;
    Ok(Deprecation { reason, since })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_slug_is_org_slash_name_and_nothing_a_path_or_a_query_would_read() {
        for slug in ["acme/coder-7b", "Qwen/Qwen2.5-Coder-7B-Instruct", "openbmb/MiniCPM-o-4_5"] {
            assert!(plain_slug(slug), "{slug}");
        }
        for slug in ["coder", "a/b/c", "../x", "acme/..", "acme/.x", "/x", "acme/", "acme/coder?x=1", "acme/co der", "acme/c%2e"] {
            assert!(!plain_slug(slug), "{slug}");
        }
    }

    #[test]
    fn a_slug_whose_org_or_name_starts_with_a_dash_is_not_one() {
        for slug in ["-x/y", "acme/-y", "-/y", "acme/-", "--registry/x"] {
            assert!(!plain_slug(slug), "{slug}");
        }
        assert!(plain_slug("acme/coder-7b-"), "a dash inside or at the end is the name's");
    }

    #[test]
    fn a_file_name_windows_reads_as_a_device_is_not_a_plain_name_on_any_system() {
        for name in ["nul.nbx", "NUL.nbx", "Con.nbx", "prn.nbx", "AUX.nbx", "com0.nbx", "COM1.model.nbx", "com9.nbx", "lpt0.nbx",
                     "LPT9.x.nbx", "COM\u{b9}.nbx", "lpt\u{b2}.nbx", "Com\u{b3}.nbx"] {
            assert!(!plain_file_name(name), "{name:?}");
        }
        for name in ["null.nbx", "con-7b.nbx", "com10.nbx", "lpt.nbx", "aux1.nbx", "my.nul.nbx", "console.nbx"] {
            assert!(plain_file_name(name), "{name:?}: not a device name");
        }
    }

    #[test]
    fn a_download_without_the_hubs_sha256_is_refused_by_name() {
        let e = container(&json!({"url": "https://cdn.example/f", "fileName": "coder.nbx"})).unwrap_err().to_string();
        assert!(e.contains("sha256"), "{e}");
    }

    #[test]
    fn a_file_name_is_a_plain_nbx_name() {
        for name in ["coder-7b.nbx", "Qwen2.5-Coder_20261101.nbx", "a+b.nbx"] {
            assert!(plain_file_name(name), "{name}");
        }
        for name in ["../coder.nbx", "sub/coder.nbx", "sub\\coder.nbx", "coder.zip", ".nbx", "..", "/tmp/coder.nbx", "C:coder.nbx",
                     "co\u{0}der.nbx", ".hidden.nbx", "coder.nbx ", "coder.NBX", "", "é.nbx"] {
            assert!(!plain_file_name(name), "{name:?}");
        }
        assert!(!plain_file_name(&format!("{}.nbx", "a".repeat(252))));
    }

    #[test]
    fn the_download_is_read_exactly_as_the_hub_publishes_it() {
        let sha = "E6E01BFC6DDB941D73F0B32474103C52B1B08839E99F54FFF4A0DA61D81F1659";
        let full = json!({"url": "https://cdn.example/f?sig=1", "fileName": "coder.nbx", "sha256": sha,
                          "deprecation": {"reason": null, "since": "2026-11-01T00:00:00.000Z"}});
        let c = container(&full).unwrap();
        assert_eq!((c.sha256.as_str(), c.deprecation.as_ref().map(|d| d.reason.clone())), (sha.to_ascii_lowercase().as_str(), Some(None)));
        for (bad, said) in [(json!({"url": "u", "fileName": "coder.nbx", "size": 1}), "a field nibux does not know: size"),
                            (json!({"url": "u", "fileName": "coder.nbx", "sha256": null}), "sha256"),
                            (json!({"url": "u", "fileName": "coder.nbx", "sha256": "abc"}), "sha256"),
                            (json!({"fileName": "coder.nbx"}), "no url"),
                            (json!({"url": "u", "fileName": "../coder.nbx"}), "fileName"),
                            (json!({"url": "u", "fileName": "coder.nbx", "sha256": sha, "deprecation": {"reason": null, "since": "2026-11-01"}}), "since"),
                            (json!({"url": "u", "fileName": "coder.nbx", "sha256": sha, "deprecation": {"since": "2026-11-01T00:00:00.000Z"}}), "reason")] {
            let e = container(&bad).unwrap_err().to_string();
            assert!(e.contains(said), "{bad}: {e}");
        }
    }
}
