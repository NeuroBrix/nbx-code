//! The one reader of every instruction file (review findings B8-1 and B8-2). nibux reads these itself, outside the sandbox,
//! so the sandbox's read rules are held here: the file, as the file system names it (links resolved), lies inside the
//! ROOT of the read, is not a secret's (the sandbox's own list, `nibux_sandbox::is_secret_path`), is a regular file and
//! holds at most `MOST_READ` bytes. A link that stays inside is fine (`nibux.md -> docs/team.md`).
//! The root of a read is the root its path, as written, lies in (the most specific of the project and `~/.nibux/`); an
//! import's is the root of the file its chain started from (`allowed_from`). So a project's files, their imports and
//! their links never reach the person's `~/.nibux/`, nor the person's files the project (review finding NB-1).
//! Every refusal but the size says the same text: it never tells whether a target exists, nor what it is.
//! The file is opened ONCE and judged by its handle (review finding M8-2): see `open_judged`.
use crate::Catalogue;
use std::fs::{File, FileType};
use std::io::Read;
use std::path::{Path, PathBuf};

mod handle;

/// The most bytes of one instruction file read (the text given is cut further, at `MOST`).
pub(crate) const MOST_READ: u64 = 256 * 1024;

/// Why a file is not read.
pub(crate) enum Refused {
    /// Outside the roots, a secret's, missing, or not a regular file: one answer for all.
    NotRead,
    /// Inside the roots and readable, but larger than `MOST_READ`.
    TooLarge,
}

impl Refused {
    /// The refusal's text, naming the file as it was written.
    pub(crate) fn text(&self, written: &str) -> String {
        match self {
            Refused::NotRead => format!("[refused: {written} is not a file nibux reads]"),
            Refused::TooLarge => format!("[refused: {written} is larger than {} KiB]", MOST_READ / 1024),
        }
    }
}

/// `path` as the file system names it, when it lies, so named, in the root `path` is written in and is not a secret's.
pub(crate) fn allowed(c: &Catalogue, path: &Path) -> Option<PathBuf> {
    allowed_from(c, path, path)
}

/// `path` as the file system names it, when it lies, so named, in the root `origin` is written in and is not a
/// secret's: an import is judged by the root of the file its chain started from, wherever its word points.
pub(crate) fn allowed_from(c: &Catalogue, origin: &Path, path: &Path) -> Option<PathBuf> {
    let root = root_of(c, origin)?;
    let real = path.canonicalize().ok()?;
    inside(c, root, &real).then_some(real)
}

/// The root a path, as written (links not resolved), lies in: the most specific of the project and `~/.nibux/`
/// (a project that is the home still leaves `~/.nibux/` its own root).
fn root_of<'a>(c: &'a Catalogue, written: &Path) -> Option<&'a Path> {
    [c.project_dir(), c.user_root()].into_iter().filter(|root| written.starts_with(root))
        .max_by_key(|root| root.components().count())
}

/// Whether `real`, a path whose links are resolved, lies in `root` and is not a secret's.
fn inside(c: &Catalogue, root: &Path, real: &Path) -> bool {
    real.starts_with(root) && !nibux_sandbox::is_secret_path(c.home_dir(), root, real)
}

/// Whether there is an entry at `path` to read or to refuse: its folder lies in a root nibux reads and holds that
/// name (a link counts, wherever it points). Under a folder outside, nothing is looked at: the answer would tell what
/// exists there.
pub(crate) fn present(c: &Catalogue, path: &Path) -> bool {
    path.parent().and_then(|dir| allowed(c, dir)).is_some() && std::fs::symlink_metadata(path).is_ok()
}

/// The text of the file at `path`, and its path as the file system names it.
pub(crate) fn read(c: &Catalogue, path: &Path) -> Result<(PathBuf, String), Refused> {
    let real = allowed(c, path).ok_or(Refused::NotRead)?;
    let text = read_real(c, &real)?;
    Ok((real, text))
}

/// The same, a refusal recorded in `refusals` under the path as written.
pub(crate) fn read_or_refuse(c: &mut Catalogue, path: &Path) -> Option<(PathBuf, String)> {
    read(c, path).map_err(|why| {
        let shown = c.shown(path);
        c.refusals.push(why.text(&shown));
    }).ok()
}

/// The text of the file `real` (a path whose links are resolved), read from the one handle `open_judged` gives.
fn read_real(c: &Catalogue, real: &Path) -> Result<String, Refused> {
    let (file, len) = open_judged(c, real)?;
    if len > MOST_READ {
        return Err(Refused::TooLarge);
    }
    let mut text = String::new();
    file.take(MOST_READ + 1).read_to_string(&mut text).map_err(|_| Refused::NotRead)?;
    if text.len() as u64 > MOST_READ {
        return Err(Refused::TooLarge);                      // it grew after the size was read
    }
    Ok(text)
}

/// Open `real` once, never through a link at its last part (`O_NOFOLLOW`; Windows `FILE_FLAG_OPEN_REPARSE_POINT`),
/// a FIFO never blocking, then judge the handle, not the path: a regular file, which the system names `real`
/// (a folder on the way swapped for a link is seen here), inside `real`'s root and not a secret's. The handle and its size.
fn open_judged(c: &Catalogue, real: &Path) -> Result<(File, u64), Refused> {
    let root = root_of(c, real).ok_or(Refused::NotRead)?;
    let file = handle::open_no_follow(real).map_err(|_| Refused::NotRead)?;
    let meta = file.metadata().map_err(|_| Refused::NotRead)?;
    let named = handle::named(&file).ok_or(Refused::NotRead)?;
    if !meta.is_file() || named != real || !inside(c, root, &named) {
        return Err(Refused::NotRead);
    }
    Ok((file, meta.len()))
}

/// A folder's entries, sorted, each with its own type: a link is a link, never what it points to, so a walk that goes
/// down only into folders never follows one (no walk of the home, no loop). A folder outside the roots lists nothing.
pub(crate) fn listing(c: &Catalogue, dir: &Path) -> Vec<(PathBuf, FileType)> {
    if allowed(c, dir).is_none() {
        return Vec::new();
    }
    let Ok(entries) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut found: Vec<(PathBuf, FileType)> = entries.flatten().filter_map(|e| e.file_type().ok().map(|kind| (e.path(), kind))).collect();
    found.sort_by(|a, b| a.0.cmp(&b.0));
    found
}

#[cfg(all(test, unix))]
mod tests;
