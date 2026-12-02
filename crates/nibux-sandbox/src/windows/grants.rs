//! What the containers were given on disk, kept for the life of the process: giving a project to a container walks
//! its whole tree, so it is done once, not at each command — each command only checks that it is still so, and adds
//! what appeared since (a secret file made in between, a `.git` that went missing).
//!
//! Each project has its own containers (`super::container_name`), and only they are named on what it gives: a
//! command reaches its own project and the folders opened for it, never another project this process or another
//! nibux of the person gave.
//!
//! What is cut out of the project (`.git`, `.nibux`, the secret files, the home's own `.nibux` when the project holds
//! it) is cut BEFORE the project is given: there is no instant at which it inherits the container's entry, and a
//! nibux killed half-way leaves nothing open. A secret that is a link is followed to where it leads, and cut there
//! only if that place is inside the project or an opened folder (elsewhere no container reaches it): the access list
//! of anything else is never changed.
//!
//! Nothing is changed before it is written in a ledger under the person's `~/.nibux` (`ledger`). What was changed is
//! put back, and the containers' profiles deleted, when the project is released (`release`) or when the process
//! ends; if nibux is killed, the next one finds its ledger, which nobody holds any more, and puts everything in it
//! back before it does anything else. Since the next nibux does what a ledger says, no command may write one: when
//! the project holds the home, the home's `.nibux` is kept read-only as the project's own `.nibux` is.
//!
//! Two nibux of one person may give one project (and share its containers), so each change to the lists under a home
//! is made under one lock of that home (`~/.nibux/sandbox.lock`): otherwise one putting a project back (its entry
//! taken off the project, then `.git`'s list restored) could fall between another's giving the project and its
//! finding `.git` already cut, and leave `.git` inheriting the project's modify entry under the other's command.
use super::container::Container;
use super::ledger::{self, Ledger, Line};
use crate::named::windows_named as plain;
use super::{acl, container_name};
use crate::{bwrap, placeholder, Level, Policy, SandboxError};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use windows_sys::Win32::Security::PSID;

/// What one project was given.
#[derive(Default)]
struct Granted {
    /// The home whose ledger holds it.
    home: PathBuf,
    /// Its containers in use, by name (a level each): their profiles are deleted when it is put back.
    containers: BTreeMap<String, Arc<Container>>,
    /// Every path that carries an allow entry of its own for one of its containers: (the path, the container's name).
    given: BTreeSet<(PathBuf, String)>,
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

/// Where `path` leads, every link followed (None: nowhere, or it does not exist).
fn real(path: &Path) -> Option<PathBuf> {
    path.canonicalize().ok().map(|real| plain(&real))
}

/// Give the container of `policy`'s project and level what `policy` says, where it is not so yet, and the private
/// temporary directory `scratch`; the container is handed back with the hold.
pub(crate) fn prepare(policy: &Policy, scratch: &Path) -> Result<(Arc<Container>, Use), SandboxError> {
    let mut registry = registry();
    let (project, home) = (plain(&policy.project), plain(&policy.home));
    let opened: Vec<PathBuf> = policy.opened.iter().map(|folder| plain(folder)).collect();
    let _lock = locked(&home)?;
    registry.open(&home)?;
    registry.projects.entry(project.clone()).or_default().home = home.clone();
    let container = registry.container(&project, policy.level)?;
    // what reads `.git` and `.nibux` once they are cut: this project's containers, at both levels (never another's)
    let readers: Vec<Container> = [Level::ReadOnly, Level::Project].into_iter().map(|level| Container::named(&container_name(&project, level)))
        .collect::<std::io::Result<_>>().map_err(|e| SandboxError::Spawn(e.to_string()))?;
    let keep: Vec<PSID> = readers.iter().map(Container::sid).collect();

    // 1. what is cut out, before anything is given
    let reachable = |real: &Path| real.starts_with(&project) || opened.iter().any(|folder| real.starts_with(folder));
    // a secret of the home that an opened folder (or the project) would show: cut out of it. The others are named by
    // no entry, so they are out of reach already, and their access lists are left untouched.
    for secret in policy.home_secrets.iter().filter_map(|s| real(&home.join(s))).filter(|real| reachable(real)) {
        registry.cut(&project, &secret, &[], 0)?;
    }
    if policy.level == Level::Project {
        for dir in policy.project_read_only.iter().map(|name| project.join(name)) {
            registry.keep_read_only(&project, &dir, &keep)?;
        }
        // the ledgers, the lock and the living marks: out of a command's reach, read included (what the next nibux
        // puts back must be what nibux wrote; a command holding the lock or a mark open would stop or fool nibux)
        let ledgers = home.join(".nibux");
        if ledgers.starts_with(&project) || real(&ledgers).is_some_and(|real| real.starts_with(&project)) {
            registry.keep_out(&project, &ledgers)?;
        }
    }
    for file in bwrap::secret_files(&policy.project).iter().filter_map(|file| real(file)).filter(|real| reachable(real)) {
        match registry.cut(&project, &file, &[], 0) {
            // gone since it was found: there is nothing to read
            Err(SandboxError::Access { why, .. }) if why.kind() == std::io::ErrorKind::NotFound => {}
            other => other?,
        }
    }

    // 2. then what is given
    registry.give(&project, &project, &container, if policy.level == Level::Project { acl::MODIFY } else { acl::READ })?;
    for folder in &opened {
        registry.give(&project, folder, &container, acl::READ)?;
    }
    // the private temporary directory is new, and is removed whole with its access list: not a ledger's matter
    let scratch = plain(scratch);
    acl::give(&scratch, container.sid(), acl::OWN).map_err(refused(&scratch))?;
    registry.projects.entry(project.clone()).or_default().users += 1;
    Ok((container, Use(project)))
}

/// Put back what `project` was given, at every level, and delete its containers' profiles — unless a command or a
/// program still runs in it.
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

/// How many entries of `path`, its own or inherited, name a container.
pub(crate) fn entries(path: &Path) -> std::io::Result<usize> {
    acl::count(&plain(path))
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
        ledger::sweep(&folder);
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
        ledger.note(line).map_err(|why| SandboxError::Ledger { path: ledger.path(), why })
    }

    /// The container of `project` at `level`, its profile registered (again, if another nibux deleted it since).
    fn container(&mut self, project: &Path, level: Level) -> Result<Arc<Container>, SandboxError> {
        let name = container_name(project, level);
        let known = self.projects.get(project).and_then(|granted| granted.containers.get(&name).cloned());
        let container = match known {
            Some(container) => container,
            None => Arc::new(Container::named(&name).map_err(|e| SandboxError::Spawn(e.to_string()))?),
        };
        self.note(project, Line::Profile { container: name.clone() })?;
        container.register();
        self.projects.entry(project.to_path_buf()).or_default().containers.insert(name, Arc::clone(&container));
        Ok(container)
    }

    /// `path` allows `container` this `mask` after this (and everything beneath it, for a folder). Found so already
    /// (another session of the project gave it), it is still written in this ledger: this session holds it too, and
    /// it is taken back only when the last session holding it ends.
    fn give(&mut self, project: &Path, path: &Path, container: &Container, mask: u32) -> Result<(), SandboxError> {
        let line = Line::Given { path: path.to_path_buf(), container: container.name().to_string() };
        self.note(project, line)?;
        if !acl::gives(path, container.sid(), mask).map_err(refused(path))? {
            acl::give(path, container.sid(), mask).map_err(refused(path))?;
        }
        self.projects.entry(project.to_path_buf()).or_default().given.insert((path.to_path_buf(), container.name().to_string()));
        Ok(())
    }

    /// `path` is cut out of what its folder gives the containers after this, each of `keep` keeping `mask` only.
    /// Found cut already (by another session, in this process or another), it is held too: written in this ledger with
    /// the list it had before ANY session cut it, so that whichever session ends last puts that list back, and no
    /// session's end opens what another still relies on.
    fn cut(&mut self, project: &Path, path: &Path, keep: &[PSID], mask: u32) -> Result<(), SandboxError> {
        let was = match self.projects.get(project).and_then(|granted| granted.cut.get(path).cloned()) {
            Some(was) => was,                                      // this project's own first cut
            None => match self.held_cut(project, path) {
                Some(was) => was,                                  // another session's, as it was before it
                None => acl::text(path).map_err(refused(path))?,   // nobody's: the list it has now
            },
        };
        self.note(project, Line::Cut { path: path.to_path_buf(), was: was.clone() })?;
        if !acl::is_cut(path, keep, mask).map_err(refused(path))? {
            acl::cut(path, keep, mask).map_err(refused(path))?;
        }
        self.projects.entry(project.to_path_buf()).or_default().cut.entry(path.to_path_buf()).or_insert(was);
        Ok(())
    }

    /// The list `path` had before another session cut it: from another project of this process, else from a living
    /// ledger of another nibux under the same home.
    fn held_cut(&self, project: &Path, path: &Path) -> Option<String> {
        let here = self.projects.iter().filter(|(other, _)| other.as_path() != project).find_map(|(_, granted)| granted.cut.get(path).cloned());
        here.or_else(|| {
            let home = self.projects.get(project).map(|granted| granted.home.clone())?;
            self.ledgers.get(&home)?.others_living().into_iter().find_map(|line| match line {
                Line::Cut { path: held, was } if held == path => Some(was),
                _ => None,
            })
        })
    }

    /// `dir` (the home's `.nibux` inside a project) is out of a command's reach, read included: made empty first when
    /// it is missing, a link refused by name.
    fn keep_out(&mut self, project: &Path, dir: &Path) -> Result<(), SandboxError> {
        match std::fs::symlink_metadata(dir) {
            Ok(found) if found.file_type().is_symlink() => return Err(SandboxError::LinkedReadOnly(dir.to_path_buf())),
            Ok(_) => {}
            Err(_) => {
                let held = placeholder::Held::make([dir.to_path_buf()]).map_err(refused(dir))?;
                self.projects.entry(project.to_path_buf()).or_default().held.push(held);
            }
        }
        self.cut(project, dir, &[], 0)
    }

    /// `dir` (`.git`, `.nibux`) is read and never changed by a command: made empty first when it is missing, so that
    /// the command cannot make it; a link is refused by name (its own list keeps nothing of what it points to).
    fn keep_read_only(&mut self, project: &Path, dir: &Path, keep: &[PSID]) -> Result<(), SandboxError> {
        match std::fs::symlink_metadata(dir) {
            Ok(found) if found.file_type().is_symlink() => return Err(SandboxError::LinkedReadOnly(dir.to_path_buf())),
            Ok(_) => {}
            Err(_) => {
                let held = placeholder::Held::make([dir.to_path_buf()]).map_err(refused(dir))?;
                self.projects.entry(project.to_path_buf()).or_default().held.push(held);
            }
        }
        self.cut(project, dir, keep, acl::READ)
    }

    /// Put back everything `project` was given, remove the directories held empty for it, delete its containers'
    /// profiles, and take all that out of the ledger.
    ///
    /// A release never widens: a change another session still holds — another project of this process, or a living
    /// nibux of the same home (its ledger) — is left as it is; the last session holding it puts it back. A change that
    /// could not be put back stays in the ledger, for the end of the process or the next sweep to try again.
    fn forget(&mut self, project: &Path) {
        let Some(granted) = self.projects.remove(project) else { return };
        let mine: Vec<Line> = granted.given.iter().map(|(path, container)| Line::Given { path: path.clone(), container: container.clone() })
            .chain(granted.cut.iter().map(|(path, was)| Line::Cut { path: path.clone(), was: was.clone() }))
            .chain(granted.containers.keys().map(|name| Line::Profile { container: name.clone() }))
            .collect();
        let held_here = |line: &Line| self.projects.values().any(|other| match line {
            Line::Given { path, container } => other.given.contains(&(path.clone(), container.clone())),
            Line::Cut { path, .. } => other.cut.contains_key(path),
            Line::Profile { container } => other.containers.contains_key(container),
        });
        let living = self.ledgers.get(&granted.home).map(Ledger::others_living).unwrap_or_default();
        let held = |line: &Line| held_here(line) || living.iter().any(|other| other.same(line));
        // given first, then the cuts, then the profiles: a cut put back inherits its folder's list already cleaned
        let mut ordered: Vec<&Line> = mine.iter().collect();
        ordered.sort_by_key(|line| match line { Line::Given { .. } => 0, Line::Cut { .. } => 1, Line::Profile { .. } => 2 });
        let failed: Vec<Line> = ordered.into_iter().filter(|line| !held(line) && !line.put_back()).cloned().collect();
        drop(granted.held);
        let in_process: Vec<Line> = mine.iter().filter(|line| held_here(line)).cloned().collect();
        if let Some(ledger) = self.ledgers.get_mut(&granted.home) {
            // out of the ledger: this project's lines, but those another project here holds and those not put back
            ledger.forget(|line| mine.iter().any(|m| m.same(line)) && !in_process.iter().any(|h| h.same(line))
                                 && !failed.iter().any(|f| f.same(line)));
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
