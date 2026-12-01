//! The walk of a project's `.nibux/` (review finding B13-2): what is fingerprinted is what the loaders use. A link is
//! followed as they follow it: its entry holds the path it resolves to (relative to the project) and what it reaches,
//! a file's bytes or a folder walked like any. Each folder is walked once, so a loop of links ends. A link that leaves
//! the project is not fingerprinted: it is named, and the inventory refused with it.
use crate::bounded::{read_regular, MOST_ENTRIES, MOST_TOTAL};
use crate::shown::{safe, safe_path};
use crate::{persons_own, sha256_hex};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

/// Where a path resolves, links followed.
pub(crate) enum Resolved {
    /// Inside the project: its canonical path.
    Inside(PathBuf),
    Outside,
    /// Nowhere: a link to nothing, or a loop of links.
    Missing,
}

/// Where `path` resolves, against the canonical `project`.
pub(crate) fn resolve(project: &Path, path: &Path) -> Resolved {
    match path.canonicalize() {
        Ok(real) if real.starts_with(project) => Resolved::Inside(real),
        Ok(_) => Resolved::Outside,
        Err(_) => Resolved::Missing,
    }
}

/// The refusal of links that leave the project, naming each as written under the project.
pub(crate) fn leaving(names: &[String]) -> String {
    let list: String = names.iter().map(|name| format!("  {}\n", safe(name))).collect();
    format!("this project's .nibux/ holds links that leave the project:\n{list}nibux does not use them and the session \
             does not start; make each a file or a link inside the project")
}

/// One walk: what it found, the links it followed, the links that leave.
pub(crate) struct Walk {
    project: PathBuf,
    visited: HashSet<PathBuf>,
    /// (path relative to `.nibux/`, a tag and a digest): `F` a file, `L` a link to a file, `D` a link to a folder,
    /// `M` a link to nothing.
    pub(crate) found: Vec<(String, String)>,
    /// (path relative to `.nibux/`, the path it resolves to relative to the project).
    pub(crate) links: Vec<(String, String)>,
    /// The links that leave, as written under the project (`.nibux/...`).
    pub(crate) outside: Vec<String>,
    /// What the walk read so far: bytes, and entries looked at (`bounded`).
    read: u64,
    entries: usize,
}

impl Walk {
    pub(crate) fn new(project: &Path) -> Result<Walk, String> {
        let project = project.canonicalize().map_err(|e| format!("{}: {e}", project.display()))?;
        Ok(Walk { project, visited: HashSet::new(), found: Vec::new(), links: Vec::new(), outside: Vec::new(), read: 0, entries: 0 })
    }

    /// `<project>/.nibux` itself: a folder, or a link followed as any.
    pub(crate) fn top(&mut self) -> Result<(), String> {
        match resolve(&self.project, &self.project.join(".nibux")) {
            Resolved::Inside(real) if real.is_dir() => self.folder(&real, ""),
            Resolved::Outside => {
                self.outside.push(".nibux".to_string());
                Ok(())
            }
            _ => Ok(()),
        }
    }

    /// The entries of the folder at `real` (canonical), sorted, named under `prefix`.
    fn folder(&mut self, real: &Path, prefix: &str) -> Result<(), String> {
        if !self.visited.insert(real.to_path_buf()) {
            return Ok(());                                  // walked already, under another name
        }
        let error = |e: std::io::Error| format!("{}: {e}", safe_path(real));
        let mut entries = Vec::new();
        for entry in std::fs::read_dir(real).map_err(error)? {
            let entry = entry.map_err(error)?;
            entries.push((entry.file_name().to_string_lossy().into_owned(), entry.file_type().map_err(error)?));
        }
        entries.sort_by(|a, b| a.0.cmp(&b.0));
        for (name, kind) in entries {
            self.entries += 1;
            if self.entries > MOST_ENTRIES {
                return Err(format!("this project's .nibux/ reaches more than {MOST_ENTRIES} entries (a link to a large \
                                    folder?): nibux does not fingerprint it and the session does not start"));
            }
            let relative = if prefix.is_empty() { name.clone() } else { format!("{prefix}/{name}") };
            let path = real.join(&name);
            if persons_own(&relative) {
                continue;
            } else if kind.is_symlink() {
                self.link(&path, &relative)?;
            } else if kind.is_dir() {
                self.folder(&path, &relative)?;
            } else {
                let bytes = self.read(&path, &path)?;
                self.found.push((relative, format!("F{}", sha256_hex(&bytes))));
            }
        }
        Ok(())
    }

    /// The bytes of the regular file `real` (`shown` in a refusal), counted against the walk's bound.
    fn read(&mut self, real: &Path, shown: &Path) -> Result<Vec<u8>, String> {
        let bytes = read_regular(real, shown)?;
        self.read += bytes.len() as u64;
        if self.read > MOST_TOTAL {
            return Err(format!("this project's .nibux/ reaches more than {} MiB of files (a link to a large folder?): \
                                nibux does not fingerprint it and the session does not start", MOST_TOTAL / (1024 * 1024)));
        }
        Ok(bytes)
    }

    /// A link at `path`: refused when it leaves, else its target path and what it reaches.
    fn link(&mut self, path: &Path, relative: &str) -> Result<(), String> {
        let real = match resolve(&self.project, path) {
            Resolved::Inside(real) => real,
            Resolved::Outside => {
                self.outside.push(format!(".nibux/{relative}"));
                return Ok(());
            }
            Resolved::Missing => {
                let text = std::fs::read_link(path).map_err(|e| format!("{}: {e}", safe_path(path)))?;
                self.found.push((relative.to_string(), format!("M{}", sha256_hex(text.as_os_str().as_encoded_bytes()))));
                return Ok(());
            }
        };
        let target = real.strip_prefix(&self.project).unwrap_or(&real).to_string_lossy().replace('\\', "/");
        self.links.push((relative.to_string(), target.clone()));
        if real.is_dir() {
            self.found.push((relative.to_string(), format!("D{}", sha256_hex(target.as_bytes()))));
            return self.folder(&real, relative);
        }
        let bytes = self.read(&real, path)?;
        let reached = format!("{target}\0{}", sha256_hex(&bytes));
        self.found.push((relative.to_string(), format!("L{}", sha256_hex(reached.as_bytes()))));
        Ok(())
    }
}
