//! The contract of brick 18 (design page §29).
use nibux_trust::{sha256_hex, Inventory, Status, Store};
use std::fs;
use std::path::{Path, PathBuf};

fn world(name: &str) -> (PathBuf, PathBuf) {
    let root = std::env::temp_dir().join(format!("nibux-trust-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let (home, project) = (root.join("home"), root.join("p"));
    fs::create_dir_all(&home).unwrap();
    fs::create_dir_all(&project).unwrap();
    (home.canonicalize().unwrap(), project.canonicalize().unwrap())
}

fn put(path: &Path, text: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

#[test]
fn sha256_gives_the_standards_vectors() {
    assert_eq!(sha256_hex(b""), "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855");
    assert_eq!(sha256_hex(b"abc"), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    assert_eq!(sha256_hex(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"),
               "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1");
    assert_eq!(sha256_hex(&vec![b'a'; 1_000_000]), "cdc76e5c9914fb9281a1c7e284d73e67f1809a48a497200e046d39ccc7112cd0");
}

#[test]
fn the_inventory_holds_every_file_but_nibuxs_own_and_the_persons_own() {
    let (_, p) = world("inventory");
    put(&p.join(".nibux/hooks.json"), "{}");
    put(&p.join(".nibux/rules.json"), "{}");
    put(&p.join(".nibux/plugins/kit/.nibux-plugin/plugin.json"), "{}");
    put(&p.join(".nibux/something-new.bin"), "?");
    put(&p.join(".nibux/sessions/s1.jsonl"), "{}");
    put(&p.join(".nibux/.gitignore"), "sessions/\n");
    put(&p.join(".nibux/nibux.local.md"), "mine");
    put(&p.join("nibux.md"), "text, read without asking");
    let inv = Inventory::of(&p).unwrap();
    let paths: Vec<&str> = inv.files.iter().map(|(_, path)| path.as_str()).collect();
    assert_eq!(paths, ["hooks.json", "plugins/kit/.nibux-plugin/plugin.json", "rules.json", "something-new.bin"]);
    assert_eq!(inv.files[1].0, "plugins");
    assert!(inv.fingerprint.starts_with("sha256:") && inv.fingerprint.len() == 71, "{}", inv.fingerprint);
    let shown = inv.shown();
    assert!(shown.contains("plugins") && shown.contains("plugins/kit/.nibux-plugin/plugin.json") && shown.contains("rules.json"), "{shown}");
}

#[test]
fn the_fingerprint_follows_a_byte_and_a_name() {
    let (_, p) = world("fingerprint");
    put(&p.join(".nibux/hooks.json"), "{\"a\": 1}");
    let first = Inventory::of(&p).unwrap().fingerprint;
    assert_eq!(Inventory::of(&p).unwrap().fingerprint, first, "the same content, the same fingerprint");
    put(&p.join(".nibux/hooks.json"), "{\"a\": 2}");
    let byte = Inventory::of(&p).unwrap().fingerprint;
    assert_ne!(byte, first);
    fs::rename(p.join(".nibux/hooks.json"), p.join(".nibux/hookz.json")).unwrap();
    assert_ne!(Inventory::of(&p).unwrap().fingerprint, byte, "a renamed file is another content");
}

#[test]
fn a_project_with_nothing_to_trust_is_nothing() {
    let (h, p) = world("nothing");
    put(&p.join("nibux.md"), "text");
    put(&p.join(".nibux/sessions/s.jsonl"), "{}");
    let inv = Inventory::of(&p).unwrap();
    assert!(inv.files.is_empty());
    assert_eq!(Store::load(&h).unwrap().status(&p, &inv), Status::Nothing);
}

#[test]
fn a_project_is_unknown_then_trusted_then_changed_and_the_decision_is_kept_by_the_person() {
    let (h, p) = world("store");
    put(&p.join(".nibux/hooks.json"), "{\"v\": 1}");
    let inv = Inventory::of(&p).unwrap();
    let mut store = Store::load(&h).unwrap();
    assert_eq!(store.status(&p, &inv), Status::Unknown);
    store.trust(&p, &inv).unwrap();
    assert_eq!(store.status(&p, &inv), Status::Trusted);
    let again = Store::load(&h).unwrap();
    assert_eq!(again.status(&p, &inv), Status::Trusted, "written to ~/.nibux/trusted.json");
    assert!(h.join(".nibux/trusted.json").is_file());
    put(&p.join(".nibux/hooks.json"), "{\"v\": 2}");
    let changed = Inventory::of(&p).unwrap();
    assert_eq!(again.status(&p, &changed), Status::Changed { was: inv.fingerprint.clone() });
}

#[test]
fn a_store_of_another_shape_is_refused_by_name() {
    let (h, _) = world("badstore");
    put(&h.join(".nibux/trusted.json"), "[\"everything\"]");
    let why = Store::load(&h).unwrap_err();
    assert!(why.contains("trusted.json"), "{why}");
}

/// Review finding B13-1: a name holding `.local.` is not the person's own; only `nibux.local.md`, `sessions/` and
/// `.gitignore` at the top of `.nibux/` are.
#[test]
fn a_plugin_folder_named_local_is_asked_about() {
    let (h, p) = world("localplugin");
    put(&p.join(".nibux/plugins/kit.local.x/.nibux-plugin/plugin.json"), "{\"name\": \"kit\"}");
    put(&p.join(".nibux/plugins/kit.local.x/hooks/hooks.json"), "{\"hooks\": {}}");
    put(&p.join(".nibux/plugins/kit.local.x/mcp.json"), "{\"servers\": {}}");
    let inv = Inventory::of(&p).unwrap();
    assert_eq!(inv.files.len(), 3, "{:?}", inv.files);
    assert_eq!(Store::load(&h).unwrap().status(&p, &inv), Status::Unknown);
}

#[test]
fn only_the_persons_own_names_are_left_out() {
    let (_, p) = world("localnames");
    put(&p.join(".nibux/commands/x.local.md"), "---\nallowed-tools: shell\n---\nrun");
    put(&p.join(".nibux/rules/x.local.md"), "rule");
    put(&p.join(".nibux/agents/x.local.md"), "agent");
    put(&p.join(".nibux/rules/nibux.local.md"), "not at the top: a rule");
    put(&p.join(".nibux/nibux.local.md"), "mine");
    put(&p.join(".nibux/sessions/s1.jsonl"), "{}");
    put(&p.join(".nibux/.gitignore"), "sessions/\n");
    put(&p.join(".nibux/history"), "a line the person typed\n");
    let inv = Inventory::of(&p).unwrap();
    let paths: Vec<&str> = inv.files.iter().map(|(_, path)| path.as_str()).collect();
    assert_eq!(paths, ["agents/x.local.md", "commands/x.local.md", "rules/nibux.local.md", "rules/x.local.md"]);
}
