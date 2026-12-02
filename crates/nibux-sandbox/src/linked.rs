//! At the project level, the read-only directories (`.git`, `.nibux`) must be reachable by their own names only. A
//! sandbox lays a PATH read-only (bubblewrap mounts it, Seatbelt judges the path a write resolves to, Windows sets the
//! folder's own access list), so another name of the same thing goes round it:
//! - `.git` or `.nibux` a link, to a folder inside the project or outside it: a command writes `.git/hooks/pre-commit`
//!   through the link's target, and the person's own git runs the hook outside the sandbox (a link to nothing: the
//!   command makes the target). Refused by name, on every system, before any command or program starts.
//! - a file of theirs with a second name (a hard link) in the project: written through that name. Refused by name for
//!   the files whose change runs code or changes rules: those directly in `.git` (`config`, `HEAD`, `index`…), in
//!   `.git/hooks` and directly in `.nibux`. Not deeper: `git clone --local` hard-links the objects, and reading the
//!   whole of `.git` before each command would cost every command (docs/sandbox.md says so). Unix only: on Windows the
//!   access list belongs to the file, whatever its name.
//!
//! At the read-only level nothing in the project is writable, under any name: nothing to refuse.
use crate::{Level, Policy, SandboxError};

/// The first link or hard link that would let a command change `.git` or `.nibux` under another name.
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
        #[cfg(unix)]
        if found.is_dir() {
            hard_links(&dir)?;
            if name == ".git" {
                hard_links(&dir.join("hooks"))?;
            }
        }
    }
    Ok(())
}

/// A file directly in `dir` that has another name: refused by name.
#[cfg(unix)]
fn hard_links(dir: &std::path::Path) -> Result<(), SandboxError> {
    use std::os::unix::fs::MetadataExt;
    let Ok(entries) = std::fs::read_dir(dir) else { return Ok(()) };
    for entry in entries.flatten() {
        let Ok(meta) = std::fs::symlink_metadata(entry.path()) else { continue };
        if meta.is_file() && meta.nlink() > 1 {
            return Err(SandboxError::HardLinkedReadOnly(entry.path()));
        }
    }
    Ok(())
}

