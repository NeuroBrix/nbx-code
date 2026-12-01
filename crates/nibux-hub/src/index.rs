//! The package index, as the update check asks it (`nibux update`, and once a day in the background): one GET of the
//! JSON of the project `nbx-code` (`https://pypi.org/pypi/nbx-code/json` by default), nothing sent but the request
//! itself and a plain `User-Agent: nibux/<version>`. Versions are those of PEP 440, compared as pip compares them;
//! nibux's own is Cargo's, spelled as the wheel spells it (`0.1.0-dev0` is `0.1.0.dev0`).
use crate::http;
use crate::HubError;
use nibux_tls::{Address, Tls};
use std::cmp::Ordering;
use std::fmt;

/// The index asked when the person names none (setting `update_index`).
pub const DEFAULT_INDEX: &str = "https://pypi.org";

/// The project whose latest version is asked: the wheel that carries `nibux`.
pub const PROJECT: &str = "nbx-code";

/// The most characters of a version said by an index: anything longer is not one.
const LONGEST: usize = 64;

/// nibux's version as the wheel and the index spell it (PEP 440).
pub fn version() -> String {
    let cargo = env!("CARGO_PKG_VERSION");
    Version::parse(cargo).map_or_else(|| cargo.to_string(), |v| v.to_string())
}

/// A version of PEP 440: `[N!]N(.N)*[{a|b|rc}N][.postN][.devN]`, a local part (`+…`) left aside.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Version {
    epoch: u64,
    release: Vec<u64>,
    /// (0 alpha, 1 beta, 2 release candidate; its number).
    pre: Option<(u8, u64)>,
    post: Option<u64>,
    dev: Option<u64>,
}

impl Version {
    /// The version written `text`, in any of PEP 440's spellings (`1.0-RC.1`, `v1.0.post2`, Cargo's `0.1.0-dev0`);
    /// `None` when it is not one.
    pub fn parse(text: &str) -> Option<Version> {
        let lower = text.trim().to_ascii_lowercase();
        let public = lower.split('+').next().unwrap_or_default();
        let public = public.strip_prefix('v').unwrap_or(public);
        let (epoch, rest) = match public.split_once('!') {
            Some((epoch, rest)) => (epoch.parse().ok()?, rest),
            None => (0, public),
        };
        let end = rest.find(|c: char| !(c.is_ascii_digit() || c == '.')).unwrap_or(rest.len());
        let (head, rest) = rest.split_at(end);
        let numbers = head.strip_suffix('.').unwrap_or(head);              // the `.` of `1.0.dev0` belongs to `dev0`
        let release = numbers.split('.').map(|n| n.parse::<u64>().ok()).collect::<Option<Vec<u64>>>()?;
        let mut version = Version { epoch, release, pre: None, post: None, dev: None };
        let segments = if numbers.len() < head.len() { format!(".{rest}") } else { rest.to_string() };
        version.segments(&segments)?;
        Some(version)
    }

    /// The segments after the release (`a1`, `.post2`, `-dev0`), each at most once, in PEP 440's order.
    fn segments(&mut self, mut rest: &str) -> Option<()> {
        while !rest.is_empty() {
            let separated = rest.starts_with(['.', '-', '_']);
            if separated {
                rest = &rest[1..];
            }
            let word_end = rest.find(|c: char| !c.is_ascii_alphabetic()).unwrap_or(rest.len());
            let (word, after) = rest.split_at(word_end);
            let after = after.strip_prefix(['.', '-', '_']).filter(|a| a.starts_with(|c: char| c.is_ascii_digit())).unwrap_or(after);
            let digits_end = after.find(|c: char| !c.is_ascii_digit()).unwrap_or(after.len());
            let (digits, next) = after.split_at(digits_end);
            let number = if digits.is_empty() { 0 } else { digits.parse().ok()? };
            match word {
                "a" | "alpha" if self.pre.is_none() && self.post.is_none() && self.dev.is_none() => self.pre = Some((0, number)),
                "b" | "beta" if self.pre.is_none() && self.post.is_none() && self.dev.is_none() => self.pre = Some((1, number)),
                "rc" | "c" | "pre" | "preview" if self.pre.is_none() && self.post.is_none() && self.dev.is_none() => self.pre = Some((2, number)),
                "post" | "rev" | "r" if self.post.is_none() && self.dev.is_none() => self.post = Some(number),
                "" if separated && !digits.is_empty() && self.post.is_none() && self.dev.is_none() => self.post = Some(number),   // `1.0-1`
                "dev" if self.dev.is_none() => self.dev = Some(number),
                _ => return None,
            }
            rest = next;
        }
        Some(())
    }

    /// Whether this version is a pre-release or a development release.
    pub fn is_pre(&self) -> bool {
        self.pre.is_some() || self.dev.is_some()
    }

    /// The release without its trailing zeros (`1.0.0` and `1` are one release).
    fn release_key(&self) -> &[u64] {
        let end = self.release.iter().rposition(|n| *n != 0).map_or(0, |i| i + 1);
        &self.release[..end]
    }

    /// PEP 440's order after the release: a development release of a final comes before its pre-releases, a
    /// pre-release before the final, the final before its post-releases; a `.devN` before what it develops.
    fn key(&self) -> ((u8, u8, u64), Option<u64>, (u8, u64)) {
        let pre = match (self.pre, self.post, self.dev) {
            (Some((kind, n)), _, _) => (1, kind, n),
            (None, None, Some(_)) => (0, 0, 0),
            _ => (2, 0, 0),
        };
        let dev = self.dev.map_or((1, 0), |n| (0, n));
        (pre, self.post, dev)
    }
}

impl Ord for Version {
    fn cmp(&self, other: &Version) -> Ordering {
        self.epoch.cmp(&other.epoch).then_with(|| self.release_key().cmp(other.release_key())).then_with(|| self.key().cmp(&other.key()))
    }
}

impl PartialOrd for Version {
    fn partial_cmp(&self, other: &Version) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// The normal spelling (`1!2.0rc1.post3.dev4`).
impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.epoch != 0 {
            write!(f, "{}!", self.epoch)?;
        }
        let release: Vec<String> = self.release.iter().map(u64::to_string).collect();
        write!(f, "{}", release.join("."))?;
        if let Some((kind, n)) = self.pre {
            write!(f, "{}{n}", ["a", "b", "rc"][usize::from(kind)])?;
        }
        if let Some(n) = self.post {
            write!(f, ".post{n}")?;
        }
        if let Some(n) = self.dev {
            write!(f, ".dev{n}")?;
        }
        Ok(())
    }
}

/// The latest version of `nbx-code` the index at `index` lists (its JSON's `info.version`), or why it is not known,
/// in words that name the index.
pub fn latest(index: &str, tls: &Tls) -> Result<Version, String> {
    let address = Address::parse(index).map_err(|e| format!("update_index: {e}"))?;
    let name = http::name_of(&address);
    let answer = http::request(&address, tls, "GET", &format!("/pypi/{PROJECT}/json"), None, None).map_err(|e| match e {
        HubError::Unreached { why, .. } => format!("the package index {name} could not be reached: {why}"),
        other => format!("the package index {name}: {other}"),
    })?;
    match answer.status {
        200 => {}
        404 => return Err(format!("{PROJECT} is not on the package index {name}")),
        status => return Err(format!("the package index {name} answered {status}")),
    }
    let said = answer.json()["info"]["version"].as_str().map(str::to_string)
        .ok_or_else(|| format!("the package index {name} gave no version of {PROJECT}"))?;
    let shown = crate::plain(&said.chars().take(LONGEST).collect::<String>());
    Version::parse(&said).filter(|_| said.len() <= LONGEST)
        .ok_or_else(|| format!("the package index {name} gave {shown:?} as the version of {PROJECT}: not a version"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(text: &str) -> Version {
        Version::parse(text).unwrap_or_else(|| panic!("{text} is a version"))
    }

    #[test]
    fn cargos_version_is_spelled_as_the_wheel_spells_it() {
        for (cargo, wheel) in [("0.1.0-dev0", "0.1.0.dev0"), ("0.2.0-rc.1", "0.2.0rc1"), ("1.0.0-alpha.2", "1.0.0a2"),
                               ("1.0.0-beta3", "1.0.0b3"), ("1.2.3", "1.2.3")] {
            assert_eq!(v(cargo).to_string(), wheel, "{cargo}");
        }
        assert!(!version().contains('-'), "{}", version());
    }

    #[test]
    fn the_spellings_of_pep_440_are_read_and_said_in_the_normal_form() {
        for (text, normal) in [("1.0", "1.0"), ("v1.0.0", "1.0.0"), ("1.0-RC.1", "1.0rc1"), ("1.0c1", "1.0rc1"), ("1.0.post2", "1.0.post2"),
                               ("1.0-1", "1.0.post1"), ("1!2.0a1.dev3", "1!2.0a1.dev3"), ("1.0+local.7", "1.0"), ("1.0.dev", "1.0.dev0")] {
            assert_eq!(v(text).to_string(), normal, "{text}");
        }
        for text in ["", "x", "1.0.x", "1..0", "1.0a1a2", "1.0.dev1.post1", "1.0 rc1"] {
            assert!(Version::parse(text).is_none(), "{text:?} is not a version");
        }
    }

    #[test]
    fn versions_are_ordered_as_pip_orders_them() {
        let ordered = ["0.1.0.dev0", "0.1.0a1.dev1", "0.1.0a1", "0.1.0b2", "0.1.0rc1", "0.1.0", "0.1.0.post1.dev0", "0.1.0.post1",
                       "0.1.1", "0.2", "1.0", "1!0.1"];
        for pair in ordered.windows(2) {
            assert!(v(pair[0]) < v(pair[1]), "{} < {}", pair[0], pair[1]);
        }
        assert_eq!(v("1.0").cmp(&v("1.0.0")), Ordering::Equal, "trailing zeros make no other release");
        assert!(v("0.1.0.dev0").is_pre() && !v("0.1.0.post1").is_pre());
    }
}
