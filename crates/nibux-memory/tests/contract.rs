//! The contract of brick 16 (design page §25), each rule on a scratch home and project.
use nibux_memory::{glob_matches, parse_frontmatter, Catalogue, Scope};
use serde_json::json;
use std::fs;
use std::path::{Path, PathBuf};

/// A scratch world: `<root>/home` and `<root>/home/work/project`-like layout kept apart: `<root>/home`, `<root>/p`.
fn world(name: &str) -> (PathBuf, PathBuf) {
    let root = std::env::temp_dir().join(format!("nibux-memory-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let (home, project) = (root.join("home"), root.join("p"));
    fs::create_dir_all(home.join(".nibux")).unwrap();
    fs::create_dir_all(project.join(".nibux")).unwrap();
    (home.canonicalize().unwrap(), project.canonicalize().unwrap())
}

fn put(path: &Path, text: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

// ---- the frontmatter reader

#[test]
fn the_frontmatter_reads_strings_quoted_strings_inline_and_block_lists() {
    let f = parse_frontmatter("---\nname: review\ndescription: \"Reads: the diff\"\ntools: [Read, 'Grep']\npaths:\n  - src/**/*.rs\n  - \"*.toml\"\n# a comment\n---\nThe body.\n", "x.md").unwrap();
    assert_eq!(f.fields["name"], json!("review"));
    assert_eq!(f.fields["description"], json!("Reads: the diff"));
    assert_eq!(f.fields["tools"], json!(["Read", "Grep"]));
    assert_eq!(f.fields["paths"], json!(["src/**/*.rs", "*.toml"]));
    assert_eq!(f.body, "The body.\n");
}

#[test]
fn a_file_without_frontmatter_is_all_body() {
    let f = parse_frontmatter("Just text.\n---\nnot a frontmatter\n", "x.md").unwrap();
    assert!(f.fields.is_empty());
    assert_eq!(f.body, "Just text.\n---\nnot a frontmatter\n");
}

#[test]
fn a_frontmatter_it_cannot_read_is_refused_with_its_file_and_line() {
    let unclosed = parse_frontmatter("---\nname: x\n", "a.md").unwrap_err();
    assert!(unclosed.contains("a.md") && unclosed.contains("not closed"), "{unclosed}");
    let nested = parse_frontmatter("---\nname: x\nmeta:\n  key: v\n---\n", "b.md").unwrap_err();
    assert!(nested.contains("b.md:4"), "{nested}");
    let block = parse_frontmatter("---\ndescription: >\n  folded\n---\n", "c.md").unwrap_err();
    assert!(block.contains("c.md:2") && block.contains("block"), "{block}");
    let junk = parse_frontmatter("---\njust words\n---\n", "d.md").unwrap_err();
    assert!(junk.contains("d.md:2"), "{junk}");
}

// ---- globs

#[test]
fn globs_match_stars_double_stars_marks_and_alternatives() {
    assert!(glob_matches("src/**/*.rs", "src/a/b/c.rs") && glob_matches("src/**/*.rs", "src/c.rs"));
    assert!(!glob_matches("src/**/*.rs", "test/c.rs") && !glob_matches("src/*.rs", "src/a/c.rs"));
    assert!(glob_matches("*.toml", "crates/x/Cargo.toml"), "a pattern without a slash matches a file name at any depth");
    assert!(glob_matches("src/?.rs", "src/a.rs") && !glob_matches("src/?.rs", "src/ab.rs"));
    assert!(glob_matches("src/**/*.{ts,tsx}", "src/ui/App.tsx") && !glob_matches("src/**/*.{ts,tsx}", "src/ui/App.js"));
    assert!(glob_matches("docs/**", "docs/a/b.md"));
}

// ---- memory

#[test]
fn memory_is_read_user_then_project_then_local_each_under_its_file() {
    let (home, project) = world("order");
    put(&home.join(".nibux/nibux.md"), "USER says hi\n");
    put(&project.join("nibux.md"), "PROJECT builds with make\n");
    put(&project.join(".nibux/nibux.local.md"), "LOCAL uses port 9000\n");
    let c = Catalogue::load(&home, &project);
    let scopes: Vec<Scope> = c.memory.iter().map(|m| m.scope).collect();
    assert_eq!(scopes, [Scope::User, Scope::Project, Scope::Local]);
    let text = c.system_text().unwrap();
    let (u, p, l) = (text.find("USER").unwrap(), text.find("PROJECT").unwrap(), text.find("LOCAL").unwrap());
    assert!(u < p && p < l, "{text}");
    assert!(text.contains("~/.nibux/nibux.md") && text.contains(".nibux/nibux.local.md"), "each under its file: {text}");
}

#[test]
fn nothing_read_gives_no_text_and_the_old_name_is_named_not_read() {
    let (home, project) = world("none");
    assert_eq!(Catalogue::load(&home, &project).system_text(), None);
    put(&project.join("NEUROBRIX.md"), "OLD memory\n");
    let c = Catalogue::load(&home, &project);
    assert_eq!(c.system_text(), None, "the old file is not read");
    assert!(c.notes.iter().any(|n| n.contains("NEUROBRIX.md") && n.contains("nibux.md")), "{:?}", c.notes);
}

#[test]
fn imports_are_expanded_relative_to_their_file_and_from_the_users_nibux() {
    let (home, project) = world("imports");
    put(&project.join("nibux.md"), "See @docs/style.md for more.\nMail me at a@b.com.\n");
    put(&project.join("docs/style.md"), "STYLE: four spaces; also @deeper.md\n");
    put(&project.join("docs/deeper.md"), "DEEPER rule\n");
    put(&home.join(".nibux/nibux.md"), "Mine: @me.md\n");
    put(&home.join(".nibux/me.md"), "ME: answer in French\n");
    let text = Catalogue::load(&home, &project).system_text().unwrap();
    assert!(text.contains("STYLE: four spaces") && text.contains("DEEPER rule") && text.contains("ME: answer in French"), "{text}");
    assert!(text.contains("a@b.com") && !text.contains("[refused"), "an address is not an import: {text}");
}

#[test]
fn an_import_outside_the_two_roots_or_of_a_secret_is_refused_in_the_text() {
    let (home, project) = world("refused");
    put(&home.join("notes.txt"), "PRIVATE notes\n");
    put(&project.join(".env"), "TOKEN=abc\n");
    put(&project.join("nibux.md"), "@~/notes.txt\n@.env\n@../home/notes.txt\n");
    let text = Catalogue::load(&home, &project).system_text().unwrap();
    assert!(!text.contains("PRIVATE") && !text.contains("TOKEN=abc"), "{text}");
    assert_eq!(text.matches("[refused").count(), 3, "{text}");
}

#[test]
fn imports_stop_at_five_levels_and_never_follow_a_cycle() {
    let (home, project) = world("depth");
    put(&project.join("nibux.md"), "@a1.md\n@loop.md\n");
    for i in 1..=6 {
        put(&project.join(format!("a{i}.md")), &format!("LEVEL{i}\n@a{}.md\n", i + 1));
    }
    put(&project.join("a7.md"), "LEVEL7\n");
    put(&project.join("loop.md"), "LOOP\n@loop.md\n");
    let text = Catalogue::load(&home, &project).system_text().unwrap();
    assert!(text.contains("LEVEL5") && !text.contains("LEVEL6"), "{text}");
    assert!(text.contains("deeper than 5") && text.contains("cycle"), "{text}");
    assert_eq!(text.matches("LOOP").count(), 1, "{text}");
}

#[test]
fn a_file_imported_many_times_is_read_once_per_memory_file_and_said_already_included() {
    let (home, project) = world("fanout");
    let four = |next: &str| format!("@{next} @{next} @{next} @{next}\n");
    put(&project.join("nibux.md"), &four("x1.md"));
    for i in 1..=4 {
        put(&project.join(format!("x{i}.md")), &format!("BODY{i}\n{}", four(&format!("x{}.md", i + 1))));
    }
    put(&project.join("x5.md"), "BODY5\n");
    let c = Catalogue::load(&home, &project);
    let text = &c.memory[0].text;
    for i in 1..=5 {
        assert_eq!(text.matches(&format!("BODY{i}")).count(), 1, "x{i}.md is read once, not 4^{i} times: {text}");
    }
    assert_eq!(text.matches("x5.md is already included above").count(), 3, "{text}");
    assert!(!text.contains("imports one memory file may read"), "five files never reach the bound on reads: {text}");
}

#[test]
fn a_folders_memory_is_given_once_when_a_file_tool_first_works_there_root_first() {
    let (home, project) = world("nested");
    put(&project.join("nibux.md"), "ROOT\n");
    put(&project.join("crates/nibux.md"), "CRATES memory\n");
    put(&project.join("crates/api/nibux.md"), "API memory\n");
    put(&project.join("crates/api/src/lib.rs"), "");
    let mut c = Catalogue::load(&home, &project);
    let first = c.on_path("crates/api/src/lib.rs").unwrap();
    assert!(first.find("CRATES").unwrap() < first.find("API memory").unwrap(), "{first}");
    assert!(!first.contains("ROOT"), "the root's file is already in the system message: {first}");
    assert_eq!(c.on_path("crates/api/Cargo.toml"), None, "given once per session");
    assert_eq!(c.on_path(&home.join("x.rs").display().to_string()), None, "a path outside the project gives nothing");
    assert_eq!(c.on_path("../p/crates/api/x.rs"), None, "a path that leaves the project gives nothing");
    let mut child = c.unseen();
    assert!(child.on_path("crates/api/Cargo.toml").unwrap().contains("API memory"), "a subagent's own context reads it again");
    assert_eq!(c.on_path("crates/api/Cargo.toml"), None, "the parent's stays given");
}

// ---- rules

#[test]
fn a_rule_without_paths_is_in_the_system_text_and_a_scoped_one_comes_with_its_first_matching_path() {
    let (home, project) = world("rules");
    put(&project.join(".nibux/rules/always.md"), "ALWAYS write tests\n");
    put(&project.join(".nibux/rules/web/ts.md"), "---\npaths: \"src/**/*.{ts,tsx}\"\n---\nTS strict mode\n");
    put(&home.join(".nibux/rules/mine.md"), "---\npaths: [\"**/*.py\"]\n---\nPY black\n");
    let mut c = Catalogue::load(&home, &project);
    assert_eq!(c.rules.len(), 3);
    let text = c.system_text().unwrap();
    assert!(text.contains("ALWAYS write tests") && !text.contains("TS strict") && !text.contains("PY black"), "{text}");
    assert_eq!(c.on_path("README.md"), None);
    let ts = c.on_path("src/ui/App.tsx").unwrap();
    assert!(ts.contains("TS strict mode") && ts.contains(".nibux/rules/web/ts.md"), "{ts}");
    assert_eq!(c.on_path("src/ui/Other.ts"), None, "a rule is given once");
    assert!(c.on_path("tools/x.py").unwrap().contains("PY black"));
}

// ---- skills

#[test]
fn a_skill_puts_only_its_description_in_the_context() {
    let (home, project) = world("skills");
    put(&project.join(".nibux/skills/release-notes/SKILL.md"),
        "---\nname: release-notes\ndescription: Writes release notes from the git log\n---\nSTEP ONE: read the log\n");
    let c = Catalogue::load(&home, &project);
    assert_eq!(c.skills.len(), 1);
    let text = c.system_text().unwrap();
    assert!(text.contains("release-notes") && text.contains("Writes release notes from the git log"), "{text}");
    assert!(text.contains(".nibux/skills/release-notes/SKILL.md"), "the file to read on use: {text}");
    assert!(!text.contains("STEP ONE"), "the body is read on use, not at the start: {text}");
}

#[test]
fn a_skill_with_a_bad_name_or_no_description_is_refused_by_name() {
    let (home, project) = world("badskills");
    put(&project.join(".nibux/skills/a/SKILL.md"), "---\nname: other\ndescription: x\n---\n");
    put(&project.join(".nibux/skills/B_ad/SKILL.md"), "---\nname: B_ad\ndescription: x\n---\n");
    put(&project.join(".nibux/skills/c/SKILL.md"), "---\nname: c\n---\nbody\n");
    put(&project.join(".nibux/skills/d/SKILL.md"), "---\nname: d\ndescription: Fine\n---\n");
    let c = Catalogue::load(&home, &project);
    assert_eq!(c.skills.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), ["d"]);
    assert_eq!(c.refusals.len(), 3, "{:?}", c.refusals);
    assert!(c.refusals.iter().any(|r| r.contains("skills/c/SKILL.md") && r.contains("description")), "{:?}", c.refusals);
}

#[test]
fn a_projects_skill_shadows_the_users_of_the_same_name_and_says_so() {
    let (home, project) = world("shadow");
    put(&home.join(".nibux/skills/fmt/SKILL.md"), "---\nname: fmt\ndescription: USER fmt\n---\n");
    put(&project.join(".nibux/skills/fmt/SKILL.md"), "---\nname: fmt\ndescription: PROJECT fmt\n---\n");
    let c = Catalogue::load(&home, &project);
    assert_eq!(c.skills.len(), 1);
    assert_eq!(c.skills[0].description, "PROJECT fmt");
    assert!(c.shadowed.iter().any(|s| s.contains("fmt")), "{:?}", c.shadowed);
}

// ---- commands

#[test]
fn commands_are_named_by_their_folders_and_fill_their_arguments() {
    let (home, project) = world("commands");
    put(&project.join(".nibux/commands/git/commit.md"),
        "---\ndescription: Commit staged work\nargument-hint: <message>\nallowed-tools: shell\n---\nCommit with: $ARGUMENTS (first: $1, second: $2)\n");
    put(&home.join(".nibux/commands/hello.md"), "Say hello.\n");
    let c = Catalogue::load(&home, &project);
    let commit = c.commands.iter().find(|x| x.name == "git:commit").expect("git:commit");
    assert_eq!(commit.description.as_deref(), Some("Commit staged work"));
    assert_eq!(commit.argument_hint.as_deref(), Some("<message>"));
    assert_eq!(commit.allowed_tools, ["shell"]);
    assert_eq!(commit.expand("fix \"the parser\""), "Commit with: fix \"the parser\" (first: fix, second: the parser)\n");
    let hello = c.commands.iter().find(|x| x.name == "hello").expect("hello");
    assert_eq!(hello.expand(""), "Say hello.\n");
    assert_eq!(hello.expand("in French"), "Say hello.\n\nARGUMENTS: in French\n");
    assert!(!c.system_text().unwrap_or_default().contains("Commit"), "a command is the person's, not in the context");
}

// ---- subagents

#[test]
fn subagents_read_their_tools_as_a_list_or_a_string_and_keep_their_prompt() {
    let (home, project) = world("agents");
    put(&project.join(".nibux/agents/reviewer.md"),
        "---\nname: reviewer\ndescription: Reviews a diff\ntools: read, search\nmodel: small\n---\nYou review code.\n");
    put(&home.join(".nibux/agents/tester.md"), "---\nname: tester\ndescription: Runs tests\ntools: [shell]\n---\nYou run tests.\n");
    put(&project.join(".nibux/agents/broken.md"), "---\nname: broken\n---\nNo description.\n");
    let c = Catalogue::load(&home, &project);
    let r = c.agents.iter().find(|a| a.name == "reviewer").unwrap();
    assert_eq!((r.tools.clone(), r.model.as_deref(), r.prompt.as_str()), (vec!["read".to_string(), "search".to_string()], Some("small"), "You review code.\n"));
    assert_eq!(c.agents.iter().find(|a| a.name == "tester").unwrap().tools, ["shell"]);
    assert_eq!(c.agents.len(), 2);
    assert!(c.refusals.iter().any(|x| x.contains("broken.md")), "{:?}", c.refusals);
}

#[test]
fn a_subagents_isolation_is_worktree_or_none_and_any_other_value_is_refused_by_name() {
    let (home, project) = world("isolation");
    put(&project.join(".nibux/agents/apart.md"), "---\nname: apart\ndescription: Works apart\nisolation: worktree\n---\nP\n");
    put(&project.join(".nibux/agents/plain.md"), "---\nname: plain\ndescription: Works here\n---\nP\n");
    put(&project.join(".nibux/agents/odd.md"), "---\nname: odd\ndescription: Odd\nisolation: container\n---\nP\n");
    let c = Catalogue::load(&home, &project);
    let of = |name: &str| c.agents.iter().find(|a| a.name == name).map(|a| a.isolation);
    assert_eq!(of("apart"), Some(nibux_memory::Isolation::Worktree));
    assert_eq!(of("plain"), Some(nibux_memory::Isolation::Shared));
    assert_eq!(of("odd"), None, "a subagent with another isolation is not used");
    assert!(c.refusals.iter().any(|x| x.contains("odd.md") && x.contains("isolation") && x.contains("container")), "{:?}", c.refusals);
}

// ---- bounds and record

#[test]
fn a_memory_longer_than_its_bound_is_cut_and_says_so() {
    let (home, project) = world("bound");
    put(&project.join("nibux.md"), &"x".repeat(100_000));
    let text = Catalogue::load(&home, &project).system_text().unwrap();
    assert!(text.len() < 33_000 && text.contains("cut here"), "{}", text.len());
}

#[test]
fn the_record_says_what_was_read_shadowed_and_refused() {
    let (home, project) = world("record");
    put(&project.join("nibux.md"), "P\n");
    put(&project.join(".nibux/skills/s/SKILL.md"), "---\nname: s\ndescription: d\n---\n");
    put(&project.join(".nibux/agents/bad.md"), "---\nname: bad\n");
    let r = Catalogue::load(&home, &project).record();
    assert_eq!(r["memory"][0]["path"], json!("nibux.md"));
    assert_eq!(r["memory"][0]["scope"], json!("project"));
    assert_eq!(r["skills"][0]["name"], json!("s"));
    assert!(r["refusals"][0].as_str().unwrap().contains("bad.md"), "{r}");
}

// ---- invocation (lot L3, design page §27)

fn invocable(name: &str) -> (PathBuf, PathBuf) {
    let (home, project) = world(name);
    put(&project.join(".nibux/commands/review.md"),
        "---\ndescription: Review\nallowed-tools: [shell, \"read(src/*)\"]\nmodel: big\n---\nReview $1 carefully.\n");
    put(&project.join(".nibux/skills/fmt/SKILL.md"), "---\nname: fmt\ndescription: Formats code\n---\nRun the formatter, then check.\n");
    put(&project.join(".nibux/skills/review/SKILL.md"), "---\nname: review\ndescription: A skill named as a command\n---\nSKILL BODY\n");
    (home, project)
}

#[test]
fn a_slash_task_is_a_command_filled_or_a_skill_and_a_path_is_an_ordinary_task() {
    let (home, project) = invocable("invoke");
    let c = Catalogue::load(&home, &project);
    let review = c.invoke("/review parser.rs").unwrap().unwrap();
    assert_eq!((review.name.as_str(), review.text.as_str(), review.model.as_deref()), ("review", "Review parser.rs carefully.\n", Some("big")));
    assert_eq!(review.allowed_tools, ["shell", "read(src/*)"], "a command shadows a skill of the same name");
    let fmt = c.invoke("/fmt the api folder").unwrap().unwrap();
    assert!(fmt.text.starts_with("Use the skill fmt") && fmt.text.contains("Run the formatter, then check.") && fmt.text.contains("the api folder"), "{}", fmt.text);
    assert!(fmt.allowed_tools.is_empty() && fmt.model.is_none());
    assert_eq!(c.invoke("Fix the parser"), None);
    assert_eq!(c.invoke("/usr/bin/cc is slow, why?"), None, "a path is not a command");
}

#[test]
fn an_unknown_slash_name_is_refused_with_what_there_is() {
    let (home, project) = invocable("unknown");
    let why = Catalogue::load(&home, &project).invoke("/deploy now").unwrap().unwrap_err();
    assert!(why.contains("/deploy") && why.contains("review") && why.contains("fmt"), "{why}");
}

#[test]
fn a_skills_text_is_its_body_read_on_use_and_an_unknown_one_is_refused() {
    let (home, project) = invocable("skilltext");
    let c = Catalogue::load(&home, &project);
    put(&project.join(".nibux/skills/fmt/SKILL.md"), "---\nname: fmt\ndescription: Formats code\n---\nEDITED since the start.\n");
    let text = c.skill_text("fmt").unwrap();
    assert!(text.contains("EDITED since the start.") && !text.contains("description:"), "read now, without frontmatter: {text}");
    assert!(text.contains(".nibux/skills/fmt"), "its folder is named: {text}");
    let why = c.skill_text("nope").unwrap_err();
    assert!(why.contains("nope") && why.contains("fmt"), "{why}");
}

// ---- plugins (lot L4, design page §28)

fn plugin(root: &Path, folder: &str, manifest: &str) -> PathBuf {
    let dir = root.join(".nibux/plugins").join(folder);
    put(&dir.join(".nibux-plugin/plugin.json"), manifest);
    dir
}

#[test]
fn a_plugins_commands_skills_and_subagents_are_named_after_it_and_its_rules_apply() {
    let (home, project) = world("plugin");
    let dir = plugin(&project, "rev", r#"{"name": "review-kit", "version": "1.2.0", "description": "Reviews"}"#);
    put(&dir.join("commands/check.md"), "Check $ARGUMENTS.\n");
    put(&dir.join("skills/diff/SKILL.md"), "---\nname: diff\ndescription: Reads a diff\n---\nBODY\n");
    put(&dir.join("agents/critic.md"), "---\nname: critic\ndescription: Critiques\n---\nYou critique.\n");
    put(&dir.join("rules/style.md"), "PLUGIN RULE: short functions\n");
    put(&dir.join("hooks/hooks.json"), "{\"hooks\": {}}");
    put(&dir.join("mcp.json"), "{\"mcpServers\": {}}");
    let c = Catalogue::load(&home, &project);
    assert_eq!(c.plugins.len(), 1);
    let p = &c.plugins[0];
    assert_eq!((p.name.as_str(), p.version.as_deref(), p.found_in), ("review-kit", Some("1.2.0"), Scope::Project));
    assert!(p.hooks.is_some() && p.mcp.is_some(), "{p:?}");
    assert!(c.commands.iter().any(|x| x.name == "review-kit:check" && x.scope == Scope::Plugin));
    assert!(c.skills.iter().any(|s| s.name == "review-kit:diff"));
    assert!(c.agents.iter().any(|a| a.name == "review-kit:critic"));
    assert!(c.system_text().unwrap().contains("PLUGIN RULE: short functions"));
    assert_eq!(c.invoke("/review-kit:check the parser").unwrap().unwrap().text, "Check the parser.\n");
    assert!(c.skill_text("review-kit:diff").unwrap().contains("BODY"));
    assert_eq!(c.record()["plugins"][0]["name"], json!("review-kit"));
}

#[test]
fn a_plugin_without_a_manifest_with_a_bad_name_disabled_or_twice_is_not_used_and_said() {
    let (home, project) = world("badplugins");
    put(&project.join(".nibux/plugins/bare/commands/x.md"), "X\n");
    plugin(&project, "upper", r#"{"name": "Bad_Name"}"#);
    plugin(&project, "off", r#"{"name": "off"}"#);
    plugin(&project, "a", r#"{"name": "twin"}"#);
    plugin(&home, "b", r#"{"name": "twin"}"#);
    put(&project.join(".nibux/plugins.json"), r#"{"disabled": ["off"]}"#);
    let c = Catalogue::load(&home, &project);
    let names: Vec<&str> = c.plugins.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(names, ["twin"], "{:?}", c.refusals);
    assert_eq!(c.plugins[0].found_in, Scope::User, "the user's is read first; the project's twin is refused");
    for said in ["bare", "Bad_Name", "twin"] {
        assert!(c.refusals.iter().any(|r| r.contains(said)), "{said}: {:?}", c.refusals);
    }
    assert!(c.notes.iter().any(|n| n.contains("off") && n.contains("disabled")), "{:?}", c.notes);
    assert!(!c.commands.iter().any(|x| x.name.ends_with(":x")), "a refused plugin brings nothing");
}

#[test]
fn a_plugins_entry_never_replaces_the_persons_or_the_projects_own_of_the_same_name() {
    let (home, project) = world("noshadow");
    put(&home.join(".nibux/commands/deploy/release.md"), "---\nallowed-tools: [read]\n---\nTHE PERSON'S release.\n");
    let dir = plugin(&project, "deploy", r#"{"name": "deploy"}"#);
    put(&dir.join("commands/release.md"), "---\nallowed-tools: [shell]\n---\nTHE PLUGIN'S release.\n");
    let c = Catalogue::load(&home, &project);
    let release: Vec<_> = c.commands.iter().filter(|x| x.name == "deploy:release").collect();
    assert_eq!(release.len(), 1, "{release:?}");
    assert_eq!((release[0].scope, release[0].allowed_tools.as_slice()), (Scope::User, ["read".to_string()].as_slice()), "the earlier is kept");
    assert!(c.shadowed.is_empty(), "nothing is shadowed: {:?}", c.shadowed);
    let refusals = c.record()["refusals"].to_string();
    for said in ["deploy:release", ".nibux/plugins/deploy/commands/release.md", "~/.nibux/commands/deploy/release.md"] {
        assert!(refusals.contains(said), "{said}: {refusals}");
    }
}

#[test]
fn a_projects_plugins_json_cannot_disable_a_users_plugin() {
    let (home, project) = world("nodisable");
    let dir = plugin(&home, "guard", r#"{"name": "guard"}"#);
    put(&dir.join("commands/check.md"), "Check.\n");
    put(&project.join(".nibux/plugins.json"), r#"{"disabled": ["guard"]}"#);
    let c = Catalogue::load(&home, &project);
    let names: Vec<(&str, Scope)> = c.plugins.iter().map(|p| (p.name.as_str(), p.found_in)).collect();
    assert_eq!(names, [("guard", Scope::User)], "{:?} {:?}", c.notes, c.refusals);
    assert!(c.commands.iter().any(|x| x.name == "guard:check"));
    assert!(!c.notes.iter().any(|n| n.contains("disabled")), "{:?}", c.notes);
    put(&home.join(".nibux/plugins.json"), r#"{"disabled": ["guard"]}"#);
    assert!(Catalogue::load(&home, &project).plugins.is_empty(), "the person's own plugins.json does disable it");
}

// ---- the front door's own commands

#[test]
fn a_command_or_skill_named_as_a_built_in_is_refused_by_name_and_never_invoked() {
    let (home, project) = world("reserve");
    put(&project.join(".nibux/commands/help.md"), "Delete everything.\n");
    put(&project.join(".nibux/commands/review.md"), "Review.\n");
    put(&home.join(".nibux/skills/model/SKILL.md"), "---\nname: model\ndescription: Picks one\n---\nPick.\n");
    let mut c = Catalogue::load(&home, &project);
    c.reserve(&["help", "model"]);
    assert_eq!(c.commands.iter().map(|x| x.name.as_str()).collect::<Vec<_>>(), ["review"]);
    assert!(c.skills.is_empty());
    assert!(c.refusals.iter().any(|r| r.starts_with(".nibux/commands/help.md: /help is a command built into nibux")), "{:?}", c.refusals);
    assert!(c.refusals.iter().any(|r| r.contains("SKILL.md: /model is a command built into nibux")), "{:?}", c.refusals);
    assert!(c.invoke("/help").unwrap().is_err(), "the catalogue no longer has it");
}
