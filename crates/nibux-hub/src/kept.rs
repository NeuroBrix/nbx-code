//! A small file of the person's under `~/.nibux` (the hub's login, the update check's record): read without following
//! a link and only when it is a regular file, within a bound; written as a new file beside it (a name of this
//! process, mode 0600 on Unix), then renamed over it, so a reader never sees half of one.
use std::io::Read as _;
use std::io::Write as _;
use std::path::Path;

/// Why a file could not be read or written; the caller says it in its own words.
#[derive(Debug, PartialEq)]
pub enum Refused {
    /// A link at the file's place: never read nor written through.
    Link,
    /// Something at the file's place that is not a regular file (a folder, a pipe).
    NotRegular,
    /// What the system said.
    Io(String),
}

fn is_link(file: &Path) -> bool {
    std::fs::symlink_metadata(file).is_ok_and(|m| m.file_type().is_symlink())
}

/// Nothing at `file`'s place, or a regular file.
pub fn writable(file: &Path) -> Result<(), Refused> {
    match std::fs::symlink_metadata(file) {
        Ok(m) if m.file_type().is_symlink() => Err(Refused::Link),
        Ok(m) if !m.is_file() => Err(Refused::NotRegular),
        _ => Ok(()),
    }
}

/// The file's text, at most `most` bytes of it; `None` when there is none.
pub fn read(file: &Path, most: u64) -> Result<Option<String>, Refused> {
    writable(file)?;                         // a link or a folder, said as such (Windows opens neither as a file)
    let mut handle = match no_follow().open(file) {
        Ok(handle) => handle,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(_) if is_link(file) => return Err(Refused::Link),
        Err(e) => return Err(Refused::Io(e.to_string())),
    };
    let found = handle.metadata().map_err(|e| Refused::Io(e.to_string()))?;
    if found.file_type().is_symlink() {
        return Err(Refused::Link);
    }
    if !found.is_file() {
        return Err(Refused::NotRegular);
    }
    let mut text = String::new();
    std::io::Read::by_ref(&mut handle).take(most).read_to_string(&mut text).map_err(|e| Refused::Io(e.to_string()))?;
    Ok(Some(text))
}

/// Opening for reading without following a link, and without waiting on a pipe.
fn no_follow() -> std::fs::OpenOptions {
    let mut options = std::fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;      // the link itself, never what it points to
        options.custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
    }
    options
}

/// `text` as the whole new file: written beside it (made new here), then renamed over it; its folder made first.
pub fn write(file: &Path, text: &str) -> Result<(), Refused> {
    if is_link(file) {
        return Err(Refused::Link);
    }
    let io = |e: std::io::Error| Refused::Io(e.to_string());
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir).map_err(|e| Refused::Io(format!("{}: {e}", dir.display())))?;
    }
    let fresh = file.with_extension(format!("{}.new", std::process::id()));
    let _ = std::fs::remove_file(&fresh);                           // one a crash of this same pid left
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut out = options.open(&fresh).map_err(io)?;
    let written = out.write_all(text.as_bytes()).and_then(|()| out.sync_all()).and_then(|()| std::fs::rename(&fresh, file));
    if let Err(e) = written {
        let _ = std::fs::remove_file(&fresh);
        return Err(io(e));
    }
    Ok(())
}

/// The file removed; false when there was none. A link at its place is refused.
pub fn remove(file: &Path) -> Result<bool, Refused> {
    if is_link(file) {
        return Err(Refused::Link);
    }
    match std::fs::remove_file(file) {
        Ok(()) => Ok(true),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(Refused::Io(e.to_string())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("nibux-kept-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn a_file_is_written_whole_read_back_within_its_bound_and_removed() {
        let file = dir("whole").join("sub").join("f.json");
        assert_eq!(read(&file, 10), Ok(None), "none yet");
        write(&file, "0123456789abc").unwrap();
        assert_eq!(read(&file, 10), Ok(Some("0123456789".to_string())));
        write(&file, "new").unwrap();
        assert_eq!(read(&file, 10), Ok(Some("new".to_string())), "replaced whole");
        assert_eq!(std::fs::read_dir(file.parent().unwrap()).unwrap().count(), 1, "no file left beside it");
        assert_eq!(remove(&file), Ok(true));
        assert_eq!(remove(&file), Ok(false));
    }

    #[test]
    fn a_folder_at_the_files_place_is_said_as_such() {
        let file = dir("folder").join("f.json");
        std::fs::create_dir_all(&file).unwrap();
        assert_eq!(read(&file, 10), Err(Refused::NotRegular));
        assert_eq!(writable(&file), Err(Refused::NotRegular));
    }

    #[cfg(unix)]
    #[test]
    fn a_link_is_never_read_nor_written_through() {
        let base = dir("link");
        std::fs::create_dir_all(&base).unwrap();
        let target = base.join("target");
        std::fs::write(&target, "secret").unwrap();
        let file = base.join("f.json");
        std::os::unix::fs::symlink(&target, &file).unwrap();
        assert_eq!(read(&file, 10), Err(Refused::Link));
        assert_eq!(write(&file, "x"), Err(Refused::Link));
        assert_eq!(remove(&file), Err(Refused::Link));
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "secret");
    }
}
