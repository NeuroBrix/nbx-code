//! What a session reads of its two roots before it starts (design pages §15, §22, §25, §26, §28, §29): each file
//! optional, a malformed one a refusal by name; the project's only once trusted.
use crate::args::Options;
use nibux_memory::{Catalogue, Plugin, Scope};
use nibux_hooks::Hook;
use nibux_mcp::{Config as McpConfig, Entry as McpEntry, Spec as McpSpec};
use nibux_permissions::Rules;
use nibux_trust::{Inventory, Status, Store};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

/// The instruction files, commands and skills of the two roots, a command or skill named as a built-in refused by
/// name (a built-in is never replaced: `builtins.rs`).
pub(super) fn catalogue(home: &Path, project: &Path) -> Catalogue {
    let mut catalogue = Catalogue::load(home, project);
    catalogue.reserve(&crate::builtins::names());
    catalogue
}

/// The instruction files of the two roots (design page §25); what was refused or is to be renamed is said to the person
/// on standard error (standard output keeps its JSON lines), and recorded in the header.
pub(super) fn instruction_files(home: &Path, project: &Path) -> Catalogue {
    let catalogue = catalogue(home, project);
    for line in catalogue.notes.iter().chain(&catalogue.refusals).chain(&catalogue.shadowed) {
        eprintln!("nibux: {line}");
    }
    catalogue
}

/// A configuration file's text, `None` when there is none. One under the project's `.nibux/` is read only where the
/// trust's inventory followed it: a link leaving the project is refused by name (§29). The person's own
/// under `~/.nibux/` is read as it is.
pub(crate) fn config_text(project: &Path, file: &Path) -> Result<Option<String>, String> {
    if file.starts_with(project.join(".nibux")) {
        return nibux_trust::read_inside(project, file);
    }
    match std::fs::read_to_string(file) {
        Ok(text) => Ok(Some(text)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("{}: {e}", file.display())),
    }
}

/// The fine permission rules (design page §15): the user's file, then the project's; both optional; a file that is
/// not of the rules' shape stops the session by name.
pub(super) fn rules_for(project: &Path, home: &Path) -> Result<Rules, String> {
    let mut rules = Rules::none();
    for file in [home.join(".nibux").join("rules.json"), project.join(".nibux").join("rules.json")] {
        if let Some(text) = config_text(project, &file)? {
            rules = rules.then(Rules::parse(&text, &file.display().to_string())?);
        }
    }
    Ok(rules)
}

/// The allow-list (design page §22): the user's file, then the project's; both optional; a malformed one stops the
/// session by name.
pub(crate) fn allow_list(project: &Path, home: &Path) -> Result<nibux_proxy::AllowList, String> {
    let mut list = nibux_proxy::AllowList::none();
    for file in [home.join(".nibux").join("network.json"), project.join(".nibux").join("network.json")] {
        if let Some(text) = config_text(project, &file)? {
            list = list.then(nibux_proxy::AllowList::parse(&text, &file.display().to_string())?);
        }
    }
    Ok(list)
}

/// The session's proxy, when `--network proxy`: listening on 127.0.0.1 and on a socket of its own under /tmp (a
/// Unix socket's path must stay short), the nibux binary itself as the Linux sandbox's bridge.
pub(super) fn start_proxy(allow: nibux_proxy::AllowList) -> Result<(nibux_proxy::Proxy, nibux_sandbox::ProxyPlace), String> {
    let socket = std::path::PathBuf::from(format!("/tmp/nibux-proxy-{}.sock", std::process::id()));
    let proxy = nibux_proxy::Proxy::start(allow, &socket).map_err(|e| format!("the network proxy could not start: {e}"))?;
    let bridge = std::env::current_exe().map_err(|e| format!("the bridge's binary: {e}"))?;
    let place = nibux_sandbox::ProxyPlace { port: proxy.port, socket, bridge };
    Ok((proxy, place))
}

/// Whether the project's `.nibux/` may be used (design page §29): nothing to trust, already trusted for this content,
/// accepted by `--trust-project` for this run, or accepted by the person now (kept in `~/.nibux/trusted.json`);
/// otherwise the session is refused by name with the list of what would have been used. The record for the header.
pub(super) fn trusted(project: &Path, home: &Path, options: &Options, consent: &mut dyn FnMut(&str) -> bool) -> Result<Value, String> {
    let inventory = Inventory::of(project)?;
    let mut store = Store::load(home)?;
    let status = store.status(project, &inventory);
    let mut record = json!({"status": status.name(), "fingerprint": inventory.fingerprint});
    if matches!(status, Status::Nothing | Status::Trusted) {
        return Ok(record);
    }
    let why = match &status {
        Status::Changed { was } => format!("this project's .nibux/ changed since you trusted it ({was}); it now brings:"),
        _ => "this project's .nibux/ brings what nibux would use (run, obey or allow):".to_string(),
    };
    let shown = format!("{why}\n{}", inventory.shown());
    let question = format!("{shown}Trust this project's .nibux/? [y/N]");     // asked by chat; exec asks nobody
    if options.trust_project {
        record["accepted"] = json!("--trust-project (this run only)");
    } else if consent(&question) {
        store.trust(project, &inventory)?;
        record["accepted"] = json!("asked: yes (kept in ~/.nibux/trusted.json)");
    } else {
        return Err(format!("{shown}not trusted: the session does not start and nothing of this .nibux/ is used; \
                            read it, then answer y in `nibux chat`, or give --trust-project to `nibux exec` or `nibux chat` for that run only"));
    }
    Ok(record)
}

/// What extends a session (§25, §26, §28): the instruction files; the MCP servers, the person's, the project's, then
/// each plugin's (named `<plugin>-<server>`); the hooks, the person's, the project's, then each plugin's. A malformed
/// file stops the session by name. `trusted`: whether the project's `.nibux/` may be used (`trusted`).
pub(super) fn extensions(project: &Path, home: &Path, trusted: bool) -> Result<(Catalogue, McpConfig, Vec<Hook>), String> {
    let catalogue = instruction_files(home, project);
    let mut mcp = mcp_config(project, home, trusted)?;
    let mut hook_files = vec![(home.join(".nibux").join("hooks.json"), None), (project.join(".nibux").join("hooks.json"), None)];
    for plugin in &catalogue.plugins {
        if let Some(file) = &plugin.mcp {
            mcp = mcp.then_plugin(&plugin.name, plugin.found_in == Scope::User, plugin_servers(project, plugin, file)?);
        }
        if let Some(file) = &plugin.hooks {
            hook_files.push((file.clone(), Some(nibux_sandbox::plain_path(&plugin.root))));
        }
    }
    let hooks = hooks_from(project, &hook_files)?;
    Ok((catalogue, mcp, hooks))
}

/// A plugin's MCP servers (named after it by `then_plugin`), `${NIBUX_PLUGIN_ROOT}` in a command or its arguments
/// replaced by its folder.
pub(super) fn plugin_servers(project: &Path, plugin: &Plugin, file: &Path) -> Result<Vec<McpEntry>, String> {
    let text = config_text(project, file)?.ok_or_else(|| format!("{}: no longer there", file.display()))?;
    let root = nibux_sandbox::plain_path(&plugin.root).display().to_string();      // as a program takes it
    let fill = |s: &mut String| *s = s.replace("${NIBUX_PLUGIN_ROOT}", &root);
    Ok(McpConfig::parse(&text, &file.display().to_string())?.into_iter().map(|mut entry| {
        if let McpSpec::Stdio { command, args, .. } = &mut entry.spec {
            fill(command);
            args.iter_mut().for_each(fill);
        }
        entry
    }).collect())
}

/// The hooks of these files (a plugin's with its folder); a missing file is none, a malformed one a refusal.
pub(super) fn hooks_from(project: &Path, files: &[(PathBuf, Option<PathBuf>)]) -> Result<Vec<Hook>, String> {
    let mut hooks = Vec::new();
    for (file, plugin_root) in files {
        if let Some(text) = config_text(project, file)? {
            hooks.extend(nibux_hooks::parse(&text, &file.display().to_string(), plugin_root.as_deref())?);
        }
    }
    Ok(hooks)
}

/// The MCP servers declared (design page §26): the user's file, then the project's, a project entry replacing a
/// user entry of the same name only when the project is trusted; both optional; a malformed one stops the session by name.
pub(super) fn mcp_config(project: &Path, home: &Path, trusted: bool) -> Result<McpConfig, String> {
    let mut config = McpConfig::none();
    for (file, persons) in [(home.join(".nibux").join("mcp.json"), true), (project.join(".nibux").join("mcp.json"), false)] {
        if let Some(text) = config_text(project, &file)? {
            let entries = McpConfig::parse(&text, &file.display().to_string())?;
            config = if persons { config.then_persons(entries) } else { config.then_project(entries, trusted) };
        }
    }
    Ok(config)
}

