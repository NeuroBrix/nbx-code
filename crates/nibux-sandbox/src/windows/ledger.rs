//! The ledger: every change nibux makes on disk for its containers, written under the person's `~/.nibux` BEFORE
//! the change is made, so that what a killed nibux left is put back by the next one.
//!
//! A ledger is two files of one name: `sandbox-acl-<process>-<time>.txt`, the changes, one per line; and
//! `….held`, which the process keeps open for writing, sharing it for reading only, for as long as it lives. That
//! handle is how a living ledger is known: another nibux can open the `.held` file for writing only once its process
//! is gone. The two are apart so that the `.txt` can be rewritten as a whole (`rewrite`): the new content goes to
//! `….new`, is flushed, then takes the ledger's name in one rename — a process killed at any instant leaves either
//! the old ledger or the new one, never an empty or a half-written one. A line is added (`note`) at the end of the
//! file, and only a line that reached its end of line is read back: a line cut short by a kill names a change that
//! was not made yet, and is not put back.
//!
//! What a ledger says is done as the person, so it must be what nibux wrote: the folder is never given to a command
//! (`grants` keeps the home's `.nibux` read-only when the project holds it), and a line naming a container that is
//! not one of nibux's (`CONTAINER_PREFIX`) is not followed.
use super::acl;
use super::container::{self, Container};
use super::CONTAINER_PREFIX;
use std::fs::{File, OpenOptions};
use std::io::{self, Write};
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use windows_sys::Win32::Storage::FileSystem::FILE_SHARE_READ;

/// What the name of every file of a ledger starts with.
const NAME: &str = "sandbox-acl-";

/// One change.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Line {
    /// `path` was given an allow entry for the container named `container`.
    Given { path: PathBuf, container: String },
    /// The list of `path` was cut from its folder's; `was` is the list it had (SDDL).
    Cut { path: PathBuf, was: String },
    /// The profile of the container named `container` was registered for the person.
    Profile { container: String },
}

impl Line {
    /// `given<TAB>path<TAB>container`, `cut<TAB>path<TAB>list` or `profile<TAB>container`, and the end of the line:
    /// neither a path, a list nor a name holds a tab or a line end.
    fn written(&self) -> String {
        match self {
            Line::Given { path, container } => format!("given\t{}\t{container}\n", path.display()),
            Line::Cut { path, was } => format!("cut\t{}\t{was}\n", path.display()),
            Line::Profile { container } => format!("profile\t{container}\n"),
        }
    }

    /// A line as `written` wrote it, its end of line taken off; anything else is None.
    fn read(line: &str) -> Option<Line> {
        let ours = |name: &str| name.starts_with(CONTAINER_PREFIX);
        let parts: Vec<&str> = line.split('\t').collect();
        match parts[..] {
            ["given", path, container] if ours(container) => Some(Line::Given { path: PathBuf::from(path), container: container.to_string() }),
            ["cut", path, was] => Some(Line::Cut { path: PathBuf::from(path), was: was.to_string() }),
            ["profile", container] if ours(container) => Some(Line::Profile { container: container.to_string() }),
            _ => None,
        }
    }

    /// Whether `self` and `other` name the same change (a cut is kept from its first list, not a later one).
    fn same_change(&self, other: &Line) -> bool {
        match (self, other) {
            (Line::Cut { path: a, .. }, Line::Cut { path: b, .. }) => a == b,
            _ => self == other,
        }
    }

    /// In which order a sweep undoes the changes: the entries given first, then the lists cut (a list that inherits
    /// again must find its folder's already cleaned), the profiles last.
    fn rank(&self) -> u8 {
        match self {
            Line::Given { .. } => 0,
            Line::Cut { .. } => 1,
            Line::Profile { .. } => 2,
        }
    }

    /// Undo the change this line names, whether or not it was made.
    /// Undo the change this line names; whether it is undone (a path gone since has nothing left to undo: done).
    pub(crate) fn put_back(&self) -> bool {
        let gone = |e: &io::Error| e.kind() == io::ErrorKind::NotFound;
        match self {
            Line::Given { path, container } => match Container::named(container) {
                Ok(container) => acl::clear(path, container.sid()).map(|_| ()).or_else(|e| if gone(&e) { Ok(()) } else { Err(e) }).is_ok(),
                Err(_) => false,
            },
            Line::Cut { path, was } => acl::restore(path, was).or_else(|e| if gone(&e) { Ok(()) } else { Err(e) }).is_ok(),
            Line::Profile { container } => {
                container::unregister(container);
                true
            }
        }
    }

    /// Whether `self` and `other` name the same change (a cut: the same path, whatever list each kept).
    pub(crate) fn same(&self, other: &Line) -> bool {
        self.same_change(other)
    }
}

/// The ledger of this process under one home.
pub(crate) struct Ledger {
    /// The `.held` file, open for writing for the life of the process: the mark of a living ledger.
    held: File,
    stem: PathBuf,
    lines: Vec<Line>,
}

impl Ledger {
    /// A new ledger in `folder`, empty.
    pub(crate) fn open(folder: &Path) -> io::Result<Ledger> {
        std::fs::create_dir_all(folder)?;
        let since = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
        let stem = folder.join(format!("{NAME}{}-{since}", std::process::id()));
        // the mark first: a sweep never finds this ledger's `.txt` without its living mark
        let held = OpenOptions::new().write(true).create_new(true).share_mode(FILE_SHARE_READ).open(stem.with_extension("held"))?;
        File::create_new(stem.with_extension("txt"))?;
        Ok(Ledger { held, stem, lines: Vec::new() })
    }

    /// The file of the changes.
    pub(crate) fn path(&self) -> PathBuf {
        self.stem.with_extension("txt")
    }

    /// The changes the ledgers of the other LIVING nibux under this home hold (their marks held open): what a release
    /// or a sweep here must leave in place, since another session relies on it.
    pub(crate) fn others_living(&self) -> Vec<Line> {
        let folder = self.stem.parent().map(Path::to_path_buf).unwrap_or_default();
        living(&folder, Some(&self.stem))
    }

    /// Written at the end of the file and flushed before the change is made: a process killed between the two leaves
    /// a line too many, never one too few.
    pub(crate) fn note(&mut self, line: Line) -> io::Result<()> {
        if self.lines.iter().any(|known| known.same_change(&line)) {
            return Ok(());
        }
        let mut file = OpenOptions::new().append(true).open(self.path())?;
        file.write_all(line.written().as_bytes())?;
        file.sync_data()?;
        self.lines.push(line);
        Ok(())
    }

    /// The changes put back (`gone` says which) are taken out of the ledger.
    pub(crate) fn forget(&mut self, gone: impl Fn(&Line) -> bool) {
        self.lines.retain(|line| !gone(line));
        let text: String = self.lines.iter().map(Line::written).collect();
        // a ledger that cannot be rewritten keeps lines too many: put back again later, which changes nothing
        let _ = self.rewrite(&text, |file, bytes| file.write_all(bytes));
    }

    /// The ledger's whole content made `text`, `write` putting the bytes in the file: in a new file first, flushed,
    /// which then takes the ledger's name in one rename. Until that rename the ledger is as it was.
    fn rewrite(&mut self, text: &str, write: impl FnOnce(&mut File, &[u8]) -> io::Result<()>) -> io::Result<()> {
        let next = self.stem.with_extension("new");
        let mut file = File::create(&next)?;
        write(&mut file, text.as_bytes())?;
        file.sync_all()?;
        drop(file);
        std::fs::rename(&next, self.path())
    }

    /// At the end of the process: the mark let go; an empty ledger removed, one that still lists changes left for the
    /// next nibux.
    pub(crate) fn close(self) {
        let Ledger { held, stem, lines } = self;
        drop(held);
        if lines.is_empty() {
            for ending in ["txt", "new", "held"] {
                let _ = std::fs::remove_file(stem.with_extension(ending));
            }
        }
    }
}

/// Every ledger in `folder` whose process is gone: what it lists is put back, and it is removed.
/// The complete lines of a ledger's text (one cut short by a kill is not read).
fn read_lines(text: &str) -> Vec<Line> {
    text.split_inclusive('\n').filter_map(|line| line.strip_suffix('\n')).filter_map(Line::read).collect()
}

/// Whether the ledger of `stem` belongs to a nibux still running: its mark exists and is held open (it cannot be
/// opened for writing).
fn alive(stem: &Path) -> bool {
    let mark = stem.with_extension("held");
    mark.exists() && OpenOptions::new().write(true).open(&mark).is_err()
}

/// The stems of the ledgers in `folder`.
fn stems(folder: &Path) -> Vec<PathBuf> {
    let Ok(found) = std::fs::read_dir(folder) else { return Vec::new() };
    let mut stems: Vec<PathBuf> = found.flatten().map(|entry| entry.path())
        .filter(|path| path.file_name().is_some_and(|name| name.to_string_lossy().starts_with(NAME)))
        .filter(|path| path.extension().is_some_and(|ending| ending == "txt" || ending == "held" || ending == "new"))
        .map(|path| path.with_extension("")).collect();
    stems.sort();
    stems.dedup();
    stems
}

/// The changes held by the living ledgers of `folder`, `except` this one.
pub(crate) fn living(folder: &Path, except: Option<&Path>) -> Vec<Line> {
    stems(folder).into_iter().filter(|stem| Some(stem.as_path()) != except && alive(stem))
        .filter_map(|stem| std::fs::read_to_string(stem.with_extension("txt")).ok())
        .flat_map(|text| read_lines(&text)).collect()
}

pub(crate) fn sweep(folder: &Path) {
    let holding = living(folder, None);
    // a living nibux shares its mark for reading only: opening it for writing fails while it lives
    for stem in stems(folder).into_iter().filter(|stem| !alive(stem)) {
        let mut kept = String::new();
        if let Ok(text) = std::fs::read_to_string(stem.with_extension("txt")) {
            let mut lines = read_lines(&text);
            lines.sort_by_key(Line::rank);
            for line in &lines {
                // a change a living session also holds stays as it is (it puts it back when it ends); one that could
                // not be put back stays written, for the next sweep to try again
                if !holding.iter().any(|held| held.same(line)) && !line.put_back() {
                    kept.push_str(&line.written());
                }
            }
        }
        for ending in ["new", "held"] {
            let _ = std::fs::remove_file(stem.with_extension(ending));
        }
        if kept.is_empty() {
            let _ = std::fs::remove_file(stem.with_extension("txt"));
        } else {
            let _ = std::fs::write(stem.with_extension("txt"), kept);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!("nibux-ledger-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        folder
    }

    fn given(name: &str) -> Line {
        Line::Given { path: PathBuf::from(format!(r"C:\project\{name}")), container: format!("{CONTAINER_PREFIX}project.0123") }
    }

    /// A process killed in the middle of rewriting its ledger (what `release` does) must leave a ledger that still
    /// lists every change not yet put back: here the write stops after a few bytes, as a kill would stop it.
    #[test]
    fn a_rewrite_of_the_ledger_cut_short_keeps_every_line_it_had() {
        let folder = folder("rewrite");
        let mut ledger = Ledger::open(&folder).unwrap();
        for name in ["a", "b", "c"] {
            ledger.note(given(name)).unwrap();
        }
        let before = std::fs::read_to_string(ledger.path()).unwrap();
        assert_eq!(before.lines().count(), 3, "control: the three lines are written: {before:?}");
        let new = given("a").written();
        let cut_short = ledger.rewrite(&new, |file, bytes| {
            file.write_all(&bytes[..5])?;
            Err(io::Error::other("killed while writing"))
        });
        assert!(cut_short.is_err());
        assert_eq!(std::fs::read_to_string(ledger.path()).unwrap(), before, "a rewrite cut short lost lines of the ledger");
        ledger.rewrite(&new, |file, bytes| file.write_all(bytes)).unwrap();
        assert_eq!(std::fs::read_to_string(ledger.path()).unwrap(), new, "a rewrite that ends is the whole new content");
        ledger.close();
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn a_living_ledger_is_never_swept_and_a_left_one_is_with_its_files() {
        let folder = folder("sweep");
        let mut living = Ledger::open(&folder).unwrap();
        living.note(given("a")).unwrap();
        living.forget(|_| false);                        // rewritten by a rename: still known as living
        sweep(&folder);
        assert_eq!(std::fs::read_to_string(living.path()).unwrap(), given("a").written(), "a living ledger was swept");
        let path = living.path();
        drop(living);                                    // as a kill leaves it: its mark no longer held
        sweep(&folder);
        let left: Vec<String> = std::fs::read_dir(&folder).unwrap().flatten().map(|e| e.file_name().to_string_lossy().to_string()).collect();
        assert!(!path.exists() && left.is_empty(), "a ledger whose process is gone is removed with its mark: {left:?}");
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn a_line_is_read_back_only_whole_and_naming_a_container_of_nibux() {
        for line in [given("a"), Line::Cut { path: PathBuf::from(r"C:\p\.env"), was: "D:(A;;FA;;;SY)".to_string() },
                     Line::Profile { container: format!("{CONTAINER_PREFIX}read-only.0123") }] {
            let text = line.written();
            assert_eq!(Line::read(text.strip_suffix('\n').unwrap()), Some(line.clone()), "{text:?}");
        }
        assert_eq!(Line::read("profile\tMicrosoft.WindowsCalculator_8wekyb3d8bbwe"), None, "another application's container");
        assert_eq!(Line::read("given\tC:\\p\tSomeone.Else"), None);
        assert_eq!(Line::read("given\tC:\\p"), None, "a line without its container");
    }
}
