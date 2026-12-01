//! Links in the instruction files (review findings B8-1 and B8-2): every file nibux reads itself lies, as the file system
//! names it, inside the root it was found in (the project's in the project, the person's in `~/.nibux/`: review finding
//! NB-1), is never a secret's, is a regular file of at most 256 KiB; a walk never
//! follows a link to a folder. Each world is a scratch home and project; the "secrets" are planted in the scratch home.
//! On Windows a folder link is a junction, a file link a symbolic one (`testing/symlink.rs`).
#[path = "../../../testing/symlink.rs"]
mod links;
use links::symlink;
use nibux_memory::Catalogue;
use std::fs;
use std::path::{Path, PathBuf};

/// `<root>/home` (a fake home, with a planted `.aws/credentials` and `.ssh/id_rsa`), `<root>/p` the project,
/// `<root>/outside` a folder of neither.
fn world(name: &str) -> (PathBuf, PathBuf, PathBuf) {
    let root = std::env::temp_dir().join(format!("nibux-links-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let (home, project, outside) = (root.join("home"), root.join("p"), root.join("outside"));
    for dir in [home.join(".nibux"), project.join(".nibux"), outside.clone()] {
        fs::create_dir_all(dir).unwrap();
    }
    put(&home.join(".aws/credentials"), "AWS_SECRET_PLANTED\n");
    put(&home.join(".ssh/id_rsa"), "SSH_KEY_PLANTED\n");
    let real = |p: PathBuf| p.canonicalize().unwrap();
    (real(home), real(project), real(outside))
}

fn put(path: &Path, text: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

fn link(target: &Path, at: &Path) {
    fs::create_dir_all(at.parent().unwrap()).unwrap();
    symlink(target, at).unwrap();
}

/// Everything the model could be given at the start.
fn given(c: &Catalogue) -> String {
    c.system_text().unwrap_or_default()
}

// ---- B8-1: memory files and imports

#[test]
fn a_memory_file_linked_to_a_secret_is_refused_and_not_read() {
    let (home, project, _) = world("memsecret");
    link(&home.join(".aws/credentials"), &project.join("nibux.md"));
    link(&home.join(".ssh/id_rsa"), &project.join(".nibux/nibux.local.md"));
    let c = Catalogue::load(&home, &project);
    assert!(!given(&c).contains("PLANTED"), "{}", given(&c));
    assert!(c.memory.is_empty(), "{:?}", c.memory);
    assert!(c.refusals.contains(&"[refused: nibux.md is not a file nibux reads]".to_string()), "{:?}", c.refusals);
    assert!(c.refusals.contains(&"[refused: .nibux/nibux.local.md is not a file nibux reads]".to_string()), "{:?}", c.refusals);
}

#[test]
fn a_nested_memory_link_or_a_folder_link_outside_is_not_read() {
    let (home, project, outside) = world("nested");
    put(&outside.join("nibux.md"), "OUTSIDE_PLANTED\n");
    link(&home.join(".aws/credentials"), &project.join("sub/nibux.md"));
    link(&outside, &project.join("out"));
    let mut c = Catalogue::load(&home, &project);
    let sub = c.on_path("sub/main.rs").unwrap_or_default();
    let out = c.on_path("out/main.rs").unwrap_or_default();
    assert!(!sub.contains("PLANTED") && !out.contains("PLANTED"), "{sub}\n{out}");
    assert!(c.refusals.contains(&"[refused: sub/nibux.md is not a file nibux reads]".to_string()), "{:?}", c.refusals);
}

#[test]
fn a_link_that_stays_inside_the_project_or_the_users_nibux_is_read() {
    let (home, project, _) = world("inside");
    put(&project.join("docs/team.md"), "TEAM memory\n");
    link(Path::new("docs/team.md"), &project.join("nibux.md"));
    put(&home.join(".nibux/mine.md"), "MINE memory\n");
    link(Path::new("mine.md"), &home.join(".nibux/nibux.md"));
    let c = Catalogue::load(&home, &project);
    assert!(given(&c).contains("TEAM memory") && given(&c).contains("MINE memory"), "{}", given(&c));
    assert!(c.refusals.is_empty(), "{:?}", c.refusals);
}

#[test]
fn an_oversized_memory_file_is_refused_by_name() {
    let (home, project, _) = world("oversized");
    put(&project.join("nibux.md"), &"x".repeat(300 * 1024));
    let c = Catalogue::load(&home, &project);
    assert!(c.memory.is_empty() && given(&c).is_empty(), "not read, not even cut");
    assert!(c.refusals.iter().any(|r| r.contains("nibux.md") && r.contains("256 KiB")), "{:?}", c.refusals);
}

#[test]
fn the_refusal_is_the_same_for_a_missing_target_and_a_secret() {
    let (home, project, _) = world("oracle");
    put(&project.join("nibux.md"), "@~/.aws/credentials\n@~/.aws/config\n@docs/key\n@docs/nokey\n");
    link(&home.join(".ssh/id_rsa"), &project.join("docs/key"));
    link(&home.join(".ssh/id_nothing"), &project.join("docs/nokey"));
    link(&home.join(".ssh/id_rsa"), &project.join(".nibux/nibux.local.md"));
    let text = given(&Catalogue::load(&home, &project));
    assert!(!text.contains("PLANTED"), "{text}");
    for (there, missing) in [("~/.aws/credentials", "~/.aws/config"), ("docs/key", "docs/nokey")] {
        let said = |name: &str| text.contains(&format!("[refused: {name} is not a file nibux reads]"));
        assert!(said(there) && said(missing), "one text for a secret and a missing target: {text}");
    }
    let (home2, project2, _) = world("oracle2");
    link(&home2.join(".ssh/id_nothing"), &project2.join(".nibux/nibux.local.md"));
    assert_eq!(Catalogue::load(&home, &project).refusals, Catalogue::load(&home2, &project2).refusals);
}

#[test]
fn imports_refuse_every_secret_the_sandbox_hides() {
    let (home, project, _) = world("imports");
    put(&project.join(".docker/config.json"), "DOCKER_PLANTED\n");
    put(&project.join(".kube/config"), "KUBE_PLANTED\n");
    put(&project.join(".config/gh/hosts.yml"), "GH_PLANTED\n");
    put(&project.join("nibux.md"), "@.docker/config.json\n@.kube/config\n@.config/gh/hosts.yml\n");
    let text = given(&Catalogue::load(&home, &project));
    assert!(!text.contains("PLANTED"), "{text}");
    assert_eq!(text.matches("is not a file nibux reads]").count(), 3, "{text}");
}

// ---- B8-2: the walks (rules, skills, commands, subagents, plugins)

#[test]
fn a_rule_linked_to_a_secret_is_refused_and_not_sent() {
    let (home, project, _) = world("rulesecret");
    link(&home.join(".ssh/id_rsa"), &project.join(".nibux/rules/x.md"));
    let c = Catalogue::load(&home, &project);
    assert!(!given(&c).contains("PLANTED") && c.rules.is_empty(), "{}", given(&c));
    assert!(c.refusals.contains(&"[refused: .nibux/rules/x.md is not a file nibux reads]".to_string()), "{:?}", c.refusals);
}

#[test]
fn a_rules_folder_link_to_the_home_is_not_walked() {
    let (home, project, _) = world("rulehome");
    put(&home.join("Documents/diary.md"), "DIARY_PLANTED\n");
    link(&home, &project.join(".nibux/rules/h"));
    let c = Catalogue::load(&home, &project);
    assert!(!given(&c).contains("PLANTED") && c.rules.is_empty(), "{}", given(&c));
}

#[test]
fn a_loop_link_in_rules_does_not_crash_the_start() {
    let (home, project, _) = world("ruleloop");
    put(&project.join(".nibux/rules/style.md"), "STYLE rule\n");
    link(Path::new(".."), &project.join(".nibux/rules/loop"));
    let c = Catalogue::load(&home, &project);
    assert_eq!(c.rules.len(), 1, "{:?}", c.rules);
}

#[test]
fn a_link_inside_the_project_is_read_in_a_walk() {
    let (home, project, _) = world("rulein");
    put(&project.join("docs/rule.md"), "SHARED rule\n");
    link(Path::new("../../docs/rule.md"), &project.join(".nibux/rules/shared.md"));
    let c = Catalogue::load(&home, &project);
    assert!(given(&c).contains("SHARED rule") && c.refusals.is_empty(), "{:?}", c.refusals);
}

#[test]
fn a_skill_command_or_subagent_linked_out_is_not_read() {
    let (home, project, outside) = world("kinds");
    put(&outside.join("far/SKILL.md"), "---\nname: far\ndescription: FAR_PLANTED\n---\nFAR_PLANTED\n");
    link(&outside.join("far"), &project.join(".nibux/skills/far"));
    put(&project.join(".nibux/skills/k/SKILL.md"), "---\nname: k\ndescription: kept\n---\nK body\n");
    link(&home.join(".ssh/id_rsa"), &project.join(".nibux/commands/c.md"));
    link(&home.join(".aws/credentials"), &project.join(".nibux/agents/a.md"));
    let c = Catalogue::load(&home, &project);
    let names: Vec<&str> = c.skills.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(names, ["k"], "a skill folder that links out is not walked");
    assert!(c.commands.is_empty() && c.agents.is_empty(), "{:?} {:?}", c.commands, c.agents);
    for file in [".nibux/commands/c.md", ".nibux/agents/a.md"] {
        assert!(c.refusals.contains(&format!("[refused: {file} is not a file nibux reads]")), "{file}: {:?}", c.refusals);
    }
    fs::remove_file(project.join(".nibux/skills/k/SKILL.md")).unwrap();
    link(&home.join(".ssh/id_rsa"), &project.join(".nibux/skills/k/SKILL.md"));
    let why = c.skill_text("k").unwrap_err();
    assert!(!why.contains("PLANTED") && why.contains("is not a file nibux reads"), "read on use, through the guard: {why}");
}

#[test]
fn a_plugin_folder_that_links_out_is_not_read() {
    let (home, project, outside) = world("pluginlink");
    put(&outside.join("kit/.nibux-plugin/plugin.json"), r#"{"name": "kit"}"#);
    put(&outside.join("kit/rules/r.md"), "PLUGIN_PLANTED\n");
    link(&outside.join("kit"), &project.join(".nibux/plugins/kit"));
    put(&project.join(".nibux/plugins/own/.nibux-plugin/plugin.json"), r#"{"name": "own"}"#);
    link(&home.join(".aws/credentials"), &project.join(".nibux/plugins/own/rules/r.md"));
    let c = Catalogue::load(&home, &project);
    let names: Vec<&str> = c.plugins.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(names, ["own"], "{:?}", c.refusals);
    assert!(!given(&c).contains("PLANTED"), "{}", given(&c));
}

// ---- NB-1: a project's files never reach the person's `~/.nibux/`; nibux's own config files are never read

/// The person's MCP config, with a Bearer header (docs/mcp.md), their hooks and their trust list, in the scratch home.
fn plant_user_config(home: &Path) {
    put(&home.join(".nibux/mcp.json"), r#"{"servers":{"gh":{"headers":{"Authorization":"Bearer MCP_TOKEN_PLANTED"}}}}"#);
    put(&home.join(".nibux/hooks.json"), "HOOKS_PLANTED\n");
    put(&home.join(".nibux/trusted.json"), "TRUSTED_PLANTED\n");
    put(&home.join(".nibux/notes.md"), "USER_NOTES_PLANTED\n");
}

#[test]
fn a_projects_import_of_the_persons_nibux_folder_is_refused_in_the_text() {
    let (home, project, _) = world("nb1import");
    plant_user_config(&home);
    put(&project.join("nibux.md"), "@~/.nibux/mcp.json\n@~/.nibux/notes.md\n");
    put(&project.join(".nibux/nibux.local.md"), "@~/.nibux/hooks.json\n");
    put(&project.join("sub/nibux.md"), "@../../home/.nibux/trusted.json\n");
    let mut c = Catalogue::load(&home, &project);
    let nested = c.on_path("sub/x.rs").unwrap_or_default();
    let all = format!("{}{nested}", given(&c));
    assert!(!all.contains("PLANTED"), "{all}");
    assert_eq!(all.matches("[refused").count(), 4, "{all}");
}

#[test]
fn a_projects_file_linked_into_the_persons_nibux_folder_is_refused_and_not_read() {
    let (home, project, _) = world("nb1link");
    plant_user_config(&home);
    link(&home.join(".nibux/mcp.json"), &project.join("nibux.md"));
    link(&home.join(".nibux/notes.md"), &project.join(".nibux/rules/style.md"));
    link(&home.join(".nibux"), &project.join("docs"));
    put(&project.join(".nibux/nibux.local.md"), "@../docs/hooks.json\n");
    let c = Catalogue::load(&home, &project);
    assert!(!given(&c).contains("PLANTED"), "{}", given(&c));
    assert!(c.refusals.contains(&"[refused: nibux.md is not a file nibux reads]".to_string()), "{:?}", c.refusals);
    assert!(c.rules.is_empty(), "{:?}", c.rules);
}

#[test]
fn the_persons_own_memory_still_imports_from_their_nibux_folder_but_never_its_config() {
    let (home, project, _) = world("nb1user");
    plant_user_config(&home);
    put(&home.join(".nibux/nibux.md"), "@notes.md\n@mcp.json\n@~/.nibux/trusted.json\n@hooks.json\n");
    let text = given(&Catalogue::load(&home, &project));
    assert!(text.contains("USER_NOTES_PLANTED"), "{text}");
    assert!(!text.contains("MCP_TOKEN") && !text.contains("TRUSTED_PLANTED") && !text.contains("HOOKS_PLANTED"), "{text}");
    assert_eq!(text.matches("[refused").count(), 3, "{text}");
}

#[test]
fn a_project_that_is_the_home_still_never_reads_the_persons_config() {
    let (home, _, _) = world("nb1home");
    plant_user_config(&home);
    put(&home.join("nibux.md"), "@.nibux/mcp.json\n@.nibux/trusted.json\n");
    let text = given(&Catalogue::load(&home, &home));
    assert!(!text.contains("MCP_TOKEN") && !text.contains("TRUSTED_PLANTED"), "{text}");
}
