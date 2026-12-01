//! What the person reads before trusting (review findings M13-1 and N3-1): names from a cloned repository made safe
//! to print, and what each kind can do when it is present.
use crate::Inventory;
use std::path::Path;

/// A name as printed: each control character (C0, DEL, C1: ESC, a newline…) escaped (`\x1b`, `\n`), each invisible
/// format character that reorders or hides text escaped as `\u{202e}` (`invisible`), and the backslash doubled so a
/// written `\x1b` is not read as one. A name cannot repaint the terminal nor read in another order; one file, one line.
pub fn safe(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    for c in name.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c.is_control() => out.push_str(&format!("\\x{:02x}", u32::from(c))),
            c if invisible(c) => out.push_str(&format!("\\u{{{:04x}}}", u32::from(c))),
            c => out.push(c),
        }
    }
    out
}

/// The format characters that change how text reads without being seen (MIN review nit): zero-width ones and the
/// left-to-right / right-to-left marks (U+200B–U+200F), the line and paragraph separators (U+2028, U+2029), the
/// bidirectional embeddings and overrides (U+202A–U+202E), word joiner to the isolates (U+2060–U+2069), the Arabic
/// letter mark (U+061C) and the byte order mark (U+FEFF).
fn invisible(c: char) -> bool {
    matches!(c, '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{2069}' | '\u{061c}' | '\u{feff}')
}

/// A path as printed, made safe.
pub(crate) fn safe_path(path: &Path) -> String {
    safe(&path.display().to_string())
}

/// What a kind can do when present, in one plain line; `None` for text the model only reads (rules, skills, agents…).
fn power(kind: &str) -> Option<&'static str> {
    match kind {
        "commands" => Some("may pre-approve tools for their task (allowed-tools)"),
        "hooks.json" => Some("hooks run programs (in the sandbox)"),
        "mcp.json" => Some("MCP servers run programs (in the sandbox)"),
        "rules.json" => Some("widens what is allowed without asking"),
        "network.json" => Some("widens which hosts may be reached"),
        "settings.json" | "settings.local.json" => Some("may change the server, the model, the proxy, and widen the approval mode"),
        "plugins" => Some("may bring commands, hooks and MCP servers, which can do the same"),
        _ => None,
    }
}

/// The list: one line per kind (with what it can do), its files after it, each name made safe.
pub(crate) fn list(inventory: &Inventory) -> String {
    let mut out = String::new();
    let mut kind = "";
    for (k, path) in &inventory.files {
        if k != kind {
            kind = k;
            match power(kind) {
                Some(can) => out.push_str(&format!("  {}: {can}\n", safe(kind))),
                None => out.push_str(&format!("  {}\n", safe(kind))),
            }
        }
        match inventory.links.iter().find(|(link, _)| link == path) {
            Some((_, target)) => out.push_str(&format!("    .nibux/{} -> {}\n", safe(path), safe(target))),
            None => out.push_str(&format!("    .nibux/{}\n", safe(path))),
        }
    }
    out
}
