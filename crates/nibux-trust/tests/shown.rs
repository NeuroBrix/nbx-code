//! Review findings M13-1 and N3-1: what the trust question shows. A name from a cloned repository cannot repaint
//! the terminal (each control character escaped: one file is one line), and each kind present says in one plain line
//! what it can do.
//! Windows refuses the C0 control characters (`\x1b`, a newline…) in a name and takes the C1 ones (U+0080 to U+009F:
//! U+009B is the one-byte CSI, U+0085 a line end): there the two tests of names use those. A folder link is a
//! junction there, a file link a symbolic one (`testing/symlink.rs`).
#[path = "../../../testing/symlink.rs"]
mod links;
use links::symlink;
use nibux_trust::{safe, Inventory};
use std::fs;
use std::path::{Path, PathBuf};

fn project(name: &str) -> PathBuf {
    let p = std::env::temp_dir().join(format!("nibux-trust-shown-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&p);
    fs::create_dir_all(p.join(".nibux")).unwrap();
    p.canonicalize().unwrap()
}

fn put(path: &Path, text: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

/// Whether `text` holds a control character other than its line ends.
fn raw_control(text: &str) -> bool {
    text.chars().any(|c| c.is_control() && c != '\n')
}

#[test]
fn every_control_character_is_escaped() {
    assert_eq!(safe("a\x1b[2J\nb\rc\td\x7fe\u{9b}f"), "a\\x1b[2J\\nb\\rc\\td\\x7fe\\x9bf");
    assert_eq!(safe("plain/name é.md"), "plain/name é.md");
    assert_eq!(safe("a\\x1b"), "a\\\\x1b", "a written backslash is not read as an escape");
    // MIN review nit: a name cannot be shown in another order or hide a part (bidirectional marks, zero-width
    // characters, the line and paragraph separators): each is escaped, so what is approved is what is read.
    assert_eq!(safe("hooks\u{202e}nosj.md"), "hooks\\u{202e}nosj.md");
    for c in ['\u{200b}', '\u{200e}', '\u{200f}', '\u{061c}', '\u{2028}', '\u{2029}', '\u{202a}', '\u{202d}', '\u{2066}',
              '\u{2069}', '\u{feff}'] {
        assert_eq!(safe(&format!("a{c}b")), format!("a\\u{{{:04x}}}b", u32::from(c)), "{:04x}", u32::from(c));
    }
}

#[cfg(unix)]
#[test]
fn a_name_cannot_repaint_the_terminal_and_one_file_is_one_line() {
    let p = project("names");
    put(&p.join(".nibux/commands/x\x1b[2J\x1b[Hfine\n    .nibux/commands/ok.md"), "body");
    put(&p.join(".nibux/hooks.json"), "{}");
    symlink("hooks.json", p.join(".nibux/l\u{9b}31m")).unwrap();
    let shown = Inventory::of(&p).unwrap().shown();
    assert!(!raw_control(&shown), "{shown:?}");
    assert!(shown.contains(".nibux/commands/x\\x1b[2J\\x1b[Hfine\\n    .nibux/commands/ok.md\n"), "{shown}");
    assert!(shown.contains(".nibux/l\\x9b31m -> .nibux/hooks.json"), "{shown}");
    assert_eq!(shown.lines().filter(|l| l.starts_with("    .nibux/")).count(), 3, "one line per file: {shown}");
}

#[cfg(unix)]
#[test]
fn a_link_leaving_the_project_is_named_safely() {
    let p = project("leaving");
    symlink("/etc/hosts", p.join(".nibux/evil\x1b]0;title\x07")).unwrap();
    let why = Inventory::of(&p).unwrap_err();
    assert!(!raw_control(&why) && why.contains(".nibux/evil\\x1b]0;title\\x07"), "{why:?}");
}

#[cfg(windows)]
#[test]
fn a_name_cannot_repaint_the_terminal_and_one_file_is_one_line() {
    let p = project("names");
    put(&p.join(".nibux/commands/x\u{9b}2J\u{9b}Hfine\u{85}    .nibux/commands/ok.md"), "body");
    put(&p.join(".nibux/hooks.json"), "{}");
    symlink("hooks.json", p.join(".nibux/l\u{9b}31m")).unwrap();
    let shown = Inventory::of(&p).unwrap().shown();
    assert!(!raw_control(&shown), "{shown:?}");
    assert!(shown.contains(".nibux/commands/x\\x9b2J\\x9bHfine\\x85    .nibux/commands/ok.md\n"), "{shown}");
    assert!(shown.contains(".nibux/l\\x9b31m -> .nibux/hooks.json"), "{shown}");
    assert_eq!(shown.lines().filter(|l| l.starts_with("    .nibux/")).count(), 3, "one line per file: {shown}");
}

#[cfg(windows)]
#[test]
fn a_link_leaving_the_project_is_named_safely() {
    let p = project("leaving");
    let hosts = std::path::Path::new(&std::env::var("SystemRoot").unwrap()).join(r"System32\drivers\etc\hosts");
    symlink(hosts, p.join(".nibux/evil\u{9b}]0;title\u{9c}")).unwrap();
    let why = Inventory::of(&p).unwrap_err();
    assert!(!raw_control(&why) && why.contains(".nibux/evil\\x9b]0;title\\x9c"), "{why:?}");
}

#[test]
fn each_kind_present_says_what_it_can_do() {
    let p = project("kinds");
    for file in ["commands/test.md", "hooks.json", "mcp.json", "rules.json", "network.json", "plugins/kit/hooks/hooks.json", "skills/s/SKILL.md"] {
        put(&p.join(".nibux").join(file), "{}");
    }
    let shown = Inventory::of(&p).unwrap().shown();
    for (kind, says) in [("commands", "pre-approve tools for their task (allowed-tools)"), ("hooks.json", "run programs (in the sandbox)"),
                         ("mcp.json", "run programs (in the sandbox)"), ("rules.json", "widen"), ("network.json", "widen"),
                         ("plugins", "commands, hooks and MCP servers")] {
        let line = shown.lines().find(|l| l.trim_start().starts_with(&format!("{kind}:"))).unwrap_or_else(|| panic!("{kind}: {shown}"));
        assert!(line.contains(says), "{kind}: {line}");
    }
    assert!(shown.lines().any(|l| l == "  skills"), "a kind that only instructs the model has no line: {shown}");
}

/// Lot L14: a project's settings files can point the session at another server and model and widen its approval mode:
/// both say so. `settings.local.json` counts too: `.gitignore` keeps it out of git, but a repository can force-add
/// it and an archive carries it, so it is not "never shared".
#[test]
fn the_settings_files_count_and_say_what_they_can_do() {
    let p = project("settings");
    put(&p.join(".nibux/settings.json"), "{}");
    put(&p.join(".nibux/settings.local.json"), "{}");
    let inventory = Inventory::of(&p).unwrap();
    assert_eq!(inventory.files.len(), 2, "both are counted: {:?}", inventory.files);
    let shown = inventory.shown();
    for kind in ["settings.json", "settings.local.json"] {
        let line = shown.lines().find(|l| l.trim_start().starts_with(&format!("{kind}:"))).unwrap_or_else(|| panic!("{kind}: {shown}"));
        assert!(line.contains("may change the server, the model, the proxy, and widen the approval mode"), "{kind}: {line}");
    }
}
