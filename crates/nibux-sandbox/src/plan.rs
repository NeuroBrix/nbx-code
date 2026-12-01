//! "Everything beneath a root but some paths", as the grants an allow-only enforcer can express (design page §20).
//! Landlock grants a right to a whole tree and can never carve an exception out of it; this module reads the disk
//! and says which trees get the right whole, and which ancestors of an exception get only their listing.
use std::path::{Path, PathBuf};

/// What one path is granted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Grant {
    /// The right for the path and everything beneath it.
    Tree,
    /// Only listing the directory: an exception lies beneath, its children are planned one by one.
    ListOnly,
}

/// The grants that give `root` and everything beneath it, but nothing of any path in `except` (nor beneath it).
/// A path that does not exist gives nothing; an exception outside `root` changes nothing.
pub(crate) fn allowed(root: &Path, except: &[PathBuf]) -> Vec<(PathBuf, Grant)> {
    let mut grants = Vec::new();
    plan(root, except, &mut grants);
    grants
}

fn plan(path: &Path, except: &[PathBuf], grants: &mut Vec<(PathBuf, Grant)>) {
    if except.iter().any(|x| path.starts_with(x)) || std::fs::symlink_metadata(path).is_err() {
        return;
    }
    let beneath = except.iter().any(|x| x.starts_with(path) && x != path);
    if !beneath {
        grants.push((path.to_path_buf(), Grant::Tree));
        return;
    }
    grants.push((path.to_path_buf(), Grant::ListOnly));
    let Ok(children) = std::fs::read_dir(path) else { return };
    let mut children: Vec<PathBuf> = children.flatten().map(|e| e.path()).collect();
    children.sort();
    for child in children {
        let is_dir = std::fs::symlink_metadata(&child).map(|m| m.is_dir()).unwrap_or(false);
        if is_dir {
            plan(&child, except, grants);
        } else if !except.iter().any(|x| child.starts_with(x)) {
            grants.push((child, Grant::Tree));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tree(name: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!("nibux-plan-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        for d in ["home/.ssh", "home/.config/gh", "home/.config/nvim", "home/work"] {
            std::fs::create_dir_all(root.join(d)).unwrap();
        }
        for f in ["home/.ssh/id_rsa", "home/.config/gh/hosts.yml", "home/.config/nvim/init.lua", "home/notes.txt"] {
            std::fs::write(root.join(f), "x").unwrap();
        }
        root.canonicalize().unwrap()
    }

    #[test]
    fn a_tree_with_no_exception_is_granted_whole() {
        let r = tree("whole");
        assert_eq!(allowed(&r.join("home/work"), &[r.join("home/.ssh")]), [(r.join("home/work"), Grant::Tree)]);
        let _ = std::fs::remove_dir_all(&r);
    }

    #[test]
    fn an_exception_leaves_its_ancestors_only_their_listing_and_every_sibling_whole() {
        let r = tree("except");
        let h = r.join("home");
        let got = allowed(&h, &[h.join(".ssh"), h.join(".config/gh")]);
        assert_eq!(got, [(h.clone(), Grant::ListOnly), (h.join(".config"), Grant::ListOnly),
                         (h.join(".config/nvim"), Grant::Tree), (h.join("notes.txt"), Grant::Tree), (h.join("work"), Grant::Tree)]);
        assert!(!got.iter().any(|(p, _)| p.starts_with(h.join(".ssh")) || p.starts_with(h.join(".config/gh"))), "nothing of an exception");
        let _ = std::fs::remove_dir_all(&r);
    }

    #[test]
    fn an_excepted_root_or_a_missing_path_gives_nothing_and_an_outside_exception_changes_nothing() {
        let r = tree("edges");
        assert!(allowed(&r.join("home/.ssh"), &[r.join("home/.ssh")]).is_empty());
        assert!(allowed(&r.join("absent"), &[]).is_empty());
        assert_eq!(allowed(&r.join("home/work"), &[PathBuf::from("/elsewhere")]), [(r.join("home/work"), Grant::Tree)]);
        let _ = std::fs::remove_dir_all(&r);
    }
}
