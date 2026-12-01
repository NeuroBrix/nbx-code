//! Directories held empty for a long-lived program (design page §20, §26; review finding B9-1). bubblewrap lays a read-only
//! directory (`.git`, `.nibux`) over the writable project only if it exists when the program starts, and a long-lived
//! program's mounts are made once. So a missing one is made empty first, to be laid read-only like a real one: the
//! program can then neither `git init` the project nor plant a hook. git ignores an empty `.git` (no repository is
//! found in it; a parent folder's repository still is).
use std::path::PathBuf;

/// What says a directory is still the one made: its device and inode (Unix), its creation time (Windows).
#[cfg(unix)]
fn identity(m: &std::fs::Metadata) -> (u64, u64) {
    use std::os::unix::fs::MetadataExt;
    (m.dev(), m.ino())
}

#[cfg(windows)]
fn identity(m: &std::fs::Metadata) -> (u64, u64) {
    use std::os::windows::fs::MetadataExt;
    (m.creation_time(), 0)
}

/// The directories nibux made, each with its identity (`identity`).
/// Dropped, each is removed if it is still that directory and still empty; anything else is left as it is.
#[derive(Debug, Default)]
pub(crate) struct Held(Vec<(PathBuf, u64, u64)>);

impl Held {
    /// Make each of `dirs` that does not exist, empty. One that exists (whatever it is) is not nibux's: not held.
    pub(crate) fn make(dirs: impl IntoIterator<Item = PathBuf>) -> std::io::Result<Held> {
        let mut held = Held::default();
        for dir in dirs {
            match std::fs::create_dir(&dir) {
                Ok(()) => {
                    let made = std::fs::symlink_metadata(&dir)?;
                    let (a, b) = identity(&made);
                    held.0.push((dir, a, b));
                }
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(e) => return Err(e),             // `held` dropped: what it made so far is removed
            }
        }
        Ok(held)
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        for (dir, a, b) in &self.0 {
            let same = std::fs::symlink_metadata(dir).is_ok_and(|m| m.is_dir() && identity(&m) == (*a, *b));
            if same {
                let _ = std::fs::remove_dir(dir);    // removes an EMPTY directory only: one holding anything stays
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn root(name: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!("nibux-held-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        root
    }

    #[test]
    fn a_missing_directory_is_made_and_removed_one_there_before_is_never_held() {
        let r = root("made");
        std::fs::create_dir(r.join("before")).unwrap();
        let held = Held::make([r.join("made"), r.join("before")]).unwrap();
        assert!(r.join("made").is_dir());
        drop(held);
        assert!(!r.join("made").exists() && r.join("before").is_dir());
        let _ = std::fs::remove_dir_all(&r);
    }

    #[test]
    fn a_held_directory_that_holds_something_or_was_replaced_is_left() {
        let r = root("left");
        let held = Held::make([r.join("filled"), r.join("replaced")]).unwrap();
        std::fs::write(r.join("filled/x"), "x").unwrap();
        std::fs::create_dir(r.join("other")).unwrap();              // made while the held one lives: another inode
        std::fs::remove_dir(r.join("replaced")).unwrap();
        std::fs::rename(r.join("other"), r.join("replaced")).unwrap(); // someone else's now, though empty
        drop(held);
        assert!(r.join("filled/x").exists() && r.join("replaced").is_dir());
        let _ = std::fs::remove_dir_all(&r);
    }
}
