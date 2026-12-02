//! At the project level, the read-only directories (`.git`, `.nibux`) must be reachable by their own names only. A
//! sandbox lays a PATH read-only (bubblewrap mounts it, Seatbelt judges the path a write resolves to, Windows sets the
//! folder's own access list), so another name of the same thing goes round it:
//! - `.git` or `.nibux` a link, to a folder inside the project or outside it: a command writes `.git/hooks/pre-commit`
//!   through the link's target, and the person's own git runs the hook outside the sandbox (a link to nothing: the
//!   command makes the target). Refused by name, on every system, before any command or program starts.
//! - `.git` a file naming its repository folder (`gitdir: …`) inside the project: that folder is a folder of the
//!   project, writable. Refused by name. A worktree's or a submodule's names a folder outside the project.
//! - a file or folder of theirs that is a link, or a file with a second name (a hard link) in the project: written
//!   through the other name. Refused by name for those whose change runs code or changes rules: directly in `.git`
//!   (`config`, `HEAD`, `index`…), in `.git/hooks` and directly in `.nibux`. Not deeper: `git clone --local`
//!   hard-links the objects, and reading the whole of `.git` before each command would cost every command
//!   (docs/sandbox.md says so). Links on every system; hard links on Unix only: on Windows the access list belongs to
//!   the file, whatever its name.
//!
//! At the read-only level nothing in the project is writable, under any name: nothing to refuse.
use crate::{Level, Policy, SandboxError};
use std::path::{Component, Path, PathBuf};

/// The first link, hard link or repository folder that would let a command change `.git` or `.nibux` under another name.
pub(crate) fn refuse_other_names(policy: &Policy) -> Result<(), SandboxError> {
    if policy.level != Level::Project {
        return Ok(());
    }
    for name in &policy.project_read_only {
        let dir = policy.project.join(name);
        let Ok(found) = std::fs::symlink_metadata(&dir) else { continue };          // missing: held or denied as such
        if found.file_type().is_symlink() {
            return Err(if std::fs::metadata(&dir).is_err() { SandboxError::DanglingReadOnly(dir) } else { SandboxError::LinkedReadOnly(dir) });
        }
        if found.is_file() && name == ".git" {
            gitdir_outside(&policy.project, &dir)?;
        }
        if found.is_dir() {
            entries_by_own_name(&dir)?;
            if name == ".git" {
                entries_by_own_name(&dir.join("hooks"))?;
            }
        }
    }
    Ok(())
}

/// Each entry directly in `dir` is reached by its own name only: not a link (to a file, a folder or nothing), and, on
/// Unix, not a file with another name.
fn entries_by_own_name(dir: &Path) -> Result<(), SandboxError> {
    let Ok(entries) = std::fs::read_dir(dir) else { return Ok(()) };
    for entry in entries.flatten() {
        let Ok(meta) = std::fs::symlink_metadata(entry.path()) else { continue };
        if meta.file_type().is_symlink() {
            return Err(SandboxError::LinkedReadOnly(entry.path()));
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            if meta.is_file() && meta.nlink() > 1 {
                return Err(SandboxError::HardLinkedReadOnly(entry.path()));
            }
        }
    }
    Ok(())
}

/// `git_file` (a `.git` that is a file) names its repository folder outside `project`: refused when that folder,
/// made or to be made, lies in the project.
fn gitdir_outside(project: &Path, git_file: &Path) -> Result<(), SandboxError> {
    let Ok(text) = std::fs::read_to_string(git_file) else { return Ok(()) };        // unreadable: git cannot use it either
    let Some(named) = text.lines().next().and_then(|line| line.strip_prefix("gitdir:")).map(str::trim) else { return Ok(()) };
    let folder = lexical(&project.join(named));
    let real = folder.canonicalize().unwrap_or_else(|_| folder.clone());
    let project_real = project.canonicalize().unwrap_or_else(|_| project.to_path_buf());
    if real.starts_with(&project_real) || folder.starts_with(lexical(project)) {
        return Err(SandboxError::GitdirInProject { git: git_file.to_path_buf(), folder: named.to_string() });
    }
    Ok(())
}

/// `path` with its `.` and `..` resolved by their names (the folder may not exist yet).
fn lexical(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for part in path.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => { out.pop(); }
            other => out.push(other),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::lexical;
    use std::path::Path;

    #[test]
    fn a_path_is_resolved_by_its_names() {
        assert_eq!(lexical(Path::new("/p/./inner/../inner/repo")), Path::new("/p/inner/repo"));
        assert_eq!(lexical(Path::new("/p/../outside/x")), Path::new("/outside/x"));
    }
}
