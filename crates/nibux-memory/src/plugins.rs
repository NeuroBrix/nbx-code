//! Plugins (design page §28): a manifest bundling commands, subagents, skills, rules, hooks and MCP servers. Read here
//! as data: the commands, skills and subagents named `<plugin>:<name>`, the rules as any; the hooks and MCP files are
//! only NAMED (brick 17 and §26 run them).
use crate::kinds::{good_name, read_agents, read_commands, read_rules, read_skills};
use crate::{guard, Catalogue, Plugin, Scope};
use serde_json::Value;
use std::path::{Path, PathBuf};

const MANIFEST: &str = ".nibux-plugin/plugin.json";

/// Every plugin under `<root>/plugins/`, sorted by folder; what cannot be used is refused or noted by name.
pub(crate) fn read(c: &mut Catalogue, found_in: Scope, root: &Path) {
    let disabled = disabled(c, root);
    let folders: Vec<PathBuf> = guard::listing(c, &root.join("plugins")).into_iter()
        .filter(|(_, kind)| kind.is_dir()).map(|(folder, _)| folder).collect();
    for folder in folders {
        let Some(plugin) = manifest(c, found_in, &folder) else { continue };
        if disabled.contains(&plugin.name) {
            c.notes.push(format!("plugin {} ({}) is disabled by {}", plugin.name, c.shown(&folder), c.shown(&root.join("plugins.json"))));
            continue;
        }
        if c.plugins.iter().any(|p| p.name == plugin.name) {
            c.refusals.push(format!("{}: a plugin named {:?} is already read; this one is not used", c.shown(&folder), plugin.name));
            continue;
        }
        let ns = format!("{}:", plugin.name);
        read_rules(c, Scope::Plugin, &folder);
        read_skills(c, Scope::Plugin, &folder, &ns);
        read_commands(c, Scope::Plugin, &folder, &ns);
        read_agents(c, Scope::Plugin, &folder, &ns);
        c.plugins.push(plugin);
    }
}

/// The names `<root>/plugins.json` disables; a file of another shape is refused by name (and disables nothing).
fn disabled(c: &mut Catalogue, root: &Path) -> Vec<String> {
    let file = root.join("plugins.json");
    if !guard::present(c, &file) {
        return Vec::new();
    }
    let Some((_, text)) = guard::read_or_refuse(c, &file) else { return Vec::new() };
    match serde_json::from_str::<Value>(&text).ok().and_then(|v| v.get("disabled").and_then(Value::as_array).cloned()) {
        Some(list) => list.iter().filter_map(Value::as_str).map(str::to_string).collect(),
        None => {
            c.refusals.push(format!("{}: not of the shape {{\"disabled\": [\"<plugin>\"]}}", c.shown(&file)));
            Vec::new()
        }
    }
}

/// A plugin's manifest read, or its refusal recorded.
fn manifest(c: &mut Catalogue, found_in: Scope, folder: &Path) -> Option<Plugin> {
    let file = folder.join(MANIFEST);
    let shown = c.shown(folder);
    if !guard::present(c, &file) {
        return refuse(c, format!("{shown}: no {MANIFEST}: not a plugin"));
    }
    let doc: Value = match guard::read(c, &file).map(|(_, t)| serde_json::from_str(&t)) {
        Ok(Ok(doc)) => doc,
        Ok(Err(e)) => return refuse(c, format!("{shown}: {MANIFEST} is not JSON ({e})")),
        Err(why) => return refuse(c, why.text(&c.shown(&file))),
    };
    let text = |key: &str| doc.get(key).and_then(Value::as_str).map(str::to_string);
    let name = text("name").unwrap_or_default();
    if !good_name(&name) {
        return refuse(c, format!("{shown}: the plugin's name {name:?} is not lower case letters, digits and `-` (at most 64)"));
    }
    let present = |rel: &str| Some(folder.join(rel)).filter(|p| guard::allowed(c, p).is_some_and(|real| real.is_file()));
    Some(Plugin { name, version: text("version"), description: text("description"), root: folder.to_path_buf(), found_in,
                  hooks: present("hooks/hooks.json"), mcp: present("mcp.json") })
}

fn refuse(c: &mut Catalogue, why: String) -> Option<Plugin> {
    c.refusals.push(why);
    None
}
