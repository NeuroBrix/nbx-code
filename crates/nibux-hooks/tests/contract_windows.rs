//! The contract of brick 17 (design page §28) on Windows, as `contract.rs` holds it on Unix: hooks run confined, by
//! moment and matcher, their exit codes read. A hook's command is a Windows PowerShell 5.1 script there (the sandbox's
//! shell, docs/sandbox.md): it reads its JSON with `[Console]::In.ReadToEnd()`, its variables are `$env:NAME`.
#![cfg(windows)]
use nibux_hooks::{parse, Answer, Hooks, Moment};
use nibux_sandbox::{Level, Network, Policy};
use serde_json::json;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// `path` as the file system names it, without the `\\?\` prefix `canonicalize` gives: as a command reads it.
fn real(path: &Path) -> PathBuf {
    let real = path.canonicalize().unwrap();
    let text = real.to_str().unwrap();
    PathBuf::from(text.strip_prefix(r"\\?\").unwrap_or(text))
}

fn world(name: &str) -> (PathBuf, PathBuf, PathBuf) {
    let root = std::env::temp_dir().join(format!("nibux-hooks-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let (project, home, outside) = (root.join("p"), root.join("home"), root.join("outside"));
    for d in [&project, &home, &outside] {
        fs::create_dir_all(d).unwrap();
    }
    (real(&project), real(&home), real(&outside))
}

fn system_root() -> String {
    std::env::var("SystemRoot").unwrap()
}

/// The PATH given to the hooks.
fn path() -> (String, String) {
    let root = system_root();
    ("PATH".to_string(), format!(r"{root}\System32;{root};{root}\System32\WindowsPowerShell\v1.0"))
}

/// This test's own plain PowerShell running `script` (the RED controls): no sandbox.
fn powershell() -> Command {
    let mut command = Command::new(format!(r"{}\System32\WindowsPowerShell\v1.0\powershell.exe", system_root()));
    command.args(["-NoLogo", "-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-Command"]).stdin(Stdio::null());
    command
}

fn hooks(project: &Path, home: &Path, text: &str, plugin_root: Option<&Path>) -> Hooks {
    let list = parse(text, "hooks.json", plugin_root).unwrap();
    let policy = Policy::new(project, home, Level::Project, Network::Isolated);
    Hooks::new(list, policy, vec![path()])
}

/// The hooks file holding `hooks` (moment -> its list), written as JSON: a PowerShell script is free to hold quotes.
fn file(hooks: serde_json::Value) -> String {
    json!({"hooks": hooks}).to_string()
}

#[test]
fn the_file_is_read_by_moment_and_a_wrong_one_is_refused_by_name() {
    let list = parse(r#"{"hooks": {"PreToolUse": [{"matcher": "shell", "command": "exit 0", "timeout": 5}],
                                   "UserPromptSubmit": [{"command": "exit 0"}]}}"#, "h.json", None).unwrap();
    assert_eq!(list.len(), 2);
    assert_eq!((list[0].moment, list[0].matcher.as_str(), list[0].timeout.as_secs()), (Moment::PreToolUse, "shell", 5));
    assert_eq!((list[1].moment, list[1].matcher.as_str(), list[1].timeout.as_secs()), (Moment::UserPromptSubmit, "*", 60));
    for (bad, said) in [("[]", "h.json"), (r#"{"hooks": {"Sometime": []}}"#, "Sometime"), (r#"{"hooks": {"PostToolUse": [{"matcher": "x"}]}}"#, "command")] {
        let why = parse(bad, "h.json", None).unwrap_err();
        assert!(why.contains(said), "{bad}: {why}");
    }
}

#[test]
fn a_pre_hook_that_exits_2_blocks_with_its_words_and_one_that_exits_0_lets_the_call_run() {
    let (p, h, _) = world("pre");
    let hk = hooks(&p, &h, &file(json!({"PreToolUse": [
        {"matcher": "shell", "command": "if ([Console]::In.ReadToEnd().Contains('rm -rf')) { 'no rm -rf here'; exit 2 } else { exit 0 }"},
        {"matcher": "shell", "command": "Set-Content second_ran second"}]})), None);
    assert_eq!(hk.pre_tool("shell", &json!({"command": "rm -rf build"})), Answer::Block("no rm -rf here".to_string()));
    assert!(!p.join("second_ran").exists(), "after a block, the later hooks do not run");
    assert_eq!(hk.pre_tool("shell", &json!({"command": "ls"})), Answer::Go(Vec::new()));
    assert!(p.join("second_ran").exists(), "both hooks ran when none blocked");
    assert_eq!(hk.pre_tool("read", &json!({"path": "x"})), Answer::Go(Vec::new()), "the matcher names the tool");
}

#[test]
fn a_post_hook_reads_the_call_on_its_input_and_its_output_is_appended() {
    let (p, h, _) = world("post");
    let hk = hooks(&p, &h, &file(json!({"PostToolUse": [{"matcher": "mcp__*", "command": "[Console]::In.ReadToEnd()"}]})), None);
    let lines = hk.post_tool("mcp__git__status", &json!({"short": true}), "clean");
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(lines[0].contains("\"tool\":\"mcp__git__status\"") && lines[0].contains("\"output\":\"clean\"") && lines[0].contains("PostToolUse"), "{}", lines[0]);
    assert!(hk.post_tool("shell", &json!({}), "x").is_empty(), "mcp__* does not match shell");
}

#[test]
fn a_hook_that_fails_or_outlives_its_time_is_said_and_blocks_nothing() {
    let (p, h, _) = world("fails");
    let hk = hooks(&p, &h, &file(json!({"PreToolUse": [{"command": "echo broken; exit 3"}, {"command": "Start-Sleep 5", "timeout": 1}]})), None);
    let Answer::Go(lines) = hk.pre_tool("shell", &json!({})) else { panic!("a failure must not block") };
    assert_eq!(lines.len(), 2, "{lines:?}");
    assert!(lines[0].contains("failed") && lines[0].contains("exit 3") && lines[0].contains("broken"), "{}", lines[0]);
    assert!(lines[1].contains("failed") && lines[1].contains("time limit of 1 s"), "{}", lines[1]);
}

#[test]
fn a_prompt_hook_adds_to_the_task_or_refuses_it() {
    let (p, h, _) = world("prompt");
    let hk = hooks(&p, &h, &file(json!({"UserPromptSubmit": [
        {"command": "if ([Console]::In.ReadToEnd().Contains('secret')) { 'no secrets in tasks'; exit 2 } else { 'Branch: main' }"}]})), None);
    let Answer::Go(lines) = hk.prompt("Fix the build") else { panic!("an ordinary task goes on") };
    assert!(lines.len() == 1 && lines[0].contains("Branch: main"), "{lines:?}");
    assert_eq!(hk.prompt("print the secret"), Answer::Block("no secrets in tasks".to_string()));
}

#[test]
fn a_plugins_hook_sees_its_folder_by_variable_and_in_its_command_line() {
    let (p, h, _) = world("pluginroot");
    let plugin = p.join(".nibux").join("plugins").join("kit");
    fs::create_dir_all(&plugin).unwrap();
    fs::write(plugin.join("note.txt"), "FROM THE PLUGIN\n").unwrap();
    let command = r#"Get-Content -LiteralPath '${NIBUX_PLUGIN_ROOT}\note.txt'; "root=$env:NIBUX_PLUGIN_ROOT project=$env:NIBUX_PROJECT_DIR""#;
    let hk = hooks(&p, &h, &file(json!({"PostToolUse": [{"command": command}]})), Some(&plugin));
    let lines = hk.post_tool("read", &json!({}), "");
    let said = lines.join("\n");
    assert!(said.contains("FROM THE PLUGIN") && said.contains(&format!("root={}", plugin.display())) && said.contains(&format!("project={}", p.display())), "{said}");
}

#[test]
fn a_hook_runs_confined_it_cannot_write_outside_the_project() {
    let (p, h, outside) = world("confined");
    // the write is the script's last statement: refused, the script exits 1 (failed), never 2 (the hooks' BLOCK code)
    let command = format!("Set-Content -LiteralPath '{}' -Value x", outside.join("pwned").display());
    let control = powershell().arg(&command).status().unwrap();
    assert!(control.success() && outside.join("pwned").exists(), "RED control: unconfined, the write succeeds");
    fs::remove_file(outside.join("pwned")).unwrap();
    let hk = hooks(&p, &h, &file(json!({"PostToolUse": [{"command": command}]})), None);
    let lines = hk.post_tool("shell", &json!({}), "");
    assert!(!outside.join("pwned").exists(), "the hook wrote outside the project: {lines:?}");
    assert!(lines.iter().any(|l| l.contains("failed")), "the refused write is said: {lines:?}");
}

#[test]
fn the_record_names_each_hook() {
    let (p, h, _) = world("record");
    let hk = hooks(&p, &h, r#"{"hooks": {"PreToolUse": [{"matcher": "shell", "command": "exit 0"}]}}"#, None);
    assert_eq!(hk.record(), json!([{"moment": "PreToolUse", "matcher": "shell", "command": "exit 0", "source": "hooks.json"}]));
}

#[test]
fn a_session_start_hook_says_lines_for_the_system_message_or_refuses_the_session() {
    let (p, h, _) = world("start");
    let said = hooks(&p, &h, &file(json!({"SessionStart": [{"command": "[Console]::In.ReadToEnd(); ''; 'Branch: main'"}]})), None);
    let Answer::Go(lines) = said.session_start() else { panic!("exit 0 goes on") };
    assert!(lines.len() == 1 && lines[0].contains("Branch: main") && lines[0].contains("\"event\":\"SessionStart\""), "{lines:?}");
    let refused = hooks(&p, &h, &file(json!({"SessionStart": [{"command": "echo 'not on Fridays'; exit 2"}]})), None);
    assert_eq!(refused.session_start(), Answer::Block("not on Fridays".to_string()));
}

#[test]
fn a_stop_hook_reads_the_answer_and_exit_2_says_the_task_is_not_finished() {
    let (p, h, _) = world("stop");
    let hk = hooks(&p, &h, &file(json!({"Stop": [
        {"command": "if ([Console]::In.ReadToEnd().Contains('tested')) { exit 0 } else { 'run the tests first'; exit 2 }"}]})), None);
    assert_eq!(hk.stop("Done, nothing else."), Answer::Block("run the tests first".to_string()));
    assert_eq!(hk.stop("Done and tested."), Answer::Go(Vec::new()), "exit 0: its output is not used");
    let failing = hooks(&p, &h, r#"{"hooks": {"Stop": [{"command": "exit 7"}]}}"#, None);
    let Answer::Go(lines) = failing.stop("x") else { panic!("a failure never blocks") };
    assert!(lines.len() == 1 && lines[0].contains("exit 7"), "{lines:?}");
}

/// The rule of 2026-11-30 (FAIL CLOSED), as in `contract.rs`: the project folder (the hook's working directory) is
/// gone, so the sandbox cannot start the hook.
#[test]
fn a_hook_that_cannot_start_blocks_where_exit_2_blocks_and_is_said_failed_elsewhere() {
    let (p, h, _) = world("nostart");
    let every = r#"{"hooks": {"PreToolUse": [{"command": "exit 0"}], "PostToolUse": [{"command": "exit 0"}],
                    "UserPromptSubmit": [{"command": "exit 0"}], "SessionStart": [{"command": "exit 0"}], "Stop": [{"command": "exit 0"}]}}"#;
    let hk = hooks(&p, &h, every, None);
    fs::remove_dir_all(&p).unwrap();
    let not_started = |a: Answer, moment: &str| match a {
        Answer::Block(why) => assert!(why.contains("could not start") && why.contains(moment), "{moment}: {why}"),
        other => panic!("{moment}: a hook that cannot start must block, got {other:?}"),
    };
    not_started(hk.pre_tool("shell", &json!({})), "PreToolUse");
    not_started(hk.prompt("a task"), "UserPromptSubmit");
    not_started(hk.stop("Done."), "Stop");
    let post = hk.post_tool("shell", &json!({}), "");
    assert!(post.len() == 1 && post[0].contains("PostToolUse") && post[0].contains("failed") && post[0].contains("could not start"), "{post:?}");
    match hk.session_start() {
        Answer::Go(lines) => assert!(lines.len() == 1 && lines[0].contains("SessionStart") && lines[0].contains("failed"), "{lines:?}"),
        other => panic!("SessionStart: a hook that cannot start is said failed, the session opens: {other:?}"),
    }
}

#[test]
fn a_hooks_long_output_is_cut_and_says_so() {
    let (p, h, _) = world("long");
    let hk = hooks(&p, &h, &file(json!({"PostToolUse": [{"command": "[Console]::Out.Write('x' * 100000)"}]})), None);
    let lines = hk.post_tool("shell", &json!({}), "");
    let said = lines.join("\n");
    assert!(said.len() < 31_000 && said.contains("cut"), "{} bytes", said.len());
}

#[test]
fn a_hooks_environment_is_scrubbed_like_a_commands() {
    let (p, h, _) = world("scrubbed");
    let mut env = vec![path(), ("SystemRoot".to_string(), system_root())];
    env.extend([("NIBUX_TEST_API_TOKEN", "s3cr3t-hook-value"), ("NIBUX_TEST_PLAIN", "plain-hook-value")].map(|(n, v)| (n.to_string(), v.to_string())));
    let listing = "Get-ChildItem env: | ForEach-Object { $_.Name + '=' + $_.Value }";
    let control = powershell().arg(listing).env_clear().envs(env.clone()).output().unwrap();
    assert!(String::from_utf8_lossy(&control.stdout).contains("s3cr3t-hook-value"), "RED control: unscrubbed, the listing shows the secret");
    let policy = Policy::new(&p, &h, Level::Project, Network::Isolated);
    let list = parse(&file(json!({"PostToolUse": [{"command": listing}]})), "hooks.json", None).unwrap();
    let said = Hooks::new(list, policy.clone(), env.clone()).post_tool("shell", &json!({}), "").join("\n");
    let command = nibux_sandbox::run(listing, &policy, &env, std::time::Duration::from_secs(60)).unwrap().output;
    for (who, out) in [("hook", &said), ("command", &command)] {
        assert!(out.contains("NIBUX_TEST_PLAIN=plain-hook-value"), "{who}: a plain variable reaches it: {out}");
        assert!(!out.contains("s3cr3t-hook-value") && !out.contains("NIBUX_TEST_API_TOKEN"), "{who}: the secret-named variable leaked: {out}");
    }
}
