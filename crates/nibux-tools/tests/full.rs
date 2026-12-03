//! The full tool set (design page §16), run through the real sandbox: one tool per action, every argument required.
//! The same contract on every system: only the PATH given differs (`path`).
use nibux_sandbox::{Level, Network, Policy};
use nibux_tools::{Effect, ToolSet};
use serde_json::{json, Value};
use std::fs;
use std::path::PathBuf;
use std::time::Duration;

fn world(name: &str) -> (PathBuf, ToolSet) {
    let root = std::env::temp_dir().join(format!("nibux-full-{}-{}", name, std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let project = root.join("project");
    for d in [project.join(".git"), project.join(".nibux/sessions"), project.join("src/deep"), root.join("home")] {
        fs::create_dir_all(d).unwrap();
    }
    fs::write(project.join("src/cart.py"), "def total(x):\n    return x - 10\n").unwrap();
    fs::write(project.join("src/deep/notes.txt"), "the cart is small\n").unwrap();
    fs::write(project.join(".git/config"), "cart in git\n").unwrap();
    fs::write(project.join(".nibux/sessions/s.jsonl"), "cart in a journal\n").unwrap();
    fs::write(project.join("README.md"), "A cart.\n").unwrap();
    let policy = Policy::new(&project, &root.join("home"), Level::Project, Network::Isolated);
    let env = vec![("PATH".to_string(), path())];
    (project.canonicalize().unwrap(), ToolSet::full(policy, env, Duration::from_secs(20)))
}

#[cfg(unix)]
fn path() -> String {
    "/usr/bin:/bin".to_string()
}

#[cfg(windows)]
fn path() -> String {
    let root = std::env::var("SystemRoot").unwrap();
    format!(r"{root}\System32;{root};{root}\System32\WindowsPowerShell\v1.0")
}

fn ok(tools: &mut ToolSet, name: &str, arguments: Value) -> String {
    let r = tools.run(name, &arguments);
    assert!(!r.is_error, "{name} {arguments}: {}", r.output);
    r.output
}

fn refused(tools: &mut ToolSet, name: &str, arguments: Value) -> String {
    let r = tools.run(name, &arguments);
    assert!(r.is_error, "{name} {arguments} should be refused: {}", r.output);
    r.output
}

#[test]
fn the_full_set_is_the_shell_and_one_tool_per_action_each_requiring_every_argument_it_has() {
    let (_, tools) = world("specs");
    let specs = tools.specs();
    let names: Vec<&str> = specs.iter().map(|s| s.name).collect();
    assert_eq!(names, ["shell", "read", "create", "replace", "insert", "find", "search"]);
    for spec in &specs {
        let properties: Vec<&String> = spec.parameters["properties"].as_object().unwrap().keys().collect();
        let required: Vec<&str> = spec.parameters["required"].as_array().unwrap().iter().map(|v| v.as_str().unwrap()).collect();
        for p in &properties {
            assert!(required.contains(&p.as_str()), "{}: `{p}` is not required — a forced call could leave it out", spec.name);
        }
        assert_eq!(spec.parameters["additionalProperties"], false, "{}", spec.name);
    }
    let effect = |n: &str| specs.iter().find(|s| s.name == n).unwrap().effect;
    assert_eq!((effect("read"), effect("find"), effect("search")), (Effect::ReadsOnly, Effect::ReadsOnly, Effect::ReadsOnly));
    assert_eq!((effect("create"), effect("replace"), effect("insert")), (Effect::Writes, Effect::Writes, Effect::Writes));
}

#[test]
fn every_argument_a_tool_reads_is_one_its_schema_requires() {
    // each tool refuses by name when ONE of its arguments is left out: the argument is read, so it must be required
    let (_, mut tools) = world("reads");
    let whole = [("read", json!({"path": "README.md"})), ("create", json!({"path": "new.txt", "text": "x"})),
                 ("replace", json!({"path": "README.md", "old": "cart", "new": "basket"})),
                 ("insert", json!({"path": "README.md", "after_line": 0, "text": "top\n"})),
                 ("find", json!({"pattern": "*"})), ("search", json!({"text": "cart"}))];
    let specs = tools.specs();
    for (name, arguments) in whole {
        let required = &specs.iter().find(|s| s.name == name).unwrap().parameters["required"];
        for key in arguments.as_object().unwrap().keys() {
            assert!(required.as_array().unwrap().contains(&json!(key)), "{name} reads `{key}`, which its schema does not require");
            let mut fewer = arguments.clone();
            fewer.as_object_mut().unwrap().remove(key);
            let said = refused(&mut tools, name, fewer);
            assert!(said.contains(&format!("`{key}`")), "{name} without {key}: {said}");
        }
    }
}

#[test]
fn read_create_replace_insert_work_and_refuse_by_name() {
    let (project, mut tools) = world("edits");
    assert_eq!(ok(&mut tools, "read", json!({"path": "src/cart.py"})), "1\tdef total(x):\n2\t    return x - 10\n");
    ok(&mut tools, "create", json!({"path": "src/new.py", "text": "x = 1\n"}));
    assert!(refused(&mut tools, "create", json!({"path": "src/new.py", "text": "y\n"})).contains("exists"));
    ok(&mut tools, "replace", json!({"path": "src/cart.py", "old": "x - 10", "new": "x * 0.9"}));
    assert_eq!(fs::read_to_string(project.join("src/cart.py")).unwrap(), "def total(x):\n    return x * 0.9\n");
    assert!(refused(&mut tools, "replace", json!({"path": "src/cart.py", "old": "absent", "new": "b"})).starts_with("replace: `old` was not found"));
    ok(&mut tools, "insert", json!({"path": "src/cart.py", "after_line": 0, "text": "# cart\n"}));
    assert!(fs::read_to_string(project.join("src/cart.py")).unwrap().starts_with("# cart\n"));
    assert!(refused(&mut tools, "insert", json!({"path": "src/cart.py", "after_line": 9, "text": "z\n"})).contains("past its end"));
    assert!(refused(&mut tools, "create", json!({"path": ".git/hooks/x", "text": "y\n"})).starts_with("create:"), "the sandbox keeps .git read-only");
}

/// Recorded from a model: after a `read`, its `insert` carried the view's own `N<TAB>` numbers, and they were written
/// into the file. A text whose adjacent lines carry the view's numbering (N, then N+1) is refused by name when the
/// file's own lines do not carry it, and nothing changes; the numbers are never stripped behind the model's back.
#[test]
fn a_text_carrying_the_read_views_numbers_is_refused_by_name_and_nothing_changes() {
    let (project, mut tools) = world("view-numbers");
    let before = fs::read_to_string(project.join("src/cart.py")).unwrap();
    let recorded = "\n3\ndef median(xs):\n4\t    sorted_xs = sorted(xs)\n5\t    n = len(sorted_xs)\n6\t    if n % 2 == 1:\n\
                    7\t        return sorted_xs[n // 2]\n8\t    else:\n9\t        return (sorted_xs[n // 2 - 1] + sorted_xs[n // 2]) / 2\n";
    let said = refused(&mut tools, "insert", json!({"path": "src/cart.py", "after_line": 2, "text": recorded}));
    assert!(said.starts_with("insert: ") && said.contains("numbers the read view adds"), "{said}");
    let numbered = "1\tdef total(x):\n2\t    return x - 10\n";
    assert!(refused(&mut tools, "replace", json!({"path": "src/cart.py", "old": numbered, "new": "x\n"})).contains("`old`"));
    assert!(refused(&mut tools, "replace", json!({"path": "src/cart.py", "old": "x - 10", "new": "7\ta\n8\tb\n"})).contains("`new`"));
    assert_eq!(fs::read_to_string(project.join("src/cart.py")).unwrap(), before);
    // what is not the view's numbering is written as given: one numbered line, numbers that do not follow, no tab
    ok(&mut tools, "insert", json!({"path": "src/cart.py", "after_line": 0, "text": "1\tone\n3\tthree\n"}));
    ok(&mut tools, "insert", json!({"path": "src/cart.py", "after_line": 0, "text": "1 one\n2 two\n"}));
    ok(&mut tools, "insert", json!({"path": "src/cart.py", "after_line": 0, "text": "7\tone line\n"}));
}

/// A file whose own lines are numbered that way (a tab-separated table with an id column) takes such a text: its
/// numbers are the file's data, not the view's. A new file has no view yet: `create` writes its text as given.
#[test]
fn a_file_numbered_by_its_own_data_takes_numbered_lines_and_a_new_file_is_written_as_given() {
    let (project, mut tools) = world("tsv-ids");
    fs::write(project.join("people.tsv"), "1\tAlice\n2\tBob\n").unwrap();
    ok(&mut tools, "insert", json!({"path": "people.tsv", "after_line": 2, "text": "3\tCarol\n4\tDan\n"}));
    ok(&mut tools, "replace", json!({"path": "people.tsv", "old": "1\tAlice\n2\tBob\n", "new": "1\tAlicia\n2\tBob\n"}));
    assert_eq!(fs::read_to_string(project.join("people.tsv")).unwrap(), "1\tAlicia\n2\tBob\n3\tCarol\n4\tDan\n");
    ok(&mut tools, "create", json!({"path": "ids.tsv", "text": "1\tAlice\n2\tBob\n"}));
    assert_eq!(fs::read_to_string(project.join("ids.tsv")).unwrap(), "1\tAlice\n2\tBob\n");
}

#[test]
fn find_lists_matching_paths_across_directories_and_never_inside_git_or_the_journals() {
    let (_, mut tools) = world("find");
    assert_eq!(ok(&mut tools, "find", json!({"pattern": "*.py"})), "src/cart.py");
    assert_eq!(ok(&mut tools, "find", json!({"pattern": "src/*"})), "src/cart.py\nsrc/deep/notes.txt");
    let all = ok(&mut tools, "find", json!({"pattern": "*"}));
    assert!(!all.contains(".git") && !all.contains(".nibux"), "{all}");
    assert!(ok(&mut tools, "find", json!({"pattern": "*.rs"})).starts_with("no file of the project matches"));
}

#[test]
fn search_finds_a_fixed_string_with_its_line_and_never_inside_git_or_the_journals() {
    let (_, mut tools) = world("search");
    let found = ok(&mut tools, "search", json!({"text": "cart"}));
    let mut lines: Vec<&str> = found.lines().collect();
    lines.sort_unstable();
    assert_eq!(lines, ["README.md:1:A cart.", "src/deep/notes.txt:1:the cart is small"]);
    assert!(ok(&mut tools, "search", json!({"text": "x - 10"})).contains("src/cart.py:2:"), "a fixed string: `-` is literal");
    assert!(ok(&mut tools, "search", json!({"text": ".*"})).contains("is in no file"), "not a pattern");
    assert!(refused(&mut tools, "search", json!({"text": ""})).contains("empty"));
}

#[test]
fn a_name_outside_the_set_is_refused_with_the_sets_names() {
    let (_, mut tools) = world("names");
    let said = refused(&mut tools, "edit", json!({"action": "view", "path": "README.md"}));
    assert!(said.contains("no tool named edit") && said.contains("read, create, replace"), "{said}");
}

#[test]
fn an_edit_returns_where_it_landed_as_numbered_lines_with_their_context() {
    let (project, mut tools) = world("hunk");
    fs::write(project.join("m.py"), "a = 1\nb = 2\nc = 3\nd = 4\ne = 5\nf = 6\n").unwrap();
    let said = ok(&mut tools, "replace", json!({"path": "m.py", "old": "d = 4", "new": "d = 40\nd2 = 41"}));
    assert_eq!(said, "replaced in m.py at line 4:\n  2 │ b = 2\n  3 │ c = 3\n- 4 │ d = 4\n+ 4 │ d = 40\n+ 5 │ d2 = 41\n  6 │ e = 5\n  7 │ f = 6");
    let said = ok(&mut tools, "insert", json!({"path": "m.py", "after_line": 0, "text": "# top\n"}));
    assert_eq!(said, "inserted after line 0 of m.py:\n+ 1 │ # top\n  2 │ a = 1\n  3 │ b = 2");
    let said = ok(&mut tools, "replace", json!({"path": "m.py", "old": "a = 1\n", "new": "a = 10\n"}));
    assert!(said.contains("- 2 │ a = 1\n+ 2 │ a = 10\n  3 │ b = 2"), "a whole line with its newline is one line: {said}");
}

/// Found writing the docs on Linux: a create under a folder that does not exist was said "exists", because
/// the shell's "Directory nonexistent" was read as text. Whether the file exists is now the writer's own exit code.
#[test]
fn a_create_in_a_missing_folder_says_the_folder_is_missing_never_that_the_file_exists() {
    let (p, mut tools) = world("create-missing-dir");
    let said = refused(&mut tools, "create", json!({"path": "nowhere/new.py", "text": "x\n"}));
    assert!(!said.contains("exists") && said.contains("nowhere/new.py"), "{said}");
    assert!(!p.join("nowhere").exists());
    ok(&mut tools, "create", json!({"path": "made.py", "text": "x\n"}));
    assert!(refused(&mut tools, "create", json!({"path": "made.py", "text": "y\n"})).contains("exists"), "a real one still is");
    assert_eq!(fs::read_to_string(p.join("made.py")).unwrap(), "x\n");
}
