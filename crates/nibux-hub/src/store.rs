//! The person's login, kept in `~/.nibux/hub.json`: the hub, the token, until when, the account.
//!
//! The file is the person's alone: written as a new file of mode 0600 (on Unix; on Windows the profile's folder is
//! the account's own) beside it, then renamed over it; read without following a link and only when it is a regular
//! file, within a bound (`kept`). A link at its place is refused by name, never read nor written through. The sandbox
//! never lets a command read it (`HOME_SECRETS` of `nibux-sandbox`).
use crate::{kept, Account, Grant, Token};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

/// The file as the person reads its name.
pub const SHOWN: &str = "~/.nibux/hub.json";

/// The most bytes read of the file.
const MOST_BYTES: u64 = 64 * 1024;

/// One login.
#[derive(Debug, Clone, PartialEq)]
pub struct Stored {
    /// The hub that gave the token: the only one it is ever sent to.
    pub hub: String,
    pub token: Token,
    /// When the token runs out, in seconds since 1970 (UTC).
    pub expires_at: u64,
    pub scope: String,
    pub account: Account,
}

impl Stored {
    /// The login `grant` of the hub named `hub`, granted at `now` (seconds since 1970).
    pub fn of(hub: &str, grant: Grant, now: u64) -> Stored {
        Stored { hub: hub.to_string(), token: grant.token, expires_at: now.saturating_add(grant.expires_in), scope: grant.scope,
                 account: grant.account }
    }

    fn to_json(&self) -> Value {
        json!({"hub": self.hub, "token": self.token.secret(), "expires_at": self.expires_at, "scope": self.scope,
               "account": {"id": self.account.id, "display_name": self.account.display_name}})
    }

    fn from_json(v: &Value) -> Result<Stored, String> {
        let text = |key: &str| v[key].as_str().map(str::to_string).ok_or_else(|| format!("{SHOWN} has no {key}: log in again with `nibux login`"));
        let token = Token::parse(&text("token")?).map_err(|_| format!("{SHOWN} holds no token of the hub: log in again with `nibux login`"))?;
        let account = Account { id: v["account"]["id"].as_str().unwrap_or_default().to_string(),
                                display_name: v["account"]["display_name"].as_str().unwrap_or_default().to_string() };
        Ok(Stored { hub: text("hub")?, token, expires_at: v["expires_at"].as_u64().unwrap_or(0),
                    scope: v["scope"].as_str().unwrap_or_default().to_string(), account })
    }
}

/// The file, under `home`.
pub fn file(home: &Path) -> PathBuf {
    home.join(".nibux").join("hub.json")
}

fn link_said() -> String {
    format!("{SHOWN} is a link: nibux never reads nor writes the hub's token through one; remove it, then log in again")
}

/// A refusal of `kept`, in the words of the token file.
fn said(refused: kept::Refused, not_regular: &str) -> String {
    match refused {
        kept::Refused::Link => link_said(),
        kept::Refused::NotRegular => format!("{SHOWN} is not a regular file: {not_regular}"),
        kept::Refused::Io(e) => format!("{SHOWN}: {e}"),
    }
}

/// Whether a login can be written at the file's place: nothing there, or a regular file. Asked before a login starts,
/// so the person never confirms a code for a token nibux will not keep.
pub fn writable(home: &Path) -> Result<(), String> {
    kept::writable(&file(home)).map_err(|r| said(r, "nibux neither reads nor writes the hub's token there"))
}

/// The login kept under `home`; `None` when there is none.
pub fn read(home: &Path) -> Result<Option<Stored>, String> {
    writable(home)?;
    let Some(text) = kept::read(&file(home), MOST_BYTES).map_err(|r| said(r, "nibux does not read the hub's token from it"))? else {
        return Ok(None);
    };
    let v: Value = serde_json::from_str(&text).map_err(|_| format!("{SHOWN} is not JSON: log in again with `nibux login`"))?;
    Stored::from_json(&v).map(Some)
}

/// `stored` as the whole new file: written beside it (a name of this process, made new here, mode 0600 on Unix), then
/// renamed over it.
pub fn write(home: &Path, stored: &Stored) -> Result<(), String> {
    kept::write(&file(home), &format!("{:#}\n", stored.to_json())).map_err(|r| said(r, "nibux does not write the hub's token there"))
}

/// The file removed; false when there was none. A link at its place is refused by name.
pub fn remove(home: &Path) -> Result<bool, String> {
    kept::remove(&file(home)).map_err(|r| said(r, "nibux does not remove it"))
}

/// Seconds since 1970 now.
pub fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// A time as its day, `YYYY-MM-DD` (UTC; the civil calendar from days since 1970).
pub fn day(seconds: u64) -> String {
    let days = (seconds / 86_400) as i64 + 719_468;
    let era = days.div_euclid(146_097);
    let of_era = days.rem_euclid(146_097);
    let year_of_era = (of_era - of_era / 1460 + of_era / 36_524 - of_era / 146_096) / 365;
    let of_year = of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let shifted = (5 * of_year + 2) / 153;
    let d = of_year - (153 * shifted + 2) / 5 + 1;
    let m = if shifted < 10 { shifted + 3 } else { shifted - 9 };
    let y = year_of_era + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}")
}

/// The hub's `expires_at` as a day: seconds since 1970, or a date written `YYYY-MM-DD…` (taken as it starts), else
/// the stored expiry.
pub fn expiry_day(said: &Value, stored: u64) -> String {
    match said {
        Value::Number(n) => n.as_u64().map_or_else(|| day(stored), day),
        Value::String(s) if s.len() >= 10 && s.is_char_boundary(10) => crate::plain(&s[..10]),
        _ => day(stored),
    }
}
