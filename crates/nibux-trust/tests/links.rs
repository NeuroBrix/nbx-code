//! Review finding B13-2: a link under `.nibux/` is fingerprinted by what it reaches, as the loaders follow it; a link that
//! leaves the project is refused by name; a loop of links ends.
//! On Windows a folder link is a junction, a file link a symbolic one (`testing/symlink.rs`).
#[path = "../../../testing/symlink.rs"]
mod links;
use links::symlink;
use nibux_trust::{read_inside, Inventory, Status, Store};
use std::fs;
use std::path::{Path, PathBuf};

fn world(name: &str) -> (PathBuf, PathBuf, PathBuf) {
    let root = std::env::temp_dir().join(format!("nibux-trust-links-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let (home, project, outside) = (root.join("home"), root.join("p"), root.join("outside"));
    for dir in [&home, &project.join(".nibux"), &outside] {
        fs::create_dir_all(dir).unwrap();
    }
    (home.canonicalize().unwrap(), project.canonicalize().unwrap(), outside.canonicalize().unwrap())
}

fn put(path: &Path, text: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

/// Trusted now; then `change` runs; the status after it.
fn after(home: &Path, project: &Path, change: impl FnOnce()) -> Status {
    let mut store = Store::load(home).unwrap();
    store.trust(project, &Inventory::of(project).unwrap()).unwrap();
    change();
    store.status(project, &Inventory::of(project).unwrap())
}

#[test]
fn a_file_link_inside_the_project_is_asked_again_when_its_target_changes() {
    let (h, p, _) = world("file");
    put(&p.join("ci/rules.json"), "{\"rules\": []}");
    symlink("../ci/rules.json", p.join(".nibux/rules.json")).unwrap();
    let status = after(&h, &p, || put(&p.join("ci/rules.json"), "{\"rules\": [{\"tool\": \"shell\", \"decision\": \"allow\"}]}"));
    assert!(matches!(status, Status::Changed { .. }), "{status:?}");
}

#[test]
fn a_folder_link_inside_the_project_is_walked_and_asked_again_when_its_content_changes() {
    let (h, p, _) = world("folder");
    put(&p.join("tools/kit/.nibux-plugin/plugin.json"), "{\"name\": \"kit\"}");
    fs::create_dir_all(p.join(".nibux/plugins")).unwrap();
    symlink("../../tools/kit", p.join(".nibux/plugins/kit")).unwrap();
    let inv = Inventory::of(&p).unwrap();
    let paths: Vec<&str> = inv.files.iter().map(|(_, path)| path.as_str()).collect();
    assert_eq!(paths, ["plugins/kit", "plugins/kit/.nibux-plugin/plugin.json"]);
    assert!(inv.shown().contains(".nibux/plugins/kit -> tools/kit"), "{}", inv.shown());
    let status = after(&h, &p, || put(&p.join("tools/kit/hooks/hooks.json"), "{\"hooks\": {}}"));
    assert!(matches!(status, Status::Changed { .. }), "{status:?}");
}

#[test]
fn a_link_pointed_elsewhere_in_the_project_is_another_content() {
    let (h, p, _) = world("retarget");
    put(&p.join("a.json"), "{}");
    put(&p.join("b.json"), "{}");
    symlink("../a.json", p.join(".nibux/rules.json")).unwrap();
    let status = after(&h, &p, || {
        fs::remove_file(p.join(".nibux/rules.json")).unwrap();
        symlink("../b.json", p.join(".nibux/rules.json")).unwrap();
    });
    assert!(matches!(status, Status::Changed { .. }), "the same bytes from another file: {status:?}");
}

#[test]
fn links_that_leave_the_project_are_refused_by_name() {
    let (_, p, out) = world("outside");
    put(&out.join("rules.json"), "{}");
    fs::create_dir_all(out.join("kit")).unwrap();
    symlink(out.join("rules.json"), p.join(".nibux/rules.json")).unwrap();
    fs::create_dir_all(p.join(".nibux/plugins")).unwrap();
    symlink("../../../outside/kit", p.join(".nibux/plugins/kit")).unwrap();
    let why = Inventory::of(&p).unwrap_err();
    assert!(why.contains(".nibux/rules.json") && why.contains(".nibux/plugins/kit") && why.contains("leave the project"), "{why}");
}

#[test]
fn a_nibux_folder_that_is_a_link_out_is_refused_by_name() {
    let (_, p, out) = world("toplink");
    fs::remove_dir(p.join(".nibux")).unwrap();
    put(&out.join("hooks.json"), "{}");
    symlink(&out, p.join(".nibux")).unwrap();
    let why = Inventory::of(&p).unwrap_err();
    assert!(why.contains(".nibux"), "{why}");
}

#[test]
fn a_loop_of_links_ends() {
    let (_, p, _) = world("loop");
    put(&p.join(".nibux/rules/a.md"), "rule");
    symlink("..", p.join(".nibux/rules/loop")).unwrap();
    symlink("self", p.join(".nibux/self")).unwrap();
    let inv = Inventory::of(&p).unwrap();
    let paths: Vec<&str> = inv.files.iter().map(|(_, path)| path.as_str()).collect();
    assert_eq!(paths, ["rules/a.md", "rules/loop", "self"]);
}

#[test]
fn a_dangling_link_counts_and_changes_when_its_target_appears() {
    let (h, p, _) = world("dangling");
    symlink("../ci/hooks.json", p.join(".nibux/hooks.json")).unwrap();
    let status = after(&h, &p, || put(&p.join("ci/hooks.json"), "{\"hooks\": {}}"));
    assert!(matches!(status, Status::Changed { .. }), "{status:?}");
}

#[test]
fn a_loader_reads_a_project_file_only_inside_the_project() {
    let (_, p, out) = world("loader");
    put(&p.join("ci/rules.json"), "inside");
    put(&out.join("network.json"), "outside");
    symlink("../ci/rules.json", p.join(".nibux/rules.json")).unwrap();
    symlink(out.join("network.json"), p.join(".nibux/network.json")).unwrap();
    assert_eq!(read_inside(&p, &p.join(".nibux/rules.json")).unwrap().as_deref(), Some("inside"));
    assert_eq!(read_inside(&p, &p.join(".nibux/mcp.json")).unwrap(), None, "none there");
    let why = read_inside(&p, &p.join(".nibux/network.json")).unwrap_err();
    assert!(why.contains("network.json") && why.contains("leave"), "{why}");
}
