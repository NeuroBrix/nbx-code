//! A path as the person names it: canonical (links resolved), and on Windows without the `\\?\` prefix
//! `canonicalize` gives there. The project's path is shown on every line that names a file of it, recorded in the
//! header, and is the key of its trust: `C:\Users\you\work`, never `\\?\C:\Users\you\work`. A path that needs the
//! prefix (neither a drive's nor a share's) keeps it.
use std::path::{Path, PathBuf};

/// `path` canonical, as the person names it.
pub(crate) fn real(path: &Path) -> std::io::Result<PathBuf> {
    path.canonicalize().map(|real| plain(&real))
}

/// The project: the working directory, as the person names it.
pub(crate) fn project() -> Result<PathBuf, String> {
    std::env::current_dir().and_then(|d| real(&d)).map_err(|e| format!("the project directory: {e}"))
}

/// `path` (already canonical) without the `\\?\` prefix: as a program is given it (Windows PowerShell refuses a
/// script named with the prefix), and as the person reads it.
#[cfg(windows)]
pub(crate) fn plain(path: &Path) -> PathBuf {
    let Some(text) = path.to_str() else { return path.to_path_buf() };
    if let Some(share) = text.strip_prefix(r"\\?\UNC\") {
        return PathBuf::from(format!(r"\\{share}"));
    }
    match text.strip_prefix(r"\\?\") {
        Some(rest) if rest.as_bytes().get(1) == Some(&b':') => PathBuf::from(rest),
        _ => path.to_path_buf(),
    }
}

#[cfg(not(windows))]
pub(crate) fn plain(path: &Path) -> PathBuf {
    path.to_path_buf()
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_project_is_named_as_the_person_names_it() {
        let project = super::project().unwrap();
        assert!(project.is_absolute() && project.is_dir(), "{}", project.display());
        assert!(!project.to_string_lossy().starts_with(r"\\?\"), "{}", project.display());
    }

    #[cfg(windows)]
    #[test]
    fn a_drives_or_a_shares_path_loses_the_prefix_and_another_keeps_it() {
        use std::path::{Path, PathBuf};
        assert_eq!(super::plain(Path::new(r"\\?\C:\Users\you\work")), PathBuf::from(r"C:\Users\you\work"));
        assert_eq!(super::plain(Path::new(r"\\?\UNC\server\share\work")), PathBuf::from(r"\\server\share\work"));
        assert_eq!(super::plain(Path::new(r"\\?\Volume{1234}\work")), PathBuf::from(r"\\?\Volume{1234}\work"));
    }
}
