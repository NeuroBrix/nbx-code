//! The texts given: the system message's part, a file tool's addition, the header's record (design page §25).
use crate::{bounded, glob_matches, kinds, Catalogue, Scope, MEMORY_NAME};
use serde_json::{json, Value};
use std::path::{Component, Path, PathBuf};

/// The memory files, the rules that apply from the start, one line per skill; each under a heading naming its file.
/// (The heading of the whole is the context's, brick 6.)
pub(crate) fn system(c: &Catalogue) -> Option<String> {
    let mut parts: Vec<String> = c.memory.iter()
        .map(|m| format!("## {} ({} memory)\n{}", c.shown(&m.path), m.scope.name(), m.text.trim_end())).collect();
    parts.extend(c.rules.iter().filter(|r| r.paths.is_empty())
        .map(|r| format!("## {} ({} rule)\n{}", c.shown(&r.path), r.scope.name(), r.body.trim_end())));
    if !c.skills.is_empty() {
        let lines: Vec<String> = c.skills.iter().map(|s| format!("- {}: {} (file: {})", s.name, s.description, c.shown(&s.file))).collect();
        parts.push(format!("## Skills: read a skill's file before you follow it\n{}", lines.join("\n")));
    }
    if parts.is_empty() {
        return None;
    }
    Some(bounded(&parts.join("\n\n"), "the instruction files' text"))
}

/// The project-relative path a tool named, or `None` when it lies outside the project.
fn relative(c: &Catalogue, path: &str) -> Option<PathBuf> {
    let p = Path::new(path);
    let rel = if p.is_absolute() { p.strip_prefix(c.project_dir()).ok()?.to_path_buf() } else { p.to_path_buf() };
    let clean: PathBuf = rel.components().filter(|part| *part != Component::CurDir).collect();
    if clean.components().any(|part| !matches!(part, Component::Normal(_))) {
        return None;                                         // `..` or a root: not a path inside the project
    }
    Some(clean)
}

/// The nested memory files from the project's root down to `path`, and the scoped rules matching it, each once.
pub(crate) fn on_path(c: &mut Catalogue, path: &str) -> Option<String> {
    let rel = relative(c, path)?;
    let mut parts = nested_memory(c, &rel);
    let shown = rel.to_string_lossy().replace('\\', "/");
    let rules: Vec<usize> = (0..c.rules.len())
        .filter(|&i| !c.rules[i].paths.is_empty() && !c.seen_rules.contains(&c.rules[i].path)
                      && c.rules[i].paths.iter().any(|g| glob_matches(g, &shown)))
        .collect();
    for i in rules {
        let rule = c.rules[i].clone();
        c.seen_rules.insert(rule.path.clone());
        parts.push(format!("[rule] {} (for {}):\n{}", c.shown(&rule.path), rule.paths.join(", "), rule.body.trim_end()));
    }
    if parts.is_empty() {
        return None;
    }
    Some(bounded(&parts.join("\n\n"), "this addition of instruction files"))
}

/// Every folder from the project's root (excluded: its file is in the system message) down to `rel`'s folder.
fn nested_memory(c: &mut Catalogue, rel: &Path) -> Vec<String> {
    let full = c.project_dir().join(rel);
    let last = if full.is_dir() { rel.components().count() } else { rel.components().count().saturating_sub(1) };
    let mut parts = Vec::new();
    let mut dir = c.project_dir().to_path_buf();
    for part in rel.components().take(last) {
        dir.push(part);
        if !c.seen_dirs.insert(dir.clone()) {
            continue;
        }
        if let Some(file) = kinds::memory_file(c, Scope::Nested, &dir.join(MEMORY_NAME)) {
            parts.push(format!("[memory] {}, read for this folder:\n{}", c.shown(&file.path), file.text.trim_end()));
        }
    }
    parts
}

/// What was read, shadowed and refused.
pub(crate) fn record(c: &Catalogue) -> Value {
    let named = |name: &str, file: &Path, scope: Scope| json!({"name": name, "file": c.shown(file), "scope": scope.name()});
    json!({
        "memory": c.memory.iter().map(|m| json!({"scope": m.scope.name(), "path": c.shown(&m.path), "bytes": m.text.len()})).collect::<Vec<_>>(),
        "rules": c.rules.iter().map(|r| json!({"path": c.shown(&r.path), "scope": r.scope.name(), "paths": r.paths, "bytes": r.body.len()})).collect::<Vec<_>>(),
        "skills": c.skills.iter().map(|s| named(&s.name, &s.file, s.scope)).collect::<Vec<_>>(),
        "commands": c.commands.iter().map(|x| named(&x.name, &x.file, x.scope)).collect::<Vec<_>>(),
        "agents": c.agents.iter().map(|a| named(&a.name, &a.file, a.scope)).collect::<Vec<_>>(),
        "plugins": c.plugins.iter().map(|p| json!({"name": p.name, "version": p.version, "root": c.shown(&p.root),
                                                    "found_in": p.found_in.name(), "hooks": p.hooks.is_some(),
                                                    "mcp": p.mcp.is_some()})).collect::<Vec<_>>(),
        "shadowed": c.shadowed,
        "refusals": c.refusals,
        "notes": c.notes,
    })
}
