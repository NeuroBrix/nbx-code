//! The update check: whether a newer `nbx-code` is on the package index (`nibux_hub::index`).
//! - Before a command (`before`): what a check made earlier found is said in one line on standard error, when it is a
//!   newer version (never under `exec`'s JSON outputs); then, once a day at most, a new check is started in the
//!   background: nibux starts itself as `nibux __update-check`, detached, its output nowhere, and never waits for it —
//!   the command runs at once, whatever the index does. The day's attempt is kept before it starts, so the next run of
//!   the day asks nothing, whether the index answered or not.
//! - `nibux update` (`run`): the index asked now, in the foreground; both versions said, and the pip line that upgrades.
//!   Nothing is installed: nibux never replaces itself.
//! - The record is `~/.nibux/update.json` (the index asked, when, the latest seen), read and written as the hub's login
//!   is (`nibux_hub::kept`). The setting `update_check` (the person's only, default true; `NIBUX_UPDATE_CHECK`) turns
//!   the check and its notice off; `update_index` (default `https://pypi.org`) names the index.
use crate::args::{Command, Format, Options, UPDATE_KEYS};
use nibux_hub::index::{self, Version};
use nibux_hub::kept;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

/// The hidden command of the background check; never typed by a person.
pub(crate) const CHILD: &str = "__update-check";

pub(crate) const DONE: u8 = 0;
pub(crate) const FAILED: u8 = 4;

/// The record as the person reads its name.
const SHOWN: &str = "~/.nibux/update.json";

/// The least time between two checks, in seconds.
const DAY: u64 = 86_400;

/// The most bytes read of the record.
const MOST_BYTES: u64 = 4096;

/// What a check found: which index was asked, when (seconds since 1970), and the latest version it listed (`None`
/// when the check did not end, or found none).
#[derive(Debug, Clone, PartialEq)]
struct Record {
    index: String,
    checked_at: u64,
    latest: Option<String>,
}

impl Record {
    fn to_json(&self) -> Value {
        json!({"index": self.index, "checked_at": self.checked_at, "latest": self.latest})
    }

    fn from_json(v: &Value) -> Option<Record> {
        Some(Record { index: v["index"].as_str()?.to_string(), checked_at: v["checked_at"].as_u64()?,
                      latest: v["latest"].as_str().map(str::to_string) })
    }

    /// Whether a check of `index` was made, or started, less than a day before `now` (a time ahead of `now` by more
    /// than a day is a clock set back: checked again).
    fn fresh(&self, index: &str, now: u64) -> bool {
        self.index == index && now < self.checked_at.saturating_add(DAY) && self.checked_at < now.saturating_add(DAY)
    }

    /// The latest version it saw, when it is newer than `installed`.
    fn newer_than(&self, installed: &str) -> Option<Version> {
        let latest = Version::parse(self.latest.as_deref()?)?;
        (latest > Version::parse(installed)?).then_some(latest)
    }
}

fn file(home: &Path) -> PathBuf {
    home.join(".nibux").join("update.json")
}

/// The record kept; `None` when there is none, or it is not one (a record nibux cannot read is checked again).
fn read(file: &Path) -> Result<Option<Record>, String> {
    let text = kept::read(file, MOST_BYTES).map_err(|r| said(&r))?;
    Ok(text.and_then(|t| serde_json::from_str::<Value>(&t).ok()).and_then(|v| Record::from_json(&v)))
}

fn write(file: &Path, record: &Record) -> Result<(), String> {
    kept::write(file, &format!("{:#}\n", record.to_json())).map_err(|r| said(&r))
}

fn said(refused: &kept::Refused) -> String {
    match refused {
        kept::Refused::Link => format!("{SHOWN} is a link: nibux never reads nor writes its record through one"),
        kept::Refused::NotRegular => format!("{SHOWN} is not a regular file"),
        kept::Refused::Io(e) => format!("{SHOWN}: {e}"),
    }
}

/// The notice of a newer version: one line.
fn notice(latest: &Version, installed: &str) -> String {
    format!("nibux: nbx-code {latest} is out (this is {installed}): upgrade with python -m pip install -U nbx-code \
             (the setting update_check false turns this notice off)")
}

/// Whether the command's output may carry the notice: everything but `exec` and `chat` under a JSON output.
fn may_say(options: &Options) -> bool {
    !matches!(options.command, Command::Exec | Command::Chat) || options.format == Format::Text
}

/// Before a command (`argv`, as typed): the notice of a check made earlier, then a new check in the background when
/// the last is a day old. Never fails, never waits: a record that cannot be read or written only means no notice and
/// no check.
pub(crate) fn before(options: &Options, home: &Path, argv: &[String]) {
    if !options.update_check {
        return;
    }
    let file = file(home);
    let record = read(&file).ok().flatten().filter(|r| r.index == options.update_index);
    let installed = index::version();
    if let Some(latest) = record.as_ref().and_then(|r| r.newer_than(&installed)).filter(|_| may_say(options)) {
        eprintln!("{}", notice(&latest, &installed));
    }
    let now = nibux_hub::store::now();
    if record.as_ref().is_some_and(|r| r.fresh(&options.update_index, now)) {
        return;
    }
    let attempt = Record { index: options.update_index.clone(), checked_at: now, latest: record.and_then(|r| r.latest) };
    if write(&file, &attempt).is_ok() {
        started(argv);
    }
}

/// `nibux __update-check` started, detached: its standard streams go nowhere and nobody waits for it but a thread
/// that reaps it. It gets the flags of the command line that say how to reach the index (the person's file and
/// variables it reads itself, as every command does).
fn started(argv: &[String]) {
    let Ok(exe) = std::env::current_exe() else { return };
    let flags = crate::settings::from_flags(argv.get(1..).unwrap_or(&[])).map(|line| line.given).unwrap_or_default();
    let mut command = std::process::Command::new(exe);
    command.arg(CHILD);
    for given in flags.iter().filter(|g| UPDATE_KEYS.contains(&g.key)) {
        for value in &given.values {
            command.arg(crate::settings::flag(given.key)).arg(value);
        }
    }
    let null = std::process::Stdio::null;
    command.stdin(null()).stdout(null()).stderr(null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    if let Ok(mut child) = spawned_alone(&mut command) {
        std::thread::spawn(move || child.wait());                  // reaped when it ends, never waited on
    }
}

/// The check started holding no handle of nibux's. On Unix the standard library already closes every other
/// descriptor in the child.
#[cfg(not(windows))]
fn spawned_alone(command: &mut std::process::Command) -> std::io::Result<std::process::Child> {
    command.spawn()
}

/// On Windows a process is started with every inheritable handle of its parent, and nibux's own standard handles are
/// inheritable (nibux inherited them): the check would keep the pipes of whoever started nibux open until it ends, and
/// a script reading nibux's output to its end would wait for the check. They are made non-inheritable for the time of
/// the start, then put back (nothing else starts a process at this point: the command has not begun).
#[cfg(windows)]
fn spawned_alone(command: &mut std::process::Command) -> std::io::Result<std::process::Child> {
    use windows_sys::Win32::Foundation::{GetHandleInformation, SetHandleInformation, HANDLE_FLAG_INHERIT, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Console::{GetStdHandle, STD_ERROR_HANDLE, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE};
    let mut cleared = Vec::new();
    for which in [STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, STD_ERROR_HANDLE] {
        // SAFETY: the process's own standard handles: only their inherit flag is read and changed
        let handle = unsafe { GetStdHandle(which) };
        if handle.is_null() || handle == INVALID_HANDLE_VALUE || cleared.contains(&handle) {
            continue;
        }
        let mut flags = 0u32;
        // SAFETY: as above
        let inheritable = unsafe { GetHandleInformation(handle, &mut flags) } != 0 && flags & HANDLE_FLAG_INHERIT != 0;
        // SAFETY: as above
        if inheritable && unsafe { SetHandleInformation(handle, HANDLE_FLAG_INHERIT, 0) } != 0 {
            cleared.push(handle);
        }
    }
    let spawned = command.spawn();
    for handle in cleared {
        // SAFETY: a standard handle whose flag was cleared above, put back as it was
        unsafe { SetHandleInformation(handle, HANDLE_FLAG_INHERIT, HANDLE_FLAG_INHERIT) };
    }
    spawned
}

/// `nibux __update-check [flags]`: the background check itself. The record's folder is resolved first, so the answer
/// is kept where the check was started from even if `~/.nibux` is made to point elsewhere meanwhile. Says nothing.
pub(crate) fn in_background(flags: &[String]) -> u8 {
    let checked = || -> Result<(), String> {
        let home = crate::home::from_user_database()?;
        let env: Vec<(String, String)> = std::env::vars().collect();
        let argv: Vec<String> = std::iter::once(Command::Update.name().to_string()).chain(flags.iter().cloned()).collect();
        let options = crate::args::parse_over(&argv, crate::settings::persons_layers(&home, &env)?)?;
        let folder = home.join(".nibux").canonicalize().map_err(|e| e.to_string())?;
        let latest = index::latest(&options.update_index, &crate::tls::tls_for(&options)?)?;
        let record = Record { index: options.update_index.clone(), checked_at: nibux_hub::store::now(), latest: Some(latest.to_string()) };
        write(&folder.join("update.json"), &record)
    };
    match checked() {
        Ok(()) => DONE,
        Err(_) => FAILED,
    }
}

/// `nibux update`: the index asked now; the installed and the latest versions said, and how to upgrade.
pub(crate) fn run(options: &Options) -> Result<u8, String> {
    let home = crate::home::from_user_database()?;
    let tls = crate::tls::tls_for(options)?;
    let installed = index::version();
    let latest = match index::latest(&options.update_index, &tls) {
        Ok(latest) => latest,
        Err(why) => {
            eprintln!("nibux: {why}");
            return Ok(FAILED);
        }
    };
    let record = Record { index: options.update_index.clone(), checked_at: nibux_hub::store::now(), latest: Some(latest.to_string()) };
    if let Err(why) = write(&file(&home), &record) {
        eprintln!("nibux: {why} (the answer is not kept)");
    }
    println!("installed: nbx-code {installed}\nlatest on {}: nbx-code {latest}", options.update_index);
    if record.newer_than(&installed).is_some() {
        println!("to upgrade, in the Python environment nibux is installed in:\n  python -m pip install -U nbx-code\n\
                  or, when you installed it as the package nibux:\n  python -m pip install -U nibux\n\
                  (nibux installs nothing itself)");
    } else {
        println!("nbx-code {installed} is the latest: nothing to upgrade");
    }
    Ok(DONE)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(checked_at: u64, latest: Option<&str>) -> Record {
        Record { index: "https://pypi.org".into(), checked_at, latest: latest.map(str::to_string) }
    }

    #[test]
    fn a_check_is_fresh_for_a_day_on_the_same_index_only() {
        let r = record(1_000_000, None);
        assert!(r.fresh("https://pypi.org", 1_000_000 + DAY - 1));
        assert!(!r.fresh("https://pypi.org", 1_000_000 + DAY), "a day later");
        assert!(!r.fresh("http://127.0.0.1:9", 1_000_001), "another index");
        assert!(!r.fresh("https://pypi.org", 1_000_000 - DAY - 1), "a clock set back by more than a day");
    }

    #[test]
    fn only_a_newer_version_is_said() {
        assert_eq!(record(0, Some("0.2.0")).newer_than("0.1.0.dev0").map(|v| v.to_string()), Some("0.2.0".into()));
        assert!(record(0, Some("0.1.0")).newer_than("0.1.0.dev0").is_some(), "the release of a development version");
        assert!(record(0, Some("0.1.0.dev0")).newer_than("0.1.0.dev0").is_none());
        assert!(record(0, Some("0.0.9")).newer_than("0.1.0.dev0").is_none());
        assert!(record(0, Some("not one")).newer_than("0.1.0.dev0").is_none());
        assert!(record(0, None).newer_than("0.1.0.dev0").is_none());
    }

    #[test]
    fn the_record_is_read_back_as_written_and_another_shape_is_none() {
        let r = record(7, Some("1.0"));
        assert_eq!(Record::from_json(&r.to_json()), Some(r));
        assert_eq!(Record::from_json(&json!({"checked_at": 7})), None);
        assert_eq!(Record::from_json(&json!([])), None);
    }

    #[test]
    fn the_notice_is_one_line_with_both_versions_and_the_pip_line() {
        let line = notice(&Version::parse("0.2.0").unwrap(), "0.1.0.dev0");
        assert!(!line.contains('\n') && line.contains("0.2.0") && line.contains("0.1.0.dev0"), "{line}");
        assert!(line.contains("python -m pip install -U nbx-code"), "{line}");
    }
}
