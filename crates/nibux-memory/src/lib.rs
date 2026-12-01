//! The instruction files: every kind of Markdown file a coding agent reads, each with its own logic (design page §25).
//!
//! CONTRACT (brick 16 of NBX Code; it READS files and gives data — it decides nothing about a session; std, serde_json,
//! nibux-sandbox for its secret list; libc / windows-sys to open a file without following a link and name its handle).
//! - Takes: the user's home and the project's directory (both as the file system names them). Two roots, the same
//!   layout in both: `~/.nibux/` (user) and `<project>/.nibux/` (project).
//! - `Catalogue::load(home, project)` reads, at a session's start:
//!   - memory: `~/.nibux/nibux.md` (user), `<project>/nibux.md` (project),
//!     `<project>/.nibux/nibux.local.md` (local), in that order, their `@imports` expanded;
//!   - rules: `<root>/rules/**/*.md`, frontmatter `paths:` (globs) — without it a rule applies from the start;
//!   - skills: `<root>/skills/<name>/SKILL.md`, frontmatter `name` (= the folder) and `description` required;
//!   - commands: `<root>/commands/**/*.md`, a sub-folder is a namespace (`git/commit.md` -> `git:commit`);
//!   - subagents: `<root>/agents/*.md`, frontmatter `name`, `description` required, `tools`, `model`, `isolation`
//!     (only `worktree`: §30); the body is the subagent's system prompt.
//! - A project's skill, command or subagent shadows the user's of the same name (said in `shadowed`); a plugin's
//!   never replaces an earlier one of its name: it is refused by name (in `refusals`), the earlier kept.
//! - `system_text()` -> what the system message carries: the memory files and the rules without `paths`, each under a
//!   heading naming its file, then one line per skill (name, description, file: the body is read on use). Commands
//!   (the person's) and subagents (the `agent` tool's description lists them, design page §30) are not in it.
//! - `on_path(path)` -> the text to append to the result of a file tool that touched `path` (`unseen()`: a copy
//!   for a subagent, nothing given yet): the nested
//!   `nibux.md` of every folder from the project's root down to it, and the rules whose globs match it — each
//!   given ONCE per session. A path outside the project gives nothing.
//! - `reserve(names)`: a command or skill named as one of the front door's own commands is refused by name and
//!   not used (a built-in is never replaced).
//! - `Command::expand(arguments)` fills `$ARGUMENTS` and `$1`..`$9`; `invoke(line)` resolves a `/<name> …` task to a
//!   command's filled body or a skill's (§27); `skill_text(name)` is a skill's body read on use.
//! - `record()` -> what was read, shadowed and refused, for the session's header.
//! - Every file (memory, nested memory, imports, rules, skills, commands, subagents, plugin manifests) is read by
//!   nibux, not by a sandboxed command, so through ONE guard (`guard.rs`): as the file system names it (links
//!   resolved) inside the root it was found in — the project's files (memory, nested, local, rules, skills, commands,
//!   subagents, plugins, and every import they make) inside the project, the person's inside `~/.nibux/` —, never a
//!   secret's (the sandbox's list, which holds nibux's own `~/.nibux/{mcp,hooks,trusted}.json`), a regular file, at most
//!   256 KiB. Otherwise, in `refusals`: `[refused: <path as written> is not a file nibux reads]` (one text whether the
//!   target is missing or a secret's), or `... is larger than 256 KiB`.
//! - The folder walks (rules, commands, skills, subagents, plugins) never follow a link to a folder; a link named as
//!   a file they read goes through the guard.
//! - Imports go through the same guard, at most 5 levels deep, never a cycle, at most 64 in one memory file, each
//!   file read once in it (again, it is said already included); a word
//!   shaped as a path that is not read says the refusal in the text, a bare `@word` not read stays text.
//! - Refuses by name, in `refusals`, and does not use the file: a frontmatter it cannot read (file and line), a skill
//!   or subagent without its required fields or with a bad name, a subagent's `isolation` other than `worktree`. A `NEUROBRIX.md` at the project's root is named in
//!   `notes` with the instruction to rename it; it is not read.
//! - Plugins (§28): `<root>/plugins/<folder>/.nibux-plugin/plugin.json` (`name` required); their commands, skills,
//!   subagents named `<plugin>:<name>`, their rules read as any; their `hooks/hooks.json` and `mcp.json` NAMED in
//!   `plugins` (brick 17 and §26 run them); `<root>/plugins.json` `{"disabled": [...]}` turns one off.
//! - Every text it gives is bounded (32 000 bytes) and says where it was cut.

mod frontmatter;
mod glob;
mod guard;
mod imports;
mod invoke;
mod kinds;
mod plugins;
mod render;

pub use frontmatter::{parse as parse_frontmatter, Front};
pub use glob::matches as glob_matches;
pub use invoke::Invocation;

use serde_json::Value;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

/// The memory file's name, at every level.
pub const MEMORY_NAME: &str = "nibux.md";
/// The local memory file, under `<project>/.nibux/` (git-ignored there).
pub const LOCAL_NAME: &str = "nibux.local.md";
/// The name used before 2026-11-30: no longer read.
pub const OLD_NAME: &str = "NEUROBRIX.md";
/// The most bytes of one text given (the system message's part, or one call's addition).
pub const MOST: usize = 32_000;

/// Where a file was found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    User,
    Project,
    Local,
    Nested,
    /// Brought by a plugin (design page §28): its name is the prefix of its commands', skills' and subagents'.
    Plugin,
}

impl Scope {
    pub fn name(self) -> &'static str {
        match self {
            Scope::User => "user",
            Scope::Project => "project",
            Scope::Local => "local",
            Scope::Nested => "nested",
            Scope::Plugin => "plugin",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct MemoryFile {
    pub scope: Scope,
    pub path: PathBuf,
    /// The file's text, its imports expanded.
    pub text: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Rule {
    pub scope: Scope,
    pub path: PathBuf,
    /// The globs of the frontmatter's `paths`; empty: the rule applies from the start.
    pub paths: Vec<String>,
    pub body: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Skill {
    pub scope: Scope,
    pub name: String,
    pub description: String,
    pub file: PathBuf,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Command {
    pub scope: Scope,
    pub name: String,
    pub description: Option<String>,
    pub argument_hint: Option<String>,
    pub allowed_tools: Vec<String>,
    pub model: Option<String>,
    pub body: String,
    pub file: PathBuf,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Subagent {
    pub scope: Scope,
    pub name: String,
    pub description: String,
    pub tools: Vec<String>,
    pub model: Option<String>,
    /// Where its child runs (design page §30): the parent's project, or a git worktree of its own.
    pub isolation: Isolation,
    /// The body: the subagent's system prompt.
    pub prompt: String,
    pub file: PathBuf,
}

/// Where a subagent's child runs (frontmatter `isolation`, design page §30).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Isolation {
    /// No `isolation`: the parent's project root.
    Shared,
    /// `isolation: worktree`: a git worktree of the project's last commit, made for the child.
    Worktree,
}

/// A plugin found under `<root>/plugins/<folder>/` (design page §28).
#[derive(Debug, Clone, PartialEq)]
pub struct Plugin {
    pub name: String,
    pub version: Option<String>,
    pub description: Option<String>,
    /// The plugin's folder (its hooks see it as `NIBUX_PLUGIN_ROOT`).
    pub root: PathBuf,
    /// The root it was found under: `User` or `Project`.
    pub found_in: Scope,
    /// Its `hooks/hooks.json`, when it has one.
    pub hooks: Option<PathBuf>,
    /// Its `mcp.json`, when it has one.
    pub mcp: Option<PathBuf>,
}

/// Everything read for one session, and what was already given on a path.
#[derive(Debug, Clone)]
pub struct Catalogue {
    pub memory: Vec<MemoryFile>,
    pub rules: Vec<Rule>,
    pub skills: Vec<Skill>,
    pub commands: Vec<Command>,
    pub agents: Vec<Subagent>,
    pub plugins: Vec<Plugin>,
    pub shadowed: Vec<String>,
    pub refusals: Vec<String>,
    pub notes: Vec<String>,
    home: PathBuf,
    project: PathBuf,
    /// `~/.nibux/` as the file system names it (it may be a link to a dotfiles folder).
    user_root: PathBuf,
    seen_dirs: BTreeSet<PathBuf>,
    seen_rules: BTreeSet<PathBuf>,
}

impl Catalogue {
    /// Read every instruction file of the two roots.
    pub fn load(home: &Path, project: &Path) -> Catalogue {
        let mut c = Catalogue::empty(home, project);
        kinds::read_memory(&mut c);
        for (scope, root) in [(Scope::User, c.home.join(".nibux")), (Scope::Project, c.project.join(".nibux"))] {
            kinds::read_rules(&mut c, scope, &root);
            kinds::read_skills(&mut c, scope, &root, "");
            kinds::read_commands(&mut c, scope, &root, "");
            kinds::read_agents(&mut c, scope, &root, "");
        }
        for (scope, root) in [(Scope::User, c.home.join(".nibux")), (Scope::Project, c.project.join(".nibux"))] {
            plugins::read(&mut c, scope, &root);
        }
        c
    }

    fn empty(home: &Path, project: &Path) -> Catalogue {
        let canonical = |p: &Path| p.canonicalize().unwrap_or_else(|_| p.to_path_buf());
        let user_root = canonical(&canonical(home).join(".nibux"));
        Catalogue { memory: Vec::new(), rules: Vec::new(), skills: Vec::new(), commands: Vec::new(), agents: Vec::new(), plugins: Vec::new(),
                    shadowed: Vec::new(), refusals: Vec::new(), notes: Vec::new(), home: canonical(home),
                    project: canonical(project), user_root, seen_dirs: BTreeSet::new(), seen_rules: BTreeSet::new() }
    }

    /// What the system message carries, or nothing when no file was read.
    pub fn system_text(&self) -> Option<String> {
        render::system(self)
    }

    /// What a file tool that touched `path` (relative to the project, or absolute) adds to its result, once.
    pub fn on_path(&mut self, path: &str) -> Option<String> {
        render::on_path(self, path)
    }

    /// The same files, nothing yet given on a path: a subagent's own context reads its nested files again (§30).
    pub fn unseen(&self) -> Catalogue {
        Catalogue { seen_dirs: BTreeSet::new(), seen_rules: BTreeSet::new(), ..self.clone() }
    }

    /// The names the front door keeps for its own commands (`/help`, `/model`…): a command or a skill of one of these
    /// names is refused by name (in `refusals`) and not used — a built-in is never replaced.
    pub fn reserve(&mut self, names: &[&str]) {
        let taken = |name: &str| names.contains(&name);
        let refused: Vec<String> = self.commands.iter().filter(|x| taken(&x.name)).map(|x| (x.name.clone(), &x.file))
            .chain(self.skills.iter().filter(|s| taken(&s.name)).map(|s| (s.name.clone(), &s.file)))
            .map(|(name, file)| format!("{}: /{name} is a command built into nibux; this one is not used (rename it)", self.shown(file)))
            .collect();
        self.refusals.extend(refused);
        self.commands.retain(|x| !taken(&x.name));
        self.skills.retain(|s| !taken(&s.name));
    }

    /// What a task that starts with `/<name>` stands for (design page §27): `None` when it is an ordinary task, the
    /// refusal by name when no command or skill has that name.
    pub fn invoke(&self, line: &str) -> Option<Result<Invocation, String>> {
        invoke::invoke(self, line)
    }

    /// A skill's instructions, read now from its file (the `skill` tool's result), or the refusal by name.
    pub fn skill_text(&self, name: &str) -> Result<String, String> {
        invoke::skill_text(self, name)
    }

    /// What was read, shadowed and refused: the session's header records it.
    pub fn record(&self) -> Value {
        render::record(self)
    }

    pub(crate) fn home_dir(&self) -> &Path {
        &self.home
    }

    pub(crate) fn project_dir(&self) -> &Path {
        &self.project
    }

    pub(crate) fn user_root(&self) -> &Path {
        &self.user_root
    }

    /// A path as the model and the person read it: relative to the project, or under `~`.
    pub fn shown(&self, path: &Path) -> String {
        if let Ok(rel) = path.strip_prefix(&self.project) {
            return slashed(rel);
        }
        match path.strip_prefix(&self.home) {
            Ok(rel) => format!("~/{}", slashed(rel)),
            Err(_) => path.display().to_string(),
        }
    }
}

impl Command {
    /// The command's text for these arguments: `$ARGUMENTS` is all of them, `$1`..`$9` each one (words, quotes kept
    /// together); a body that names neither gets the arguments on a last line.
    pub fn expand(&self, arguments: &str) -> String {
        kinds::expand(&self.body, arguments)
    }
}

/// Cut `text` at `MOST` bytes (on a character boundary), saying so.
pub(crate) fn bounded(text: &str, what: &str) -> String {
    if text.len() <= MOST {
        return text.to_string();
    }
    let mut cut = MOST;
    while !text.is_char_boundary(cut) {
        cut -= 1;
    }
    format!("{}\n[{what} is cut here: {cut} of its {} bytes are shown]", &text[..cut], text.len())
}

/// A relative path with `/` between its parts on every system: the model and the journal read the same text whether
/// the session ran on Unix or on Windows (a journal replays on either).
fn slashed(rel: &Path) -> String {
    rel.components().map(|part| part.as_os_str().to_string_lossy()).collect::<Vec<_>>().join("/")
}
