//! What the trust walk and the loaders read of a `.nibux/`, bounded (review finding M-b, open point 4). A file is opened
//! once, never waiting (`O_NONBLOCK`: a FIFO does not block the open), and judged by its handle: a regular file, of at
//! most `MOST_FILE` bytes, read through `take` so a file growing meanwhile stops at the bound too. A walk reads at most
//! `MOST_TOTAL` bytes and `MOST_ENTRIES` entries in all (a `.nibux/x -> ..` link reaches the whole project).
//! The same open-once rule as the instruction files' guard (`nibux-memory`, review finding M8-2), for this crate's own
//! reads; a later shared crate may hold both.
use crate::shown::safe_path;
use std::fs::{File, OpenOptions};
use std::io::Read;
use std::path::Path;

/// The most bytes of one file read.
pub(crate) const MOST_FILE: u64 = 16 * 1024 * 1024;
/// The most bytes one walk reads, every file together.
pub(crate) const MOST_TOTAL: u64 = 64 * 1024 * 1024;
/// The most entries (files, folders, links) one walk looks at.
pub(crate) const MOST_ENTRIES: usize = 4096;

/// The bytes of the regular file at `path` (`shown` names it in a refusal), or the refusal by name.
pub(crate) fn read_regular(path: &Path, shown: &Path) -> Result<Vec<u8>, String> {
    let file = open(path).map_err(|e| format!("{}: {e}", safe_path(shown)))?;
    let meta = file.metadata().map_err(|e| format!("{}: {e}", safe_path(shown)))?;
    if !meta.is_file() {
        return Err(format!("{} is not a regular file: nibux does not read it (a FIFO, a device or a socket is never \
                            waited on)", safe_path(shown)));
    }
    let larger = || format!("{} is larger than {} MiB: nibux does not read it", safe_path(shown), MOST_FILE / (1024 * 1024));
    if meta.len() > MOST_FILE {
        return Err(larger());
    }
    let mut bytes = Vec::new();
    file.take(MOST_FILE + 1).read_to_end(&mut bytes).map_err(|e| format!("{}: {e}", safe_path(shown)))?;
    if bytes.len() as u64 > MOST_FILE {
        return Err(larger());                               // it grew after its size was read
    }
    Ok(bytes)
}

/// Open for reading without ever waiting on the open.
#[cfg(unix)]
fn open(path: &Path) -> std::io::Result<File> {
    use std::os::unix::fs::OpenOptionsExt;
    OpenOptions::new().read(true).custom_flags(libc::O_NONBLOCK | libc::O_CLOEXEC).open(path)
}

/// Other systems: no FIFO in the file system to wait on; the handle is still judged.
#[cfg(not(unix))]
fn open(path: &Path) -> std::io::Result<File> {
    OpenOptions::new().read(true).open(path)
}
