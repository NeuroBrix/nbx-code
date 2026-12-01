//! What the git tests need on every system: Windows' `\\?\` prefix (which `canonicalize` adds) taken off for git and
//! its shell, a path written as that shell reads it, and the shell itself (on Windows, Git's own: Git for Windows runs
//! hooks and filters with it).
#![allow(dead_code)]
use std::path::{Path, PathBuf};

/// `path` without Windows' `\\?\` prefix.
pub fn plain(path: &Path) -> PathBuf {
    let text = path.display().to_string();
    text.strip_prefix(r"\\?\").map_or_else(|| path.to_path_buf(), PathBuf::from)
}

/// `path` as a POSIX shell reads it in a filter or a hook: single-quoted, `/` between its parts.
pub fn for_sh(path: &Path) -> String {
    format!("'{}'", plain(path).display().to_string().replace('\\', "/"))
}

/// The POSIX shell to write a hook with.
pub fn sh() -> &'static str {
    if cfg!(windows) { "sh" } else { "/bin/sh" }
}
