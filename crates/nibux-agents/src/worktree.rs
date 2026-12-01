//! Where a child works: the parent's project, or a git worktree of its own (design page §30). The worktree is made,
//! read and removed by nibux, unconfined (`.git` is read-only to every command), so every git nibux runs is built by
//! `command`, and it runs no program the repository or the child names.
//!
//! What git could run, and why each is closed (review finding B14-1). git runs a program only when its CONFIG names one (a hook, an
//! fsmonitor, a filter or diff driver, an external diff, a transport); `.gitattributes` only points at a driver the
//! config defines. The config git reads for a worktree: the main repository's (`<repo>/.git/config`, and
//! `config.worktree` under `<repo>/.git/worktrees/`), the person's own (`$HOME`, `$XDG_CONFIG_HOME`), the system's,
//! and the environment. The child writes only its root (the worktree, or the project's place in it) and its private
//! scratch: never the main repository, never the home, and the worktree's `.git` file is read-only to it or outside
//! its root. What it CAN write is in-tree: `.gitattributes` (pointing only at drivers the trusted config defines) and
//! a nested `sub/.git` naming a git dir it controls, whose config git reads only when it ENTERS that folder as a
//! submodule — the vector the review found. So: submodules are never entered (`--ignore-submodules=all` on status and diff,
//! the same in config), the environment is rebuilt (no inherited `GIT_*`: `GIT_DIR`, `GIT_CONFIG_*`,
//! `GIT_EXTERNAL_DIFF`), no system config or attributes, no hook, no fsmonitor, no transport, no external diff, no
//! textconv. The person's own config is kept (their filters, e.g. git-lfs, as when they run git themselves).
use crate::bound::cut;
use nibux_memory::Isolation;
use std::collections::hash_map::RandomState;
use std::fs::DirBuilder;
use std::hash::{BuildHasher, Hasher};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

/// The child's sandbox project root.
#[derive(Debug, Clone, PartialEq)]
pub enum Place {
    /// The parent's project root.
    Shared(PathBuf),
    /// A worktree of the project's `HEAD`: `path` is the worktree, `root` the project's place in it.
    Worktree { repo: PathBuf, path: PathBuf, root: PathBuf },
}

/// Config given to every git nibux runs (above all the files git reads), after its hooks' path (`hooks_path`).
const HARDENING: [&str; 12] = ["-c", "core.fsmonitor=false", "-c", "protocol.allow=never",
                               "-c", "diff.ignoreSubmodules=all", "-c", "status.submoduleSummary=false",
                               "-c", "submodule.recurse=false", "-c", "diff.external="];

/// The folder git looks in for a hook (`<it>/<hook>`), given so that none can be there: a path that is no folder.
/// Unix: `/dev/null`, a device.
#[cfg(unix)]
fn hooks_path() -> String {
    "/dev/null".to_string()
}

/// Windows: nibux's own executable, a file (`/dev/null` there is the folder `\dev\null` of the current drive, which
/// any user may make); `NUL`, the null device, if it cannot be named.
#[cfg(windows)]
fn hooks_path() -> String {
    std::env::current_exe().map_or_else(|_| "NUL".to_string(), |exe| exe.display().to_string())
}
/// The only variables kept from nibux's environment: where git is, and where the person's own config is.
const KEPT: [&str; 3] = ["PATH", "HOME", "XDG_CONFIG_HOME"];
/// Set for every git nibux runs.
const SET: [(&str, &str); 6] = [("LANG", "C"), ("LC_ALL", "C"), ("GIT_CONFIG_NOSYSTEM", "1"), ("GIT_ATTR_NOSYSTEM", "1"),
                                ("GIT_OPTIONAL_LOCKS", "0"), ("GIT_TERMINAL_PROMPT", "0")];
/// The worktree's state, submodules never entered.
const STATUS: [&str; 4] = ["status", "--porcelain", "--untracked-files=normal", "--ignore-submodules=all"];
const SHORT: [&str; 4] = ["status", "--short", "--untracked-files=normal", "--ignore-submodules=all"];
const STAT: [&str; 5] = ["diff", "--stat", "--no-ext-diff", "--no-textconv", "--ignore-submodules=all"];

/// Every git nibux runs, unconfined, in `dir`: a rebuilt environment and the hardening config.
fn command(dir: &Path) -> Command {
    let mut c = Command::new("git");
    c.env_clear();
    for name in KEPT {
        if let Some(value) = std::env::var_os(name) {
            c.env(name, value);
        }
    }
    c.envs(SET).arg("-c").arg(format!("core.hooksPath={}", hooks_path())).args(HARDENING).arg("-C").arg(dir);
    c
}

fn git(dir: &Path, args: &[&str]) -> Result<String, String> {
    let out = command(dir).args(args).output().map_err(|e| format!("git could not be started: {e}"))?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).to_string())
    } else {
        Err(format!("git {}: {}", args.join(" "), String::from_utf8_lossy(&out.stderr).trim()))
    }
}

/// The submodule folders the child wrote in (git does not look inside them): any but an empty real folder.
fn written_submodules(path: &Path) -> Result<Vec<String>, String> {
    let staged = git(path, &["ls-files", "--stage", "-z"])?;
    let empty = |dir: &Path| std::fs::symlink_metadata(dir).is_ok_and(|m| m.is_dir())
        && std::fs::read_dir(dir).is_ok_and(|mut entries| entries.next().is_none());
    Ok(staged.split('\0').filter_map(|entry| entry.strip_prefix("160000 ")?.split_once('\t'))
        .map(|(_, name)| name.to_string()).filter(|name| !empty(&path.join(name))).collect())
}

/// The worktree's folder (review finding M14-1): made here, by this process, mode 0700, under a name no one can guess, and only
/// if nothing is there yet — so no other user can have made it, link it elsewhere or wait for its name. One folder per
/// worktree, removed with it: no shared base that a person's other sessions, or another user, would also use.
fn private_folder(label: &str) -> Result<PathBuf, String> {
    let path = std::env::temp_dir().join(format!("nibux-worktree-{label}-{}", unguessable()));
    private_builder().create(&path)
        .map_err(|e| format!("{}: the worktree's folder could not be made ({e}): the subagent does not run", path.display()))?;
    Ok(path)
}

#[cfg(unix)]
fn private_builder() -> DirBuilder {
    use std::os::unix::fs::DirBuilderExt;
    let mut builder = DirBuilder::new();
    builder.mode(0o700);
    builder
}

/// Windows: the temporary folder is the person's own (`%TEMP%`, under their profile, closed to other users).
#[cfg(windows)]
fn private_builder() -> DirBuilder {
    DirBuilder::new()
}

/// 64 bits no one can predict: std's `RandomState` keys come from the system's random source.
fn unguessable() -> String {
    let mut hasher = RandomState::new().build_hasher();
    hasher.write_u128(SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_nanos()));
    format!("{:016x}", hasher.finish())
}

impl Place {
    /// The place a definition's isolation asks for; `label` names the worktree's folder.
    pub fn make(isolation: Isolation, project: &Path, label: &str) -> Result<Place, String> {
        if isolation == Isolation::Shared {
            return Ok(Place::Shared(project.to_path_buf()));
        }
        let prefix = git(project, &["rev-parse", "--show-prefix"]).map_err(|_| format!(
            "isolation: worktree needs a git repository, and {} is not in one: the subagent does not run", project.display()))?;
        let repo = PathBuf::from(git(project, &["rev-parse", "--show-toplevel"])?.trim());
        let path = private_folder(label)?;
        let shown = path.display().to_string();
        if let Err(why) = git(project, &["worktree", "add", "--detach", &shown, "HEAD"]) {
            let _ = std::fs::remove_dir(&path);                         // still empty: git made nothing in it
            return Err(why);
        }
        let path = path.canonicalize().unwrap_or(path);
        let root = if prefix.trim().is_empty() { path.clone() } else { path.join(prefix.trim()) };
        Ok(Place::Worktree { repo, path, root })
    }

    /// The child's sandbox project root.
    pub fn root(&self) -> &Path {
        match self {
            Place::Shared(project) => project,
            Place::Worktree { root, .. } => root,
        }
    }

    /// The worktree's path, when there is one.
    pub fn worktree(&self) -> Option<&Path> {
        match self {
            Place::Shared(_) => None,
            Place::Worktree { path, .. } => Some(path),
        }
    }

    /// After the child: an unchanged worktree is removed, a changed one kept; the line saying which (empty: shared).
    pub fn close(self) -> String {
        let Place::Worktree { repo, path, .. } = self else { return String::new() };
        let shown = path.display().to_string();
        let (status, submodules) = match git(&path, &STATUS).and_then(|s| Ok((s, written_submodules(&path)?))) {
            Ok(state) => state,
            Err(why) => return format!("[worktree kept: {shown} (its state could not be read: {why})]"),
        };
        if status.trim().is_empty() && submodules.is_empty() {
            // `--force`: without it git runs its own `status --ignore-submodules=none`, not built by `command`
            return match git(&repo, &["worktree", "remove", "--force", &shown]) {
                Ok(_) => format!("[worktree removed: the subagent changed nothing in {shown}]"),
                Err(why) => format!("[worktree unchanged but kept: {shown} ({why})]"),
            };
        }
        let short = cut(git(&path, &SHORT).unwrap_or_default());
        let stat = cut(git(&path, &STAT).unwrap_or_default());
        format!("{}\n{}\n{}{}", kept_line(&repo, &shown), short.trim_end(), stat.trim_end(), submodule_warning(&submodules))
    }
}

/// What a kept worktree's message tells the person to run (review finding NB-2): only commands that never go into a
/// submodule folder, where the subagent may have written a `.git` whose config names a program — a plain `git diff` or
/// `git status` there, or git's own status inside a plain `worktree remove`, would run it unconfined, as the person.
fn kept_line(repo: &Path, shown: &str) -> String {
    format!("[worktree kept: {shown} holds the subagent's changes; review them with \
             `git -C {shown} diff --ignore-submodules=all`, merge, then remove it with \
             `git -C {} worktree remove --force {shown}`]", repo.display())
}

/// The loud line when the subagent wrote inside submodule folders; empty when it did not.
fn submodule_warning(submodules: &[String]) -> String {
    if submodules.is_empty() {
        return String::new();
    }
    format!("\nWARNING: the subagent wrote inside submodule folders ({}): a git command run in them, or in the worktree \
             without --ignore-submodules=all, can run a program the subagent wrote. Use only the commands above.",
            submodules.join(", "))
}

#[cfg(test)]
mod hooks {
    /// Git runs `<core.hooksPath>/<hook>`: the path nibux gives must be one under which nothing can ever be made — an
    /// existing file or device. A folder, or a path that does not exist (whose folders anyone may make: on Windows
    /// `/dev/null` is `\dev\null` on the current drive, and any user may create `C:\dev`), would run a planted hook.
    #[test]
    fn the_hooks_path_given_to_git_can_hold_no_hook() {
        let path = super::hooks_path();
        let found = std::fs::metadata(&path);
        assert!(found.as_ref().is_ok_and(|m| !m.is_dir()), "{path}: not an existing file or device ({found:?})");
    }
}
