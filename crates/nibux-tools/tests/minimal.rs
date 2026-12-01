//! The minimal tool set (a shell whose working directory persists, and an editor), run through the real sandbox.
//! The same contract on every system: what differs is said in `system` (the shell's own words, the PATH given).
use nibux_sandbox::{Level, Network, Policy};
use nibux_tools::{Effect, ToolSet};
use serde_json::json;
use std::fs;
use std::path::PathBuf;
use std::time::Duration;
use system::*;

/// The command lines this contract runs, in the language of this system's shell (POSIX `sh`), and the PATH given.
#[cfg(unix)]
mod system {
    pub const WHERE: &str = "pwd";
    pub const WHERE_THEN_INTO_SRC: &str = "pwd && cd src && pwd";
    pub const WHERE_THEN_FIRST_LINE: &str = "pwd; cat lib.txt | head -1";
    pub const SAY_THE_TOKEN: &str = "printf '%s' \"$API_TOKEN\"";
    pub const LONG_OUTPUT: &str = "yes 0123456789 | head -c 200000";
    pub const FLOOD_FROM_SRC: &str = "cd src && head -c 20000000 /dev/zero | tr '\\0' a";

    pub fn path() -> String {
        "/usr/bin:/bin".to_string()
    }

    /// `path` as the file system names it.
    pub fn real(path: &std::path::Path) -> std::path::PathBuf {
        path.canonicalize().unwrap()
    }
}

/// Windows: the shell is Windows PowerShell 5.1, its location on the `Project:` drive (docs/sandbox.md): where it
/// stands is `(Get-Location).ProviderPath`, the real folder.
#[cfg(windows)]
mod system {
    pub const WHERE: &str = r"(Get-Location).ProviderPath.TrimEnd('\')";
    pub const WHERE_THEN_INTO_SRC: &str = r"(Get-Location).ProviderPath.TrimEnd('\'); cd src; (Get-Location).ProviderPath.TrimEnd('\')";
    pub const WHERE_THEN_FIRST_LINE: &str = r"(Get-Location).ProviderPath.TrimEnd('\'); Get-Content lib.txt -TotalCount 1";
    pub const SAY_THE_TOKEN: &str = "[Console]::Out.Write($env:API_TOKEN)";
    pub const LONG_OUTPUT: &str = "[Console]::Out.Write('0123456789' * 20000)";
    pub const FLOOD_FROM_SRC: &str = "cd src; [Console]::Out.Write('a' * 20000000)";

    pub fn path() -> String {
        let root = std::env::var("SystemRoot").unwrap();
        format!(r"{root}\System32;{root};{root}\System32\WindowsPowerShell\v1.0")
    }

    /// `path` as the file system names it, without the `\\?\` prefix `canonicalize` gives: as a command reads it.
    pub fn real(path: &std::path::Path) -> std::path::PathBuf {
        let real = path.canonicalize().unwrap();
        let text = real.to_str().unwrap();
        std::path::PathBuf::from(text.strip_prefix(r"\\?\").unwrap_or(text))
    }
}

/// A command's output with its lines ended by LF (PowerShell ends them with CR LF).
fn lf(output: &str) -> String {
    output.replace("\r\n", "\n")
}

struct World {
    project: PathBuf,
    outside: PathBuf,
}

fn world(name: &str) -> (World, ToolSet) {
    let root = std::env::temp_dir().join(format!("nibux-tools-{}-{}", name, std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let w = World { project: root.join("project"), outside: root.join("outside") };
    for d in [w.project.join(".git"), w.project.join("src"), w.outside.clone(), root.join("home")] {
        fs::create_dir_all(d).unwrap();
    }
    fs::write(w.project.join("src/lib.txt"), "alpha\nbeta\ngamma\nbeta again\n").unwrap();
    fs::write(w.project.join(".env"), "PASSWORD=in-a-file\n").unwrap();
    let policy = Policy::new(&w.project, &root.join("home"), Level::Project, Network::Isolated);
    let env = vec![("PATH".to_string(), path()), ("API_TOKEN".to_string(), "sk-test-abcdef123456".to_string())];
    let tools = ToolSet::minimal(policy, env, Duration::from_secs(20));
    let w = World { project: real(&w.project), outside: real(&w.outside) };
    (w, tools)
}

#[test]
fn the_minimal_set_is_two_tools_each_with_a_schema_and_its_effect() {
    let (_, tools) = world("specs");
    let specs = tools.specs();
    assert_eq!(specs.iter().map(|s| s.name).collect::<Vec<_>>(), vec!["shell", "edit"]);
    assert_eq!(specs[0].effect, Effect::RunsProcess);
    assert_eq!(specs[1].effect, Effect::Writes);
    for spec in &specs {
        assert_eq!(spec.parameters["type"], "object");
        assert!(spec.parameters["required"].as_array().is_some_and(|r| !r.is_empty()), "{}: no required argument", spec.name);
        assert!(!spec.description.is_empty());
    }
}

#[test]
fn the_shell_runs_in_the_project_and_its_working_directory_persists() {
    let (w, mut tools) = world("shell");
    let first = tools.run("shell", &json!({"command": WHERE_THEN_INTO_SRC}));
    assert!(!first.is_error, "{}", first.output);
    assert_eq!(lf(&first.output).trim(), format!("{}\n{}", w.project.display(), w.project.join("src").display()));
    let second = tools.run("shell", &json!({"command": WHERE_THEN_FIRST_LINE}));
    assert_eq!(lf(&second.output).trim(), format!("{}\nalpha", w.project.join("src").display()), "the directory of the last call is kept");
}

#[test]
fn a_failing_command_is_an_error_result_with_its_exit_code_and_output() {
    let (_, mut tools) = world("fail");
    let r = tools.run("shell", &json!({"command": "echo before; exit 3"}));
    assert!(r.is_error);
    assert!(r.output.contains("before") && r.output.contains("exit code 3"), "{}", r.output);
}

#[test]
fn the_shell_is_confined_like_any_command() {
    let (w, mut tools) = world("confined");
    let r = tools.run("shell", &json!({"command": format!("echo x > {}/pwned", w.outside.display())}));
    assert!(!w.outside.join("pwned").exists(), "the shell wrote outside the project: {:?}", r.output);
    assert!(r.is_error, "a refused write is an error result: {:?}{}", r.output, said_why(&w));
    let r = tools.run("shell", &json!({"command": SAY_THE_TOKEN}));
    assert!(!r.output.contains("sk-test"), "the secret variable reached the command: {}", r.output);
    assert_eq!(r.stripped, vec![("API_TOKEN".to_string(), "sk-test-abcdef123456".to_string())], "the stripped values go back for the journal");
}

/// What a refused redirection did, seen without the shell tool's wrapper (said when the test fails).
#[cfg(unix)]
fn said_why(_: &World) -> String {
    String::new()
}

#[cfg(windows)]
fn said_why(w: &World) -> String {
    let home = w.project.parent().unwrap().join("home");
    let policy = Policy::new(&w.project, &home, Level::Project, Network::Isolated);
    let env = vec![("PATH".to_string(), path())];
    let t = w.outside.join("probe").display().to_string();
    let first = [format!("echo x > '{t}1'"), "\"status=$?\"".to_string(), "\"errors=$($global:Error.Count)\"".to_string(),
                 "foreach ($e in $global:Error) { \"error: $e\" }".to_string(),
                 "Get-PSDrive -PSProvider FileSystem | ForEach-Object { \"drive: $($_.Name)=$($_.Root)\" }".to_string(),
                 "\"location=$((Get-Location).Path)\"".to_string(), format!("'x' | Out-File -FilePath '{t}2'"), "\"outfile=$?\"".to_string(),
                 format!("try {{ 'x' | Out-File -FilePath '{t}3' -ErrorAction Stop; 'stop=ok' }} catch {{ \"caught: $_\" }}")].join("\n");
    let second = format!("try {{\necho x > '{t}4'\n\"in-try=$?\"\n}} finally {{\n'finally'\n}}");
    let runs: String = [first, second].iter().map(|script| match nibux_sandbox::run(script, &policy, &env, Duration::from_secs(60)) {
        Ok(out) => format!("\n--- exit {}: {:?}", out.exit, out.output),
        Err(e) => format!("\n--- {e}"),
    }).collect();
    let written: Vec<i32> = (1..5).filter(|i| w.outside.join(format!("probe{i}")).exists()).collect();
    format!("{runs}\nwritten: {written:?}")
}

#[test]
fn the_editor_views_creates_replaces_and_inserts() {
    let (w, mut tools) = world("edit");
    let view = tools.run("edit", &json!({"action": "view", "path": "src/lib.txt"}));
    assert_eq!(view.output, "1\talpha\n2\tbeta\n3\tgamma\n4\tbeta again\n");
    let created = tools.run("edit", &json!({"action": "create", "path": "src/new.txt", "text": "one\ntwo\n"}));
    assert!(!created.is_error, "{}", created.output);
    assert_eq!(fs::read_to_string(w.project.join("src/new.txt")).unwrap(), "one\ntwo\n");
    let replaced = tools.run("edit", &json!({"action": "replace", "path": "src/lib.txt", "old": "gamma", "new": "GAMMA\ndelta"}));
    assert!(!replaced.is_error, "{}", replaced.output);
    assert_eq!(fs::read_to_string(w.project.join("src/lib.txt")).unwrap(), "alpha\nbeta\nGAMMA\ndelta\nbeta again\n");
    let inserted = tools.run("edit", &json!({"action": "insert", "path": "src/new.txt", "after_line": 1, "text": "one and a half\n"}));
    assert!(!inserted.is_error, "{}", inserted.output);
    assert_eq!(fs::read_to_string(w.project.join("src/new.txt")).unwrap(), "one\none and a half\ntwo\n");
}

/// Windows files often end their lines with CR LF, and the model writes LF: in a file whose every line ends with CR LF,
/// `old`, `new` and an inserted text are read with CR LF, the file keeps its line endings, and `view` shows no CR. A
/// file of mixed endings is taken as it is.
#[test]
fn a_file_of_crlf_lines_is_edited_with_lf_text_and_keeps_its_line_endings() {
    let (w, mut tools) = world("crlf");
    let file = w.project.join("src/win.txt");
    fs::write(&file, "alpha\r\nbeta\r\ngamma\r\n").unwrap();
    let view = tools.run("edit", &json!({"action": "view", "path": "src/win.txt"}));
    assert_eq!(view.output, "1\talpha\n2\tbeta\n3\tgamma\n");
    let replaced = tools.run("edit", &json!({"action": "replace", "path": "src/win.txt", "old": "beta\ngamma", "new": "BETA\ndelta\ngamma"}));
    assert!(!replaced.is_error, "{}", replaced.output);
    assert_eq!(fs::read_to_string(&file).unwrap(), "alpha\r\nBETA\r\ndelta\r\ngamma\r\n");
    let inserted = tools.run("edit", &json!({"action": "insert", "path": "src/win.txt", "after_line": 1, "text": "one\ntwo\n"}));
    assert!(!inserted.is_error, "{}", inserted.output);
    assert_eq!(fs::read_to_string(&file).unwrap(), "alpha\r\none\r\ntwo\r\nBETA\r\ndelta\r\ngamma\r\n");
    fs::write(&file, "mixed\r\nlines\n").unwrap();
    let mixed = tools.run("edit", &json!({"action": "replace", "path": "src/win.txt", "old": "lines\n", "new": "rows\n"}));
    assert!(!mixed.is_error, "{}", mixed.output);
    assert_eq!(fs::read_to_string(&file).unwrap(), "mixed\r\nrows\n", "a file of mixed endings is taken as it is");
}

#[test]
fn a_replace_that_is_not_one_exact_place_is_refused_and_changes_nothing() {
    let (w, mut tools) = world("ambiguous");
    let before = fs::read_to_string(w.project.join("src/lib.txt")).unwrap();
    let twice = tools.run("edit", &json!({"action": "replace", "path": "src/lib.txt", "old": "beta", "new": "B"}));
    assert!(twice.is_error && twice.output.contains("2 places"), "{}", twice.output);
    let never = tools.run("edit", &json!({"action": "replace", "path": "src/lib.txt", "old": "omega", "new": "O"}));
    assert!(never.is_error && never.output.contains("not found"), "{}", never.output);
    assert_eq!(fs::read_to_string(w.project.join("src/lib.txt")).unwrap(), before);
}

#[test]
fn a_create_never_overwrites_an_existing_file() {
    let (w, mut tools) = world("overwrite");
    let r = tools.run("edit", &json!({"action": "create", "path": "src/lib.txt", "text": "gone\n"}));
    assert!(r.is_error && r.output.contains("exists"), "{}", r.output);
    assert!(fs::read_to_string(w.project.join("src/lib.txt")).unwrap().starts_with("alpha"));
}

#[test]
fn the_editor_is_confined_by_the_same_sandbox_as_the_shell() {
    let (w, mut tools) = world("editjail");
    let out = tools.run("edit", &json!({"action": "create", "path": format!("{}/pwned", w.outside.display()), "text": "x"}));
    assert!(out.is_error && !w.outside.join("pwned").exists(), "{}", out.output);
    let dotdot = tools.run("edit", &json!({"action": "create", "path": "../outside/pwned", "text": "x"}));
    assert!(dotdot.is_error && !w.outside.join("pwned").exists(), "{}", dotdot.output);
    let git = tools.run("edit", &json!({"action": "create", "path": ".git/hooks_pwned", "text": "x"}));
    assert!(git.is_error && !w.project.join(".git/hooks_pwned").exists(), "{}", git.output);
    let secret = tools.run("edit", &json!({"action": "view", "path": ".env"}));
    assert!(secret.is_error && !secret.output.contains("in-a-file"), "{}", secret.output);
}

#[test]
fn what_is_not_a_tool_or_not_its_arguments_is_refused_by_name() {
    let (_, mut tools) = world("refusals");
    let unknown = tools.run("teleport", &json!({}));
    assert!(unknown.is_error && unknown.output.contains("no tool named teleport") && unknown.output.contains("shell, edit"), "{}", unknown.output);
    let missing = tools.run("shell", &json!({}));
    assert!(missing.is_error && missing.output.contains("command"), "{}", missing.output);
    let action = tools.run("edit", &json!({"action": "erase", "path": "x"}));
    assert!(action.is_error && action.output.contains("view, create, replace, insert"), "{}", action.output);
    let wrong = tools.run("edit", &json!({"action": "insert", "path": "src/lib.txt", "after_line": 99, "text": "x"}));
    assert!(wrong.is_error && wrong.output.contains("4 lines"), "{}", wrong.output);
}

#[test]
fn a_long_output_is_cut_and_says_so() {
    let (_, mut tools) = world("long");
    let r = tools.run("shell", &json!({"command": LONG_OUTPUT}));
    assert!(r.output.len() < 40_000, "{}", r.output.len());
    assert!(r.output.contains("bytes of output cut"), "{}", &r.output[r.output.len() - 200..]);
}

/// The keywords the server's grammar engine accepts in a tool's schema (nbxgrammar's documented subset, with the
/// annotations it ignores): a tool whose schema uses another one cannot be FORCED by the server — the request is
/// refused by name (seen live 2026-11-11: "tools: unsupported: the keyword \"minimum\"").
const FORCEABLE: [&str; 13] = ["type", "properties", "required", "additionalProperties", "items", "minItems", "maxItems", "enum", "const",
                               "anyOf", "$ref", "$defs", "description"];

/// Review note M11-4: a command's output is kept within a bound (its head and its last words), and the shell's working
/// directory, said at the very end of a flood of output, still persists.
#[test]
fn after_a_flood_of_output_the_shells_working_directory_still_persists() {
    let (w, mut tools) = world("flood");
    let flood = tools.run("shell", &json!({"command": FLOOD_FROM_SRC}));
    assert!(!flood.is_error && flood.output.contains("bytes of output cut"), "{}", &flood.output[flood.output.len() - 200..]);
    let next = tools.run("shell", &json!({"command": WHERE}));
    assert_eq!(lf(&next.output).trim(), w.project.join("src").display().to_string(), "the directory of the flooding call is kept");
}

/// The editor reads a file whole and writes it back whole: a file larger than what nibux keeps of a command's output
/// is refused by name, never written back cut.
#[test]
fn a_file_larger_than_the_kept_output_is_refused_by_the_editor_and_left_whole() {
    let (w, mut tools) = world("bigfile");
    let big = w.project.join("big.txt");
    let text = format!("needle\n{}end\n", "x".repeat(nibux_sandbox::MOST_KEPT + 64 * 1024));     // past the head and the tail
    fs::write(&big, &text).unwrap();
    for arguments in [json!({"action": "replace", "path": "big.txt", "old": "needle", "new": "pin"}),
                      json!({"action": "insert", "path": "big.txt", "after_line": 0, "text": "top\n"}),
                      json!({"action": "view", "path": "big.txt"})] {
        let r = tools.run("edit", &arguments);
        assert!(r.is_error && r.output.contains("larger than"), "{arguments}: {}", &r.output[..r.output.len().min(300)]);
        assert!(fs::read_to_string(&big).unwrap() == text, "{arguments}: the file was changed");
    }
}

fn keywords(schema: &serde_json::Value, found: &mut Vec<String>) {
    match schema {
        serde_json::Value::Object(map) => {
            for (key, value) in map {
                found.push(key.clone());
                if key == "properties" || key == "$defs" {
                    for sub in value.as_object().into_iter().flatten() {
                        keywords(sub.1, found);          // property NAMES are not keywords
                    }
                } else {
                    keywords(value, found);
                }
            }
        }
        serde_json::Value::Array(items) => items.iter().for_each(|i| keywords(i, found)),
        _ => {}
    }
}

#[test]
fn every_tools_schema_can_be_forced_by_the_servers_grammar() {
    let (_, tools) = world("forceable");
    for spec in tools.specs() {
        let mut found = Vec::new();
        keywords(&spec.parameters, &mut found);
        found.retain(|k| !FORCEABLE.contains(&k.as_str()));
        assert!(found.is_empty(), "{}: its schema uses {found:?}, which the grammar engine refuses", spec.name);
        assert_eq!(spec.parameters["additionalProperties"], false, "{}", spec.name);
    }
}
