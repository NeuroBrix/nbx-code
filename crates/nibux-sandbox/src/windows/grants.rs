//! What the containers were given on disk, kept for the life of the process: giving a project to a container walks
//! its whole tree, so it is done once, not at each command — each command only checks that it is still so, and adds
//! what appeared since (a secret file made in between, a `.git` that went missing).
//!
//! Nothing is changed before it is written in a ledger under the person's `~/.nibux`: the path, and for a list that
//! is cut, the list as it was. A ledger that cannot be written refuses the command by name. What was changed is put
//! back when the project is released (`release`) or when the process ends; if nibux is killed, the next one finds
//! its ledger, which nobody holds open any more, and puts everything in it back before it does anything else.
//!
//! Two nibux of one person share its containers, so each change to the lists under a home is made under one lock of
//! that home (`~/.nibux/sandbox.lock`): otherwise one putting a project back (its entry taken off the project, then
//! `.git`'s list restored) could fall between another's giving the project and its finding `.git` already cut, and
//! leave `.git` inheriting the project's modify entry under the other's command.
use super::acl;
use super::container::{self, Container};
use super::shell::plain;
use crate::{bwrap, placeholder, Level, Policy, SandboxError};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::io::{Read, Seek, Write};
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};
use windows_sys::Win32::Security::PSID;
use windows_sys::Win32::Storage::FileSystem::FILE_SHARE_READ;

/// What one project was given.
#[derive(Default)]
struct Granted {
    /// The home whose ledger holds it.
    home: PathBuf,
    /// Every path that carries an allow entry of its own for a container.
    given: BTreeSet<PathBuf>,
    /// Every path whose list was cut from its folder's, with the list it had.
    cut: BTreeMap<PathBuf, String>,
    /// The read-only directories made empty for it (`.git`, `.nibux`), removed with the rest if still empty.
    held: Vec<placeholder::Held>,
    /// The commands and programs running in it now: while there is one, nothing is put back.
    users: usize,
}

struct Registry {
    projects: BTreeMap<PathBuf, Granted>,
    /// One ledger per home (a person has one; the tests have many), opened at its first use.
    ledgers: BTreeMap<PathBuf, Ledger>,
    hooked: bool,
}

static REGISTRY: Mutex<Registry> = Mutex::new(Registry { projects: BTreeMap::new(), ledgers: BTreeMap::new(), hooked: false });

fn registry() -> MutexGuard<'static, Registry> {
    REGISTRY.lock().unwrap_or_else(|e| e.into_inner())
}

/// A command's or a program's hold on its project: while one lives, what the project was given stays.
pub(crate) struct Use(PathBuf);

impl Drop for Use {
    fn drop(&mut self) {
        if let Some(granted) = registry().projects.get_mut(&self.0) {
            granted.users = granted.users.saturating_sub(1);
        }
    }
}

/// Give `container` what `policy` says, where it is not so yet, and the private temporary directory `scratch`.
pub(crate) fn prepare(policy: &Policy, container: &Container, scratch: &Path) -> Result<Use, SandboxError> {
    let mut registry = registry();
    let (project, home) = (plain(&policy.project), plain(&policy.home));
    let _lock = locked(&home)?;
    registry.open(&home)?;
    registry.projects.entry(project.clone()).or_default().home = home.clone();
    let sid = container.sid();
    registry.give(&project, &project, sid, if policy.level == Level::Project { acl::MODIFY } else { acl::READ })?;
    for folder in &policy.opened {
        registry.give(&project, &plain(folder), sid, acl::READ)?;
    }
    // a secret of the home that an opened folder (or the project) would show: cut out of it. The others are named by
    // no entry, so they are out of reach already, and their access lists are left untouched.
    let shown = |path: &Path| path.starts_with(&project) || policy.opened.iter().any(|folder| path.starts_with(plain(folder)));
    for secret in policy.home_secrets.iter().map(|s| home.join(s)).filter(|p| shown(p) && p.exists()) {
        registry.cut(&project, &secret, None)?;
    }
    if policy.level == Level::Project {
        for dir in policy.project_read_only.iter().map(|name| project.join(name)) {
            registry.keep_read_only(&project, &dir)?;
        }
    }
    for file in bwrap::secret_files(&policy.project) {
        match registry.cut(&project, &plain(&file), None) {
            // gone since it was listed, or a link to nothing: there is nothing to read
            Err(SandboxError::Access { why, .. }) if why.kind() == std::io::ErrorKind::NotFound => {}
            other => other?,
        }
    }
    // the private temporary directory is new, and is removed whole with its access list: not a ledger's matter
    let scratch = plain(scratch);
    acl::give(&scratch, sid, acl::OWN).map_err(|why| SandboxError::Access { path: scratch.clone(), why })?;
    registry.projects.entry(project.clone()).or_default().users += 1;
    Ok(Use(project))
}

/// Put back what `project` was given, unless a command or a program still runs in it.
pub(crate) fn release(project: &Path) {
    let mut registry = registry();
    let project = plain(project);
    let Some(home) = registry.projects.get(&project).filter(|granted| granted.users == 0).map(|granted| granted.home.clone()) else {
        return;
    };
    // without the lock nothing is put back now: the end of the process tries again, and the ledger outlives both
    if let Ok(_lock) = locked(&home) {
        registry.forget(&project);
    }
}

/// The name of a home's lock on the access lists, in its `.nibux`.
const LOCK: &str = "sandbox.lock";

/// The lock of `home` on the access lists, waited for: held while they are changed. One that cannot be had refuses
/// the command as a ledger that cannot be written does.
fn locked(home: &Path) -> Result<File, SandboxError> {
    let folder = home.join(".nibux");
    let take = || -> std::io::Result<File> {
        std::fs::create_dir_all(&folder)?;
        let file = std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(folder.join(LOCK))?;
        file.lock()?;
        Ok(file)
    };
    take().map_err(|why| SandboxError::Ledger { path: folder.join(LOCK), why })
}

/// The identifiers of every container: what a list is cleaned of.
fn sids() -> Vec<PSID> {
    container::all().iter().map(|c| c.sid()).collect()
}

/// How many entries of `path`, its own or inherited, name a container of the sandbox.
pub(crate) fn entries(path: &Path) -> std::io::Result<usize> {
    acl::count(&plain(path), &sids())
}

/// The access list of `path`, as text.
pub(crate) fn list(path: &Path) -> std::io::Result<String> {
    acl::text(&plain(path))
}

fn refused(path: &Path) -> impl FnOnce(std::io::Error) -> SandboxError + '_ {
    |why| SandboxError::Access { path: path.to_path_buf(), why }
}

impl Registry {
    /// The ledger of `home`, opened once per process: before that, what an earlier nibux left under this home is put
    /// back; and the end of the process is asked to put back what this one changes.
    fn open(&mut self, home: &Path) -> Result<(), SandboxError> {
        if self.ledgers.contains_key(home) {
            return Ok(());
        }
        let folder = home.join(".nibux");
        Ledger::sweep(&folder);
        let ledger = Ledger::open(&folder).map_err(|why| SandboxError::Ledger { path: folder.clone(), why })?;
        self.ledgers.insert(home.to_path_buf(), ledger);
        if !self.hooked {
            self.hooked = true;
            // SAFETY: a plain function with the C calling convention, registered once
            unsafe { atexit(at_exit) };
        }
        Ok(())
    }

    /// Written in the ledger of the project's home, before the change it names: or the change is not made.
    fn note(&mut self, project: &Path, line: Line) -> Result<(), SandboxError> {
        let home = self.projects.get(project).map(|granted| granted.home.clone()).unwrap_or_default();
        let ledger = self.ledgers.get_mut(&home).expect("a project's ledger is opened before anything is given");
        ledger.note(line).map_err(|why| SandboxError::Ledger { path: ledger.path.clone(), why })
    }

    /// `path` allows `sid` this `mask` after this (and everything beneath it, for a folder).
    fn give(&mut self, project: &Path, path: &Path, sid: PSID, mask: u32) -> Result<(), SandboxError> {
        if !acl::gives(path, sid, mask).map_err(refused(path))? {
            self.note(project, Line { path: path.to_path_buf(), was: None })?;
            acl::give(path, sid, mask).map_err(refused(path))?;
        }
        self.projects.entry(project.to_path_buf()).or_default().given.insert(path.to_path_buf());
        Ok(())
    }

    /// `path` is cut out of what its folder gives the containers after this, each of them keeping `keep` only.
    fn cut(&mut self, project: &Path, path: &Path, keep: Option<u32>) -> Result<(), SandboxError> {
        let sids = sids();
        if acl::is_cut(path, &sids, keep).map_err(refused(path))? {
            return Ok(());
        }
        // the list as it was before this process touched it: kept from the first cut, not from a later one
        let known = self.projects.get(project).and_then(|granted| granted.cut.get(path).cloned());
        let was = match known {
            Some(was) => was,
            None => acl::text(path).map_err(refused(path))?,
        };
        self.note(project, Line { path: path.to_path_buf(), was: Some(was.clone()) })?;
        acl::cut(path, &sids, keep).map_err(refused(path))?;
        self.projects.entry(project.to_path_buf()).or_default().cut.entry(path.to_path_buf()).or_insert(was);
        Ok(())
    }

    /// `dir` (`.git`, `.nibux`) is read and never changed by a command: made empty first when it is missing, so that
    /// the command cannot make it; a link is refused by name (its own list keeps nothing of what it points to).
    fn keep_read_only(&mut self, project: &Path, dir: &Path) -> Result<(), SandboxError> {
        match std::fs::symlink_metadata(dir) {
            Ok(found) if found.file_type().is_symlink() => return Err(SandboxError::LinkedReadOnly(dir.to_path_buf())),
            Ok(_) => {}
            Err(_) => {
                let held = placeholder::Held::make([dir.to_path_buf()]).map_err(refused(dir))?;
                self.projects.entry(project.to_path_buf()).or_default().held.push(held);
            }
        }
        self.cut(project, dir, Some(acl::READ))
    }

    /// Put back everything `project` was given, then remove the directories held empty for it.
    fn forget(&mut self, project: &Path) {
        let Some(granted) = self.projects.remove(project) else { return };
        let sids = sids();
        for path in &granted.given {
            let _ = acl::clear(path, &sids);         // a path gone since has nothing left to clear
        }
        for (path, was) in &granted.cut {
            let _ = acl::restore(path, was);
        }
        drop(granted.held);
        if let Some(ledger) = self.ledgers.get_mut(&granted.home) {
            ledger.forget(granted.given.iter().chain(granted.cut.keys()));
        }
    }
}

// The C runtime's own: called when the process ends by returning from `main` or by `exit`.
unsafe extern "C" {
    fn atexit(callback: extern "C" fn()) -> i32;
}

/// At the end of the process: every project given is put back (its commands are ended by their jobs as the
/// process's handles close). If a thread holds the registry at that instant, the ledgers are left for the next nibux.
extern "C" fn at_exit() {
    let Ok(mut registry) = REGISTRY.try_lock() else { return };
    let projects: Vec<(PathBuf, PathBuf)> = registry.projects.iter().map(|(p, granted)| (p.clone(), granted.home.clone())).collect();
    for (project, home) in projects {
        // a lock another process holds is not waited for at the end: the ledger is left for the next nibux
        let lock = std::fs::OpenOptions::new().write(true).open(home.join(".nibux").join(LOCK));
        if let Ok(_held) = lock.and_then(|file| file.try_lock().map(|()| file).map_err(std::io::Error::other)) {
            registry.forget(&project);
        }
    }
    for (_, ledger) in std::mem::take(&mut registry.ledgers) {
        ledger.close();
    }
}

/// One change: the path, and for a list that is cut, the list it had (as SDDL).
struct Line {
    path: PathBuf,
    was: Option<String>,
}

impl Line {
    /// `given<TAB>path` or `cut<TAB>path<TAB>list`: neither a path nor a list holds a tab or a line end.
    fn written(&self) -> String {
        match &self.was {
            None => format!("given\t{}\n", self.path.display()),
            Some(was) => format!("cut\t{}\t{was}\n", self.path.display()),
        }
    }

    fn read(line: &str) -> Option<Line> {
        let mut parts = line.split('\t');
        match (parts.next()?, parts.next()?, parts.next()) {
            ("given", path, None) => Some(Line { path: PathBuf::from(path), was: None }),
            ("cut", path, Some(was)) => Some(Line { path: PathBuf::from(path), was: Some(was.to_string()) }),
            _ => None,
        }
    }

    /// Undo the change this line names, whether or not it was made.
    fn put_back(&self, sids: &[PSID]) {
        let _ = match &self.was {
            None => acl::clear(&self.path, sids).map(|_| ()),
            Some(was) => acl::restore(&self.path, was),
        };
    }
}

/// The changes this process made under one home, in a file it holds open: another process can read it, and can open
/// it for writing only once this one is gone — which is how a ledger left by a killed nibux is known.
struct Ledger {
    file: File,
    path: PathBuf,
    lines: Vec<Line>,
}

impl Ledger {
    fn open(folder: &Path) -> std::io::Result<Ledger> {
        std::fs::create_dir_all(folder)?;
        let since = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
        let path = folder.join(format!("sandbox-acl-{}-{since}.txt", std::process::id()));
        let file = std::fs::OpenOptions::new().write(true).create_new(true).share_mode(FILE_SHARE_READ).open(&path)?;
        Ok(Ledger { file, path, lines: Vec::new() })
    }

    /// Written and flushed before the change is made: a process killed between the two leaves a line too many,
    /// never one too few.
    fn note(&mut self, line: Line) -> std::io::Result<()> {
        if self.lines.iter().any(|known| known.path == line.path && known.was.is_some() == line.was.is_some()) {
            return Ok(());
        }
        self.file.write_all(line.written().as_bytes())?;
        self.file.sync_data()?;
        self.lines.push(line);
        Ok(())
    }

    fn forget<'a>(&mut self, paths: impl Iterator<Item = &'a PathBuf>) {
        let gone: BTreeSet<&PathBuf> = paths.collect();
        self.lines.retain(|line| !gone.contains(&line.path));
        let text: String = self.lines.iter().map(Line::written).collect();
        let _ = self.rewrite(&text, |file, bytes| file.write_all(bytes));
    }

    /// The ledger's whole content made `text`, `write` putting the bytes in the file.
    fn rewrite(&mut self, text: &str, write: impl FnOnce(&mut File, &[u8]) -> std::io::Result<()>) -> std::io::Result<()> {
        self.file.set_len(0)?;
        self.file.rewind()?;
        write(&mut self.file, text.as_bytes())
    }

    fn close(self) {
        let Ledger { file, path, lines } = self;
        drop(file);
        if lines.is_empty() {
            let _ = std::fs::remove_file(path);
        }
    }

    /// Every ledger in `folder` that no process holds: what it lists is put back, the cut lists last (a list that
    /// inherits again must find its folder's already cleaned), and it is removed.
    fn sweep(folder: &Path) {
        let Ok(found) = std::fs::read_dir(folder) else { return };
        for entry in found.flatten().filter(|e| e.file_name().to_string_lossy().starts_with("sandbox-acl-")) {
            // a living nibux shares its ledger for reading only: opening it for writing fails while it lives
            let Ok(mut file) = std::fs::OpenOptions::new().read(true).write(true).open(entry.path()) else { continue };
            let mut text = String::new();
            if file.read_to_string(&mut text).is_err() {
                continue;
            }
            let sids = sids();
            let mut lines: Vec<Line> = text.lines().filter_map(Line::read).collect();
            lines.sort_by_key(|line| line.was.is_some());
            lines.iter().for_each(|line| line.put_back(&sids));
            drop(file);
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A process killed in the middle of rewriting its ledger (what `release` does) must leave a ledger that still
    /// lists every change not yet put back: here the write stops after a few bytes, as a kill would stop it.
    #[test]
    fn a_rewrite_of_the_ledger_cut_short_keeps_every_line_it_had() {
        let folder = std::env::temp_dir().join(format!("nibux-ledger-rewrite-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        let mut ledger = Ledger::open(&folder).unwrap();
        for name in ["a", "b", "c"] {
            ledger.note(Line { path: PathBuf::from(format!(r"C:\project\{name}")), was: None }).unwrap();
        }
        let before = std::fs::read_to_string(&ledger.path).unwrap();
        assert_eq!(before.lines().count(), 3, "control: the three lines are written: {before:?}");
        let cut_short = ledger.rewrite("given\tC:\\project\\a\n", |file, bytes| {
            file.write_all(&bytes[..5])?;
            Err(std::io::Error::other("killed while writing"))
        });
        assert!(cut_short.is_err());
        assert_eq!(std::fs::read_to_string(&ledger.path).unwrap(), before, "a rewrite cut short lost lines of the ledger");
        ledger.rewrite("given\tC:\\project\\a\n", |file, bytes| file.write_all(bytes)).unwrap();
        assert_eq!(std::fs::read_to_string(&ledger.path).unwrap(), "given\tC:\\project\\a\n", "a rewrite that ends is the whole new content");
        ledger.close();
        let _ = std::fs::remove_dir_all(&folder);
    }
}
