//! A path as the person names it, and as a program is given it: on Windows without the `\\?\` prefix `canonicalize`
//! gives. PowerShell's `Set-Location` does not take that form (a command would look at every folder from `C:\` down,
//! refused in the container), Windows PowerShell refuses a script named with it, and a person never writes it: the
//! project's path on screen, in the journal's header, as the key of its trust, a worktree's path, a plugin's root.
//! The one rule of the project for it; a path that needs the prefix (neither a drive's nor a share's) keeps it.
use std::path::{Path, PathBuf};

/// `path` (canonical) as the person names it. Unchanged on the other systems, where `\\?\` is no prefix.
pub fn plain_path(path: &Path) -> PathBuf {
    if cfg!(windows) { windows_named(path) } else { path.to_path_buf() }
}

/// The Windows rule itself, on any system: what the Windows sandbox uses (its pure parts are tested everywhere).
pub(crate) fn windows_named(path: &Path) -> PathBuf {
    path.to_str().and_then(without_verbatim).map_or_else(|| path.to_path_buf(), PathBuf::from)
}

/// `text` without Windows' verbatim prefix: `\\?\C:\…` is `C:\…`, `\\?\UNC\server\share\…` is `\\server\share\…`.
/// `None` when there is no prefix to lose, or when the path needs it (`\\?\Volume{…}\…`).
fn without_verbatim(text: &str) -> Option<String> {
    if let Some(share) = text.strip_prefix(r"\\?\UNC\") {
        return Some(format!(r"\\{share}"));
    }
    text.strip_prefix(r"\\?\").filter(|rest| rest.as_bytes().get(1) == Some(&b':')).map(str::to_string)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_drives_or_a_shares_path_loses_the_prefix_and_another_keeps_it() {
        assert_eq!(without_verbatim(r"\\?\C:\Users\you\work").as_deref(), Some(r"C:\Users\you\work"));
        assert_eq!(without_verbatim(r"\\?\UNC\server\share\work").as_deref(), Some(r"\\server\share\work"));
        assert_eq!(without_verbatim(r"\\?\Volume{1234}\work"), None, "a path that needs the prefix keeps it");
        assert_eq!(without_verbatim(r"C:\work"), None);
        assert_eq!(without_verbatim("/work/p"), None);
    }

    #[test]
    fn a_path_is_changed_on_windows_only() {
        let named = plain_path(Path::new(r"\\?\C:\Users\you\work"));
        let expected = if cfg!(windows) { PathBuf::from(r"C:\Users\you\work") } else { PathBuf::from(r"\\?\C:\Users\you\work") };
        assert_eq!(named, expected, "elsewhere \\\\?\\ is no prefix, only a name");
        assert_eq!(plain_path(Path::new("/work/p")), PathBuf::from("/work/p"));
        assert_eq!(windows_named(Path::new(r"\\?\C:\p")), PathBuf::from(r"C:\p"), "the Windows rule, on any system");
    }
}
