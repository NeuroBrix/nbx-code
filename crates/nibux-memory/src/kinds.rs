//! The readers of each kind (design page §25): memory, rules, skills, commands, subagents. A file a reader cannot use
//! goes to `refusals` with its file and why; it is never half-used.
use crate::frontmatter::{parse, Front};
use crate::{guard, imports, Catalogue, Command, Isolation, MemoryFile, Rule, Scope, Skill, Subagent, LOCAL_NAME, MEMORY_NAME, OLD_NAME};
use std::path::{Path, PathBuf};

/// The user's, the project's and the local memory files, in that order, their imports expanded.
pub(crate) fn read_memory(c: &mut Catalogue) {
    let files = [(Scope::User, c.home_dir().join(".nibux").join(MEMORY_NAME)),
                 (Scope::Project, c.project_dir().join(MEMORY_NAME)),
                 (Scope::Local, c.project_dir().join(".nibux").join(LOCAL_NAME))];
    for (scope, path) in files {
        if let Some(file) = memory_file(c, scope, &path) {
            c.memory.push(file);
        }
    }
    if has_entry(c.project_dir(), OLD_NAME) {
        c.notes.push(format!("{OLD_NAME} is no longer read: rename it {MEMORY_NAME} (design page §25)"));
    }
}

/// Whether the folder's listing holds exactly this name (a case-insensitive file system would answer `is_file` for
/// another case too: the listing does not).
fn has_entry(dir: &Path, name: &str) -> bool {
    std::fs::read_dir(dir).map(|mut e| e.any(|e| e.is_ok_and(|e| e.file_name() == name))).unwrap_or(false)
}

/// One memory file read through the guard, its imports expanded; `None` when there is none or it is refused (the
/// refusal recorded).
pub(crate) fn memory_file(c: &mut Catalogue, scope: Scope, path: &Path) -> Option<MemoryFile> {
    if !guard::present(c, path) {
        return None;
    }
    let (real, text) = guard::read_or_refuse(c, path)?;
    let text = imports::expand(c, &text, &real);
    Some(MemoryFile { scope, path: real, text })
}

/// Every `.md` file under `dir`, at any depth, sorted. A link is never walked into; one named `*.md` is kept, for the
/// guard to read or refuse.
fn markdown_under(c: &Catalogue, dir: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    for (path, kind) in guard::listing(c, dir) {
        if kind.is_dir() {
            found.extend(markdown_under(c, &path));
        } else if is_markdown(&path) {
            found.push(path);
        }
    }
    found
}

fn is_markdown(path: &Path) -> bool {
    path.extension().is_some_and(|x| x == "md")
}

/// A file's frontmatter, read through the guard, or its refusal recorded.
fn front(c: &mut Catalogue, path: &Path) -> Option<Front> {
    let (_, text) = guard::read_or_refuse(c, path)?;
    let shown = c.shown(path);
    parse(&text, &shown).map_err(|why| c.refusals.push(why)).ok()
}

pub(crate) fn read_rules(c: &mut Catalogue, scope: Scope, root: &Path) {
    for path in markdown_under(c, &root.join("rules")) {
        if let Some(f) = front(c, &path) {
            c.rules.push(Rule { scope, paths: f.list("paths"), body: f.body, path });
        }
    }
}

/// A name a skill or subagent may have: lower case letters, digits and `-`, at most 64.
pub(crate) fn good_name(name: &str) -> bool {
    !name.is_empty() && name.len() <= 64 && name.chars().all(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit() || ch == '-')
}

/// The `name` and `description` a skill or subagent must have, or the refusal recorded.
fn named(c: &mut Catalogue, f: &Front, path: &Path, folder: Option<&str>) -> Option<(String, String)> {
    let shown = c.shown(path);
    let why = match (f.text("name"), f.text("description")) {
        (None, _) => "no `name` in its frontmatter".to_string(),
        (_, None) => "no `description` in its frontmatter".to_string(),
        (Some(n), _) if !good_name(&n) => format!("the name {n:?} is not lower case letters, digits and `-` (at most 64)"),
        (Some(n), _) if folder.is_some_and(|d| d != n) => format!("the name {n:?} is not its folder's {:?}", folder.unwrap_or("")),
        (_, Some(d)) if d.trim().is_empty() || d.chars().count() > 1024 => "a `description` empty or over 1024 characters".to_string(),
        (Some(n), Some(d)) => return Some((n, d)),
    };
    c.refusals.push(format!("{shown}: {why}"));
    None
}

/// `ns`: the prefix of every name read (`<plugin>:` for a plugin's, empty otherwise).
pub(crate) fn read_skills(c: &mut Catalogue, scope: Scope, root: &Path, ns: &str) {
    let dirs: Vec<PathBuf> = guard::listing(c, &root.join("skills")).into_iter()
        .filter(|(dir, kind)| kind.is_dir() && guard::present(c, &dir.join("SKILL.md"))).map(|(dir, _)| dir).collect();
    for dir in dirs {
        let file = dir.join("SKILL.md");
        let folder = dir.file_name().map(|n| n.to_string_lossy().to_string());
        let Some(f) = front(c, &file) else { continue };
        if let Some((name, description)) = named(c, &f, &file, folder.as_deref()) {
            let skill = Skill { scope, name: format!("{ns}{name}"), description, file };
            place(c, |c| &mut c.skills, skill, "skill");
        }
    }
}

pub(crate) fn read_commands(c: &mut Catalogue, scope: Scope, root: &Path, ns: &str) {
    let base = root.join("commands");
    for file in markdown_under(c, &base) {
        let Some(f) = front(c, &file) else { continue };
        let rel = file.strip_prefix(&base).unwrap_or(&file).with_extension("");
        let name = rel.components().map(|p| p.as_os_str().to_string_lossy().to_string()).collect::<Vec<_>>().join(":");
        let command = Command { scope, name: format!("{ns}{name}"), description: f.text("description"), argument_hint: f.text("argument-hint"),
                                allowed_tools: f.list("allowed-tools"), model: f.text("model"), body: f.body, file };
        place(c, |c| &mut c.commands, command, "command");
    }
}

pub(crate) fn read_agents(c: &mut Catalogue, scope: Scope, root: &Path, ns: &str) {
    let files: Vec<PathBuf> = guard::listing(c, &root.join("agents")).into_iter()
        .filter(|(file, kind)| !kind.is_dir() && is_markdown(file)).map(|(file, _)| file).collect();
    for file in files {
        let Some(f) = front(c, &file) else { continue };
        let Some((name, description)) = named(c, &f, &file, None) else { continue };
        if let Some(isolation) = isolation(c, &f, &file) {
            let agent = Subagent { scope, name: format!("{ns}{name}"), description, tools: f.list("tools"), model: f.text("model"), isolation,
                                   prompt: f.body, file };
            place(c, |c| &mut c.agents, agent, "subagent");
        }
    }
}

/// A subagent's `isolation`: none, or `worktree`; any other value is refused by name (the subagent is not used).
fn isolation(c: &mut Catalogue, f: &Front, path: &Path) -> Option<Isolation> {
    match f.text("isolation").as_deref() {
        None => Some(Isolation::Shared),
        Some("worktree") => Some(Isolation::Worktree),
        Some(other) => {
            let shown = c.shown(path);
            c.refusals.push(format!("{shown}: no isolation {other:?}; the one there is: worktree"));
            None
        }
    }
}

/// What `place` needs of a skill, a command or a subagent.
trait Named {
    fn name(&self) -> &str;
    fn file(&self) -> &Path;
    fn scope(&self) -> Scope;
}

macro_rules! named_entry {
    ($($t:ty),*) => {$(impl Named for $t {
        fn name(&self) -> &str { &self.name }
        fn file(&self) -> &Path { &self.file }
        fn scope(&self) -> Scope { self.scope }
    })*};
}
named_entry!(Skill, Command, Subagent);

/// Add `item`. One of the same name read before (the user's, read first) is shadowed by the project's, and that is
/// said; but a plugin's entry never replaces one (review finding M11-1): it is refused by name, the earlier kept.
fn place<T: Named>(c: &mut Catalogue, list: impl Fn(&mut Catalogue) -> &mut Vec<T>, item: T, kind: &str) {
    let Some(i) = list(c).iter().position(|x| x.name() == item.name()) else {
        list(c).push(item);
        return;
    };
    let earlier = list(c)[i].file().to_path_buf();
    let earlier = c.shown(&earlier);
    if item.scope() == Scope::Plugin {
        let why = format!("{kind} {} ({}): a plugin's entry never replaces the {kind} of that name read from {earlier}; not used",
                          item.name(), c.shown(item.file()));
        c.refusals.push(why);
        return;
    }
    c.shadowed.push(format!("{kind} {}: the project's file shadows the user's ({earlier})", item.name()));
    list(c).remove(i);
    list(c).push(item);
}

/// A command's body for these arguments.
pub(crate) fn expand(body: &str, arguments: &str) -> String {
    let words = words(arguments);
    let named = body.contains("$ARGUMENTS") || (1..=9).any(|i| body.contains(&format!("${i}")));
    if !named {
        return if arguments.trim().is_empty() { body.to_string() } else { format!("{body}\nARGUMENTS: {}\n", arguments.trim()) };
    }
    let mut out = body.replace("$ARGUMENTS", arguments.trim());
    for i in (1..=9).rev() {
        out = out.replace(&format!("${i}"), words.get(i - 1).map_or("", String::as_str));
    }
    out
}

/// The arguments as words; a quoted part (`"..."` or `'...'`) is one word, without its quotes.
fn words(arguments: &str) -> Vec<String> {
    let (mut out, mut word, mut quote) = (Vec::new(), String::new(), None);
    for ch in arguments.chars() {
        match (quote, ch) {
            (None, '"' | '\'') => quote = Some(ch),
            (Some(q), _) if ch == q => quote = None,
            (None, _) if ch.is_whitespace() => {
                if !word.is_empty() {
                    out.push(std::mem::take(&mut word));
                }
            }
            _ => word.push(ch),
        }
    }
    if !word.is_empty() {
        out.push(word);
    }
    out
}
