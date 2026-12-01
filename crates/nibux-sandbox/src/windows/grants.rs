//! What the containers were given on disk, kept for the life of the process: giving a project to a container walks
//! its whole tree, so it is done once, not at each command — each command only checks that the entries are still
//! there, and adds those of what appeared since (a secret file made in between, a `.git` that went missing).
//!
//! Every path given an entry is first written in a ledger file of this process. The entries are removed when the
//! project is released (`release`), or when the process ends; if it is killed, the next nibux finds its ledger, which
//! nobody holds open any more, and removes what it lists.
use super::acl::{self, Entry, Kind};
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
    /// Every path that carries an entry of its own for a container.
    paths: BTreeSet<PathBuf>,
    /// The read-only directories made empty for it (`.git`, `.nibux`), removed with the entries if still empty.
    held: Vec<placeholder::Held>,
    /// The commands and programs running in it now: while there is one, nothing is removed.
    users: usize,
}

struct Registry {
    projects: BTreeMap<PathBuf, Granted>,
    ledger: Option<Ledger>,
    started: bool,
}

static REGISTRY: Mutex<Registry> = Mutex::new(Registry { projects: BTreeMap::new(), ledger: None, started: false });

fn registry() -> MutexGuard<'static, Registry> {
    REGISTRY.lock().unwrap_or_else(|e| e.into_inner())
}

/// A command's or a program's hold on its project: while one lives, the project's entries stay.
pub(crate) struct Use(PathBuf);

impl Drop for Use {
    fn drop(&mut self) {
        if let Some(granted) = registry().projects.get_mut(&self.0) {
            granted.users = granted.users.saturating_sub(1);
        }
    }
}

/// Give `container` what `policy` says, where it is not given yet, and the private temporary directory `scratch`.
pub(crate) fn prepare(policy: &Policy, container: &Container, scratch: &Path) -> Result<Use, SandboxError> {
    let mut registry = registry();
    registry.start();
    let project = plain(&policy.project);
    let sid = container.sid();
    let allow = |mask| Entry { kind: Kind::Allow, mask };
    let deny = |mask| Entry { kind: Kind::Deny, mask };
    registry.ensure(&project, &project, sid, allow(if policy.level == Level::Project { acl::MODIFY } else { acl::READ }))?;
    for folder in &policy.opened {
        registry.ensure(&project, &plain(folder), sid, allow(acl::READ))?;
    }
    // a secret of the home that an opened folder (or the project) would show: closed again. The others are named by
    // no entry, so they are out of reach already, and their access lists are left untouched.
    let shown = |path: &Path| path.starts_with(&project) || policy.opened.iter().any(|folder| path.starts_with(plain(folder)));
    for secret in policy.home_secrets.iter().map(|s| plain(&policy.home.join(s))).filter(|p| shown(p) && p.exists()) {
        registry.ensure(&project, &secret, sid, deny(acl::ALL))?;
    }
    if policy.level == Level::Project {
        for dir in policy.project_read_only.iter().map(|name| project.join(name)) {
            registry.keep_read_only(&project, &dir, sid)?;
        }
    }
    for file in bwrap::secret_files(&policy.project) {
        match registry.ensure(&project, &plain(&file), sid, deny(acl::ALL)) {
            // gone since it was listed, or a link to nothing: there is nothing to read
            Err(SandboxError::Access { why, .. }) if why.kind() == std::io::ErrorKind::NotFound => {}
            other => other?,
        }
    }
    // the private temporary directory is new, and is removed whole with its access list: not a ledger's matter
    let scratch = plain(scratch);
    acl::set(&scratch, sid, allow(acl::OWN)).map_err(|why| SandboxError::Access { path: scratch.clone(), why })?;
    registry.projects.entry(project.clone()).or_default().users += 1;
    Ok(Use(project))
}

/// Remove what `project` was given, unless a command or a program still runs in it.
pub(crate) fn release(project: &Path) {
    let mut registry = registry();
    let project = plain(project);
    if registry.projects.get(&project).is_some_and(|granted| granted.users == 0) {
        registry.forget(&project);
    }
}

/// The identifiers of every container: what a list is cleaned of.
fn sids() -> Vec<PSID> {
    container::all().iter().map(|c| c.sid()).collect()
}

/// How many entries of `path`, its own or inherited, name a container of the sandbox.
pub(crate) fn entries(path: &Path) -> std::io::Result<usize> {
    acl::count(&plain(path), &sids())
}

impl Registry {
    /// Once per process: what an earlier nibux left behind is removed, this process's ledger is opened, and the end
    /// of the process is asked to remove what it gave.
    fn start(&mut self) {
        if self.started {
            return;
        }
        self.started = true;
        let folder = Ledger::folder();
        Ledger::sweep(&folder);
        self.ledger = Ledger::open(&folder).ok();
        // SAFETY: a plain function with the C calling convention, registered once
        unsafe { atexit(at_exit) };
    }

    /// `path` carries `entry` for `sid` after this: written in the ledger, then given, if it was not there.
    fn ensure(&mut self, project: &Path, path: &Path, sid: PSID, entry: Entry) -> Result<(), SandboxError> {
        let failed = |why| SandboxError::Access { path: path.to_path_buf(), why };
        if !acl::has(path, sid, entry).map_err(failed)? {
            if let Some(ledger) = &mut self.ledger {
                ledger.note(path);
            }
            acl::set(path, sid, entry).map_err(failed)?;
        }
        self.projects.entry(project.to_path_buf()).or_default().paths.insert(path.to_path_buf());
        Ok(())
    }

    /// `dir` (`.git`, `.nibux`) denies every change to the container: made empty first when it is missing, so that
    /// the command cannot make it; a link is refused by name (the entry would go to what it points to, and the link
    /// itself could be replaced).
    fn keep_read_only(&mut self, project: &Path, dir: &Path, sid: PSID) -> Result<(), SandboxError> {
        match std::fs::symlink_metadata(dir) {
            Ok(found) if found.file_type().is_symlink() => return Err(SandboxError::LinkedReadOnly(dir.to_path_buf())),
            Ok(_) => {}
            Err(_) => {
                let held = placeholder::Held::make([dir.to_path_buf()]).map_err(|why| SandboxError::Access { path: dir.to_path_buf(), why })?;
                self.projects.entry(project.to_path_buf()).or_default().held.push(held);
            }
        }
        self.ensure(project, dir, sid, Entry { kind: Kind::Deny, mask: acl::WRITES })
    }

    /// Remove every entry `project` was given, then the directories held empty for it.
    fn forget(&mut self, project: &Path) {
        let Some(granted) = self.projects.remove(project) else { return };
        let sids = sids();
        for path in &granted.paths {
            let _ = acl::clear(path, &sids);         // a path gone since has nothing left to clear
        }
        drop(granted.held);
        if let Some(ledger) = &mut self.ledger {
            ledger.forget(&granted.paths);
        }
    }
}

// The C runtime's own: called when the process ends by returning from `main` or by `exit`.
unsafe extern "C" {
    fn atexit(callback: extern "C" fn()) -> i32;
}

/// At the end of the process: every project given is taken back (its commands are ended by their jobs as the
/// process's handles close). If a thread holds the registry at that instant, the ledger is left for the next nibux.
extern "C" fn at_exit() {
    let Ok(mut registry) = REGISTRY.try_lock() else { return };
    let projects: Vec<PathBuf> = registry.projects.keys().cloned().collect();
    for project in projects {
        registry.forget(&project);
    }
    if let Some(ledger) = registry.ledger.take() {
        ledger.close();
    }
}

/// The paths this process gave an entry to, one per line, in a file it holds open: another process can read it, and
/// can open it for writing only once this one is gone — which is how a ledger left by a killed nibux is known.
struct Ledger {
    file: File,
    path: PathBuf,
    lines: BTreeSet<PathBuf>,
}

impl Ledger {
    fn folder() -> PathBuf {
        match std::env::var_os("LOCALAPPDATA") {
            Some(data) if !data.is_empty() => PathBuf::from(data).join("nibux").join("sandbox"),
            _ => std::env::temp_dir().join("nibux-sandbox"),
        }
    }

    fn open(folder: &Path) -> std::io::Result<Ledger> {
        std::fs::create_dir_all(folder)?;
        let since = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
        let path = folder.join(format!("given-{}-{since}.txt", std::process::id()));
        let file = std::fs::OpenOptions::new().write(true).create_new(true).share_mode(FILE_SHARE_READ).open(&path)?;
        Ok(Ledger { file, path, lines: BTreeSet::new() })
    }

    /// Written before the entry is given: a process killed between the two leaves a line too many, never one too few.
    fn note(&mut self, path: &Path) {
        if self.lines.insert(path.to_path_buf()) {
            let _ = writeln!(self.file, "{}", path.display()).and_then(|()| self.file.flush());
        }
    }

    fn forget(&mut self, paths: &BTreeSet<PathBuf>) {
        self.lines.retain(|line| !paths.contains(line));
        let text: String = self.lines.iter().map(|line| format!("{}\n", line.display())).collect();
        let _ = self.file.set_len(0).and_then(|()| self.file.rewind()).and_then(|()| self.file.write_all(text.as_bytes()));
    }

    fn close(self) {
        let Ledger { file, path, lines } = self;
        drop(file);
        if lines.is_empty() {
            let _ = std::fs::remove_file(path);
        }
    }

    /// Every ledger in `folder` that no process holds: its paths are cleaned of the containers, and it is removed.
    fn sweep(folder: &Path) {
        let Ok(found) = std::fs::read_dir(folder) else { return };
        for entry in found.flatten().filter(|e| e.file_name().to_string_lossy().starts_with("given-")) {
            // a living nibux shares its ledger for reading only: opening it for writing fails while it lives
            let Ok(mut file) = std::fs::OpenOptions::new().read(true).write(true).open(entry.path()) else { continue };
            let mut text = String::new();
            if file.read_to_string(&mut text).is_err() {
                continue;
            }
            let sids = sids();
            for line in text.lines().filter(|line| !line.is_empty()) {
                let _ = acl::clear(Path::new(line), &sids);
            }
            drop(file);
            let _ = std::fs::remove_file(entry.path());
        }
    }
}
