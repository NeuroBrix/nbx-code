//! A path as the person names it: canonical (links resolved), and on Windows without the `\\?\` prefix
//! `canonicalize` gives there (`nibux_sandbox::plain_path`, the one rule for it). The project's path is shown on every
//! line that names a file of it, recorded in the header, and is the key of its trust: `C:\Users\you\work`, never
//! `\\?\C:\Users\you\work`.
use std::path::{Path, PathBuf};

/// `path` canonical, as the person names it.
pub(crate) fn real(path: &Path) -> std::io::Result<PathBuf> {
    path.canonicalize().map(|real| nibux_sandbox::plain_path(&real))
}

/// The project: the working directory, as the person names it.
pub(crate) fn project() -> Result<PathBuf, String> {
    std::env::current_dir().and_then(|d| real(&d)).map_err(|e| format!("the project directory: {e}"))
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_project_is_named_as_the_person_names_it() {
        let project = super::project().unwrap();
        assert!(project.is_absolute() && project.is_dir(), "{}", project.display());
        assert!(!project.to_string_lossy().starts_with(r"\\?\"), "{}", project.display());
    }
}
