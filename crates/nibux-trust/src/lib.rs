//! Trusting a project on first use (design page §29).
//!
//! CONTRACT (brick 18 of NBX Code; it READS the project's `.nibux/` and the person's decisions, and WRITES a decision
//! the person took — it decides nothing else; std, serde_json).
//! - `Inventory::of(project)`: every file under `<project>/.nibux/` but nibux's own and the person's own (`sessions/`,
//!   `.gitignore`, `nibux.local.md`, the chat's `history`, at its top: `PERSONS_OWN`, nothing else), as (kind, relative path); its
//!   `fingerprint`: SHA-256 over each path and content in sorted order, `sha256:<hex>`. A link is followed as the
//!   loaders follow it: its target path and what it reaches are fingerprinted (`walk.rs`); one leaving the project
//!   refuses the inventory by name. `read_inside(project, file)`: the loaders' read of a `.nibux/` file, the same rule.
//! - `Store::load(home)`: the decisions in `~/.nibux/trusted.json` (`{"projects": {"<path>": {"fingerprint",
//!   "trusted_at", "files"}}}`); `status(project, inventory)` -> `Nothing` / `Trusted` / `Unknown` / `Changed`;
//!   `trust(project, inventory)` records the decision (a temporary file renamed over: never half-written).
//! - The store is under the person's home: a project cannot trust itself.
//! - Refuses by name: a `trusted.json` of another shape (nothing is trusted from it), a `.nibux/` it cannot read.
//! - `shown()` and every refusal print names made safe (`safe`: control characters escaped, one file one line), each
//!   kind with one plain line of what it can do (commands pre-approve tools, hooks and MCP servers run programs,
//!   `rules.json` / `network.json` widen what is allowed, `settings.json` / `settings.local.json` may change the server,
//!   the model, the proxy and the approval mode).
//! - `sha256(bytes)`: our own (rule 4), checked against the standard's vectors.

mod bounded;
mod sha256;
mod shown;
mod walk;

pub use sha256::sha256_hex;
pub use shown::safe;

use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};
use shown::safe_path;
use walk::{Resolved, Walk};

/// A project's key in the store: its path as the file system names it (canonical), and as the person does
/// (`nibux_sandbox::plain_path`: on Windows without the `\\?\` prefix `canonicalize` gives).
fn key(project: &Path) -> String {
    let real = project.canonicalize().unwrap_or_else(|_| project.to_path_buf());
    nibux_sandbox::plain_path(&real).display().to_string()
}

/// What a project's `.nibux/` brings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Inventory {
    /// (kind, path relative to `.nibux/`), sorted by path. The kind is the path's first part.
    pub files: Vec<(String, String)>,
    /// (path relative to `.nibux/`, the path it resolves to relative to the project) of each link followed.
    pub links: Vec<(String, String)>,
    pub fingerprint: String,
}

impl Inventory {
    /// Refused by name when a link under `.nibux/` (or `.nibux` itself) leaves the project.
    pub fn of(project: &Path) -> Result<Inventory, String> {
        let mut walk = Walk::new(project)?;
        walk.top()?;
        if !walk.outside.is_empty() {
            return Err(walk::leaving(&walk.outside));
        }
        let mut found = walk.found;
        found.sort_by(|a, b| a.0.cmp(&b.0));
        let lines: String = found.iter().map(|(path, digest)| format!("{path}\0{digest}\n")).collect();
        let fingerprint = format!("sha256:{}", sha256_hex(lines.as_bytes()));
        let files = found.into_iter().map(|(path, _)| (path.split('/').next().unwrap_or("").to_string(), path)).collect();
        Ok(Inventory { files, links: walk.links, fingerprint })
    }

    /// The list as the person reads it: one line per kind and what it can do, its files after it, each name made
    /// safe to print (`shown.rs`).
    pub fn shown(&self) -> String {
        shown::list(self)
    }
}

/// The names at the top of `.nibux/` that are nibux's own or the person's own: the journal's sessions, its
/// `.gitignore`, the person's memory file, the chat's history (the lines the person typed). Nothing else: a loader
/// takes any other name.
pub const PERSONS_OWN: [&str; 4] = ["sessions", ".gitignore", "nibux.local.md", "history"];

/// Whether a path relative to `.nibux/` is one of `PERSONS_OWN` or lies under one (never part of what is trusted).
pub fn persons_own(relative: &str) -> bool {
    PERSONS_OWN.contains(&relative.split('/').next().unwrap_or(""))
}

/// The text of a file under the project's `.nibux/` that a loader uses (`rules.json`, `network.json`, `hooks.json`,
/// `mcp.json`, a plugin's), `None` when there is none. Its links are followed as the inventory follows them: one that
/// leaves the project is refused by name, so what is used is what was trusted.
pub fn read_inside(project: &Path, file: &Path) -> Result<Option<String>, String> {
    let project = project.canonicalize().map_err(|e| format!("{}: {e}", project.display()))?;
    let real = match walk::resolve(&project, file) {
        Resolved::Inside(real) => real,
        Resolved::Outside => return Err(walk::leaving(&[file.strip_prefix(&project).unwrap_or(file).display().to_string()])),
        Resolved::Missing if std::fs::metadata(file).is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound) => return Ok(None),
        Resolved::Missing => return Err(format!("{}: cannot be resolved", safe_path(file))),
    };
    let bytes = bounded::read_regular(&real, file)?;
    String::from_utf8(bytes).map(Some).map_err(|_| format!("{}: not UTF-8 text", safe_path(file)))
}

/// What the person decided before about this project.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Status {
    /// The project's `.nibux/` brings nothing to trust.
    Nothing,
    Trusted,
    /// Never accepted.
    Unknown,
    /// Accepted with another content (`was`: the fingerprint then).
    Changed { was: String },
}

impl Status {
    pub fn name(&self) -> &'static str {
        match self {
            Status::Nothing => "nothing",
            Status::Trusted => "trusted",
            Status::Unknown => "unknown",
            Status::Changed { .. } => "changed",
        }
    }
}

/// The person's decisions, `~/.nibux/trusted.json`.
#[derive(Debug, Clone)]
pub struct Store {
    file: PathBuf,
    doc: Value,
}

impl Store {
    pub fn load(home: &Path) -> Result<Store, String> {
        let file = home.join(".nibux").join("trusted.json");
        let doc = match std::fs::read_to_string(&file) {
            Ok(text) => serde_json::from_str::<Value>(&text).ok().filter(|d| d["projects"].is_object()).ok_or_else(|| format!(
                "{}: not of the shape {{\"projects\": {{\"<project>\": {{\"fingerprint\", \"trusted_at\", \"files\"}}}}}}: \
                 nothing is trusted from it; correct it or remove it", file.display()))?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => json!({"projects": {}}),
            Err(e) => return Err(format!("{}: {e}", file.display())),
        };
        Ok(Store { file, doc })
    }

    pub fn status(&self, project: &Path, inventory: &Inventory) -> Status {
        if inventory.files.is_empty() {
            return Status::Nothing;
        }
        match self.doc["projects"][key(project)]["fingerprint"].as_str() {
            None => Status::Unknown,
            Some(was) if was == inventory.fingerprint => Status::Trusted,
            Some(was) => Status::Changed { was: was.to_string() },
        }
    }

    pub fn trust(&mut self, project: &Path, inventory: &Inventory) -> Result<(), String> {
        let at = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
        self.doc["projects"][key(project)] = json!({"fingerprint": inventory.fingerprint, "trusted_at": at, "files": inventory.files.len()});
        let dir = self.file.parent().unwrap_or(Path::new("."));
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        let temporary = self.file.with_extension(format!("json.{}", std::process::id()));
        let text = serde_json::to_string_pretty(&self.doc).map_err(|e| e.to_string())?;
        std::fs::write(&temporary, text + "\n").map_err(|e| format!("{}: {e}", temporary.display()))?;
        std::fs::rename(&temporary, &self.file).map_err(|e| format!("{}: {e}", self.file.display()))
    }
}


#[cfg(all(test, windows))]
mod tests {
    #[test]
    fn a_projects_key_is_its_path_as_the_person_names_it() {
        let dir = std::env::temp_dir();
        let key = super::key(&dir);
        assert!(!key.starts_with(r"\\?\"), "{key}");
        assert_eq!(std::path::Path::new(&key).canonicalize().unwrap(), dir.canonicalize().unwrap());
    }
}
