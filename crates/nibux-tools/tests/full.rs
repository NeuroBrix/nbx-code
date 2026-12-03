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
            let optional = spec.name == "insert" && p.as_str() == "after_line";        // left out: the end of the file
            assert!(optional || required.contains(&p.as_str()), "{}: `{p}` is not required — a forced call could leave it out", spec.name);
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
            if name == "insert" && key == "after_line" {
                continue;                                                            // optional: the end of the file
            }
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
    assert_eq!(ok(&mut tools, "read", json!({"path": "src/cart.py"})), "1\tdef total(x):\n2\t    return x - 10\n(end of file: 2 lines)");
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

/// Two model families, adding a function to a file that ends in code, counted the last line one short and split the
/// function before it. The end needs no count: `after_line` left out puts the text at the end of the file (0 the top,
/// N after line N), and the read view closes with the file's end and its number of lines.
#[test]
fn insert_without_after_line_adds_at_the_end_and_the_read_view_marks_the_end() {
    let (project, mut tools) = world("end");
    let said = ok(&mut tools, "insert", json!({"path": "src/cart.py", "text": "\ndef tax(x):\n    return x * 0.2\n"}));
    assert!(said.starts_with("inserted after line 2 of src/cart.py:"), "{said}");
    assert_eq!(fs::read_to_string(project.join("src/cart.py")).unwrap(), "def total(x):\n    return x - 10\n\ndef tax(x):\n    return x * 0.2\n");
    ok(&mut tools, "insert", json!({"path": "src/cart.py", "after_line": 0, "text": "# cart\n"}));
    ok(&mut tools, "insert", json!({"path": "src/cart.py", "after_line": 3, "text": "# end of total\n"}));
    assert_eq!(fs::read_to_string(project.join("src/cart.py")).unwrap(),
               "# cart\ndef total(x):\n    return x - 10\n# end of total\n\ndef tax(x):\n    return x * 0.2\n");
    // a last line without its newline: the view still ends with the marker on its own line, and an insert at the end
    // starts on a line of its own
    fs::write(project.join("bare.txt"), "one\ntwo").unwrap();
    assert_eq!(ok(&mut tools, "read", json!({"path": "bare.txt"})), "1\tone\n2\ttwo\n(end of file: 2 lines)");
    ok(&mut tools, "insert", json!({"path": "bare.txt", "text": "three\n"}));
    assert_eq!(fs::read_to_string(project.join("bare.txt")).unwrap(), "one\ntwo\nthree\n");
    assert!(refused(&mut tools, "insert", json!({"path": "bare.txt", "after_line": "end", "text": "x\n"})).contains("`after_line`"));
}

/// Recorded live from two model families (Qwen2.5-Coder-7B, Qwen3-Coder-30B), asked to add a function to a file that
/// ends in code: both read lines 1-2, then asked to insert after line 1, the `def` line, which split `mean` — Qwen2.5
/// even with `after_line` optional and the view's `(end of file: 2 lines)`. In a Python file, a text that starts less
/// indented than the line after the place asked would split that line's block: refused by name with the exact fix,
/// nothing written (never moved behind the model's back).
#[test]
fn an_insert_that_would_split_a_python_block_is_refused_with_the_fix() {
    let (project, mut tools) = world("split");
    let mean = "def mean(xs):\n    return sum(xs) / len(xs)\n";
    let recorded = [
        "\ndef median(xs):\n    sorted_xs = sorted(xs)\n    n = len(sorted_xs)\n    if n % 2 == 1:\n        return sorted_xs[n // 2]\n    else:\n        return (sorted_xs[n // 2 - 1] + sorted_xs[n // 2]) / 2\n",
        "def median(xs):\n    sorted_xs = sorted(xs)\n    n = len(sorted_xs)\n    if n % 2 == 0:\n        return (sorted_xs[n//2 - 1] + sorted_xs[n//2]) / 2\n    else:\n        return sorted_xs[n//2]\n",
    ];
    fs::write(project.join("stats.py"), mean).unwrap();
    for text in recorded {
        let said = refused(&mut tools, "insert", json!({"after_line": 1, "path": "stats.py", "text": text}));
        assert_eq!(said, "insert: after line 1 would split the block of `def mean(xs):` (lines 1-2) in stats.py: insert after line 2, \
                          or omit `after_line` to add at the end of the file; nothing changed");
        assert_eq!(fs::read_to_string(project.join("stats.py")).unwrap(), mean, "nothing written");
    }
    // the fix the refusal names lands after mean
    ok(&mut tools, "insert", json!({"after_line": 2, "path": "stats.py", "text": recorded[1]}));
    assert_eq!(fs::read_to_string(project.join("stats.py")).unwrap(), format!("{mean}{}", recorded[1]));
    // a text as indented as the block goes where it was asked: inside it
    fs::write(project.join("stats.py"), mean).unwrap();
    ok(&mut tools, "insert", json!({"after_line": 1, "path": "stats.py", "text": "    xs = list(xs)\n"}));
    assert_eq!(fs::read_to_string(project.join("stats.py")).unwrap(), "def mean(xs):\n    xs = list(xs)\n    return sum(xs) / len(xs)\n");
    // the block named ends at the first line as little indented as the text: the next function is not counted in
    fs::write(project.join("m.py"), "def a():\n    return 1\n\ndef b():\n    return 2\n").unwrap();
    assert!(refused(&mut tools, "insert", json!({"after_line": 1, "path": "m.py", "text": "def c():\n    return 3\n"}))
        .contains("the block of `def a():` (lines 1-2) in m.py: insert after line 2,"));
    // a Python script known by its `#!` line, without the extension, is Python too
    fs::write(project.join("tool"), "#!/usr/bin/env python3\ndef main():\n    pass\n").unwrap();
    assert!(refused(&mut tools, "insert", json!({"after_line": 2, "path": "tool", "text": "def other():\n    pass\n"}))
        .contains("insert after line 3,"));
}

/// Only Python: in C (or Go, or a shell script) a line at column 0 inside a block is often meant — an `#ifdef`, a
/// label, the end of a heredoc — and is written exactly where it was asked.
#[test]
fn outside_python_a_line_at_column_zero_inside_a_block_is_written_where_asked() {
    let (project, mut tools) = world("c-ifdef");
    fs::write(project.join("f.c"), "int f(void) {\n    int x = 1;\n    return x;\n}\n").unwrap();
    let said = ok(&mut tools, "insert", json!({"after_line": 2, "path": "f.c", "text": "#ifdef DEBUG\n    x = 2;\n#endif\n"}));
    assert!(said.starts_with("inserted after line 2 of f.c:"), "{said}");
    assert_eq!(fs::read_to_string(project.join("f.c")).unwrap(),
               "int f(void) {\n    int x = 1;\n#ifdef DEBUG\n    x = 2;\n#endif\n    return x;\n}\n");
}
