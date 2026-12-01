//! A link at `at` to `target`, made the way a cloned or unpacked project can hold one on this system: the tests of what
//! nibux reads itself (the trust walk, the instruction files) plant links with it. Included by path (`#[path]`) by
//! each test file that plants links, one copy of the rule.
//! - Unix: a symbolic link, `target` as written (relative to `at`'s folder, or absolute).
//! - Windows: a folder is linked by a JUNCTION, which any account can make (no privilege, no Developer Mode); its
//!   target is stored absolute, so a relative `target` is first resolved from `at`'s folder. A file (or a target that
//!   does not exist) is linked by a symbolic file link, `target` as written with `\` for `/`: making one needs
//!   Developer Mode or an administrator (the CI's runners are). Without it the test fails, saying so by name: a test
//!   of links never passes without its links.
use std::path::Path;

#[cfg(unix)]
pub fn symlink(target: impl AsRef<Path>, at: impl AsRef<Path>) -> std::io::Result<()> {
    std::os::unix::fs::symlink(target, at)
}

#[cfg(windows)]
pub fn symlink(target: impl AsRef<Path>, at: impl AsRef<Path>) -> std::io::Result<()> {
    let (target, at) = (target.as_ref(), at.as_ref());
    let reached = at.parent().map(|dir| dir.join(target)).unwrap_or_else(|| target.to_path_buf());
    if reached.is_dir() {
        return junction(&plain(&reached), &plain(at));
    }
    let written = std::path::PathBuf::from(target.to_string_lossy().replace('/', "\\"));
    match std::os::windows::fs::symlink_file(&written, at) {
        Err(e) if e.raw_os_error() == Some(1314) => panic!("{} -> {}: a symbolic file link needs Developer Mode or an \
            administrator on Windows (os error 1314, the privilege is not held); this test plants real ones", at.display(), written.display()),
        made => made,
    }
}

/// A junction at `at` to the folder `target` (both absolute), made by `mklink /J`: the standard library has no call
/// for one.
#[cfg(windows)]
fn junction(target: &Path, at: &Path) -> std::io::Result<()> {
    let out = std::process::Command::new("cmd.exe").args(["/d", "/c", "mklink", "/J"]).arg(at).arg(target).output()?;
    if out.status.success() {
        return Ok(());
    }
    Err(std::io::Error::other(format!("mklink /J {} {}: {}{}", at.display(), target.display(), String::from_utf8_lossy(&out.stdout),
                                      String::from_utf8_lossy(&out.stderr))))
}

/// `path` without the `\\?\` prefix `canonicalize` gives: `mklink` resolves the path it is given as a person's.
#[cfg(windows)]
fn plain(path: &Path) -> std::path::PathBuf {
    let text = path.to_string_lossy();
    std::path::PathBuf::from(text.strip_prefix(r"\\?\").unwrap_or(&text))
}
