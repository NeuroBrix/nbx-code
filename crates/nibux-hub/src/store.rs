//! The person's login, kept in `~/.nibux/hub.json`: the hub, the token, until when, the account.
//!
//! The file is the person's alone: written as a new file of mode 0600 (on Unix; on Windows the profile's folder is
//! the account's own) beside it, then renamed over it; read without following a link and only when it is a regular
//! file, within a bound. A link at its place is refused by name, never read nor written through. The sandbox never
//! lets a command read it (`HOME_SECRETS` of `nibux-sandbox`).
use crate::{Account, Grant, Token};
use serde_json::{json, Value};
use std::io::Read;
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

fn is_link(file: &Path) -> bool {
    std::fs::symlink_metadata(file).is_ok_and(|m| m.file_type().is_symlink())
}

fn link_said() -> String {
    format!("{SHOWN} is a link: nibux never reads nor writes the hub's token through one; remove it, then log in again")
}

/// Whether a login can be written at the file's place: nothing there, or a regular file. Asked before a login starts,
/// so the person never confirms a code for a token nibux will not keep.
pub fn writable(home: &Path) -> Result<(), String> {
    match std::fs::symlink_metadata(file(home)) {
        Ok(m) if m.file_type().is_symlink() => Err(link_said()),
        Ok(m) if !m.is_file() => Err(format!("{SHOWN} is not a regular file: nibux neither reads nor writes the hub's token there")),
        _ => Ok(()),
    }
}

/// The login kept under `home`; `None` when there is none.
pub fn read(home: &Path) -> Result<Option<Stored>, String> {
    let file = file(home);
    writable(home)?;                         // a link or a folder, said as such (Windows opens neither as a file)
    let mut handle = match no_follow().open(&file) {
        Ok(handle) => handle,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(_) if is_link(&file) => return Err(link_said()),
        Err(e) => return Err(format!("{SHOWN}: {e}")),
    };
    let found = handle.metadata().map_err(|e| format!("{SHOWN}: {e}"))?;
    if found.file_type().is_symlink() {
        return Err(link_said());
    }
    if !found.is_file() {
        return Err(format!("{SHOWN} is not a regular file: nibux does not read the hub's token from it"));
    }
    let mut text = String::new();
    handle.by_ref().take(MOST_BYTES).read_to_string(&mut text).map_err(|e| format!("{SHOWN}: {e}"))?;
    let v: Value = serde_json::from_str(&text).map_err(|_| format!("{SHOWN} is not JSON: log in again with `nibux login`"))?;
    Stored::from_json(&v).map(Some)
}

/// Opening for reading without following a link, and without waiting on a pipe.
fn no_follow() -> std::fs::OpenOptions {
    let mut options = std::fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;      // the link itself, never what it points to
        options.custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
    }
    options
}

/// `stored` as the whole new file: written beside it (a name of this process, made new here, mode 0600 on Unix), then
/// renamed over it.
pub fn write(home: &Path, stored: &Stored) -> Result<(), String> {
    use std::io::Write;
    let file = file(home);
    if is_link(&file) {
        return Err(link_said());
    }
    let dir = file.parent().unwrap_or(home);
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let fresh = file.with_extension(format!("{}.new", std::process::id()));
    let _ = std::fs::remove_file(&fresh);                           // one a crash of this same pid left
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut out = options.open(&fresh).map_err(|e| format!("{SHOWN}: {e}"))?;
    let text = format!("{:#}\n", stored.to_json());
    let written = out.write_all(text.as_bytes()).and_then(|()| out.sync_all()).and_then(|()| std::fs::rename(&fresh, &file));
    if let Err(e) = written {
        let _ = std::fs::remove_file(&fresh);
        return Err(format!("{SHOWN}: {e}"));
    }
    Ok(())
}

/// The file removed; false when there was none. A link at its place is refused by name.
pub fn remove(home: &Path) -> Result<bool, String> {
    let file = file(home);
    if is_link(&file) {
        return Err(link_said());
    }
    match std::fs::remove_file(&file) {
        Ok(()) => Ok(true),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(format!("{SHOWN}: {e}")),
    }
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
