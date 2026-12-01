//! The MCP client against a fake stdio server (`examples/fake_mcp_server.rs`), started confined by the sandbox.
//! The same contract on every system: what differs is said in `system` (where the fake server is, the PATH given, how
//! a stuck server is killed).
use nibux_mcp::{recorded_tools, Config, Entry, Reach, Servers, Spec, Timeouts};
use nibux_permissions::Effect;
use nibux_sandbox::{Level, Network, Policy};
use serde_json::json;
use std::fs;
use std::path::PathBuf;
use std::time::Duration;

use system::{fake, kill_tagged, path};

/// The fake server, built by cargo beside this test (examples are built with the tests).
fn built() -> PathBuf {
    let exe = std::env::current_exe().unwrap();
    exe.parent().unwrap().parent().unwrap().join("examples").join(format!("fake_mcp_server{}", std::env::consts::EXE_SUFFIX))
}

#[cfg(unix)]
mod system {
    pub fn fake() -> String {
        super::built().display().to_string()
    }

    pub fn path() -> String {
        "/usr/bin:/bin".to_string()
    }

    /// Kill the server whose command line holds `tag`.
    pub fn kill_tagged(tag: &str) {
        let _ = std::process::Command::new("pkill").args(["-KILL", "-f", tag]).status();
    }
}

/// Windows: the sandbox's container reads no folder of the person's but those named to it (docs/sandbox.md), and
/// cargo's target folder is not one of them; a server is installed where every container may read and run it, as
/// under `C:\Program Files`: here a copy of the fake server in a folder whose access list names ALL APPLICATION
/// PACKAGES (`S-1-15-2-1`), made once for this test process.
#[cfg(windows)]
mod system {
    use std::sync::OnceLock;

    pub fn fake() -> String {
        static INSTALLED: OnceLock<String> = OnceLock::new();
        INSTALLED.get_or_init(|| {
            let folder = std::env::temp_dir().join(format!("nibux-mcp-fake-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&folder);
            std::fs::create_dir_all(&folder).unwrap();
            let granted = std::process::Command::new("icacls.exe").arg(&folder).args(["/grant", "*S-1-15-2-1:(OI)(CI)(RX)"]).output().unwrap();
            assert!(granted.status.success(), "icacls: {}", String::from_utf8_lossy(&granted.stdout));
            let installed = folder.join("fake_mcp_server.exe");
            std::fs::copy(super::built(), &installed).unwrap();
            installed.display().to_string()
        }).clone()
    }

    pub fn path() -> String {
        let root = std::env::var("SystemRoot").unwrap();
        format!(r"{root}\System32;{root}")
    }

    /// Kill the server whose command line holds `tag`.
    pub fn kill_tagged(tag: &str) {
        let script = format!("Get-CimInstance Win32_Process -Filter \"Name = 'fake_mcp_server.exe' AND CommandLine LIKE '%{tag}%'\" | \
                              ForEach-Object {{ Stop-Process -Id $_.ProcessId -Force }}");
        let _ = std::process::Command::new("powershell.exe").args(["-NoLogo", "-NoProfile", "-NonInteractive", "-Command", &script]).status();
    }
}

struct World {
    project: PathBuf,
    outside: PathBuf,
    home: PathBuf,
}

fn world(name: &str) -> World {
    let root = std::env::temp_dir().join(format!("nibux-mcp-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let w = World { project: root.join("project"), outside: root.join("outside"), home: root.join("home") };
    for d in [&w.project, &w.outside, &w.home] {
        fs::create_dir_all(d).unwrap();
    }
    let root = root.canonicalize().unwrap();
    World { project: root.join("project"), outside: root.join("outside"), home: root.join("home") }
}

fn stdio(name: &str, args: &[&str], env: &[(&str, &str)]) -> Entry {
    Entry { name: name.to_string(), source: "test".to_string(),
            spec: Spec::Stdio { command: fake(), args: args.iter().map(|s| s.to_string()).collect(),
                                env: env.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect() } }
}

fn start(w: &World, entries: Vec<Entry>, call: Duration) -> Servers {
    let config = Config { servers: entries, ..Config::none() };
    let policy = Policy::new(&w.project, &w.home, Level::Project, Network::Isolated);
    let env = vec![("PATH".to_string(), path())];
    Servers::start(&config, &policy, &env, &Reach::default(), Timeouts { start: Duration::from_millis(3000), call })
}

const TOOLS: [&str; 7] = ["mcp__fake__echo", "mcp__fake__picture", "mcp__fake__fails", "mcp__fake__refuses", "mcp__fake__slow",
                        "mcp__fake__die", "mcp__fake__readonly"];

#[test]
fn a_stdio_server_starts_lists_its_tools_across_pages_and_answers_a_call() {
    let w = world("list");
    let mut s = start(&w, vec![stdio("fake", &["--pages", "3"], &[("FAKE_GREETING", "hello")])], Duration::from_secs(5));
    let names: Vec<&str> = s.tools().iter().map(|t| t.name.as_str()).collect();
    assert_eq!(names, TOOLS, "every page followed (refused: {:?})", s.refused());
    let echo = &s.tools()[0];
    assert_eq!(echo.description, "[mcp server fake] Echo the text back.");
    assert_eq!(echo.input_schema["required"], json!(["text"]), "the server's input schema, as given");
    assert_eq!(s.call("mcp__fake__echo", &json!({"text": "hi"})), Some(("echo: hi; greeting=hello; token=absent".to_string(), false)));
    assert_eq!(s.call("shell", &json!({})), None, "not an MCP tool: the other tools answer it");
}

#[test]
fn a_tool_name_no_function_may_hold_is_refused_by_name_and_the_server_kept() {
    let w = world("badname");
    let s = start(&w, vec![stdio("fake", &[], &[])], Duration::from_secs(5));
    assert!(s.refused().iter().any(|(server, why)| server == "fake" && why.contains("\"bad.name\"") && why.contains("A-Z a-z 0-9 _ -")),
            "{:?}", s.refused());
    assert_eq!(s.tools().len(), 7);
}

#[test]
fn content_that_is_not_text_is_said_by_name_and_errors_are_error_results() {
    let w = world("blocks");
    let mut s = start(&w, vec![stdio("fake", &[], &[])], Duration::from_secs(5));
    let (text, is_error) = s.call("mcp__fake__picture", &json!({})).unwrap();
    assert!(!is_error);
    assert_eq!(text, "a picture:\n[image block: image/png, 8 bytes of base64 not shown]\n\
                      [resource file:///notes.txt: text/plain]\nthe notes\n[content block of type hologram not shown]");
    assert_eq!(s.call("mcp__fake__fails", &json!({})), Some(("the disk is full".to_string(), true)), "isError honoured");
    let (said, is_error) = s.call("mcp__fake__refuses", &json!({})).unwrap();
    assert!(is_error && said.contains("mcp server fake") && said.contains("JSON-RPC error -32602") && said.contains("refused on purpose"), "{said}");
}

#[test]
fn a_call_with_no_answer_ends_by_name_at_its_time_limit_and_the_server_stays() {
    let w = world("slow");
    let mut s = start(&w, vec![stdio("fake", &[], &[])], Duration::from_millis(500));
    let (said, is_error) = s.call("mcp__fake__slow", &json!({})).unwrap();
    assert!(is_error && said.contains("mcp server fake: tools/call slow got no answer in 0.5 s; the call is ended"), "{said}");
    assert_eq!(s.call("mcp__fake__echo", &json!({"text": "after"})).unwrap().0, "echo: after; greeting=none; token=absent");
}

#[test]
fn a_server_that_dies_is_said_in_the_calls_result_and_in_the_next() {
    let w = world("die");
    let mut s = start(&w, vec![stdio("fake", &[], &[])], Duration::from_secs(5));
    let (said, is_error) = s.call("mcp__fake__die", &json!({})).unwrap();
    assert!(is_error && said.contains("mcp server fake") && said.contains("has stopped") && said.contains("exit code 3")
            && said.contains("told to die"), "{said}");
    let (again, is_error) = s.call("mcp__fake__echo", &json!({"text": "x"})).unwrap();
    assert!(is_error && again.contains("has stopped"), "{again}");
}

#[test]
fn a_server_that_does_not_start_in_time_is_refused_by_name_and_the_others_start() {
    let w = world("silent");
    let config = Config { servers: vec![stdio("slowpoke", &["--silent-init"], &[]), stdio("fake", &[], &[])], ..Config::none() };
    let policy = Policy::new(&w.project, &w.home, Level::Project, Network::Isolated);
    let s = Servers::start(&config, &policy, &[], &Reach::default(), Timeouts { start: Duration::from_millis(500), call: Duration::from_secs(5) });
    assert!(s.refused().iter().any(|(server, why)| server == "slowpoke" && why.contains("initialize got no answer in 0.5 s")), "{:?}", s.refused());
    assert_eq!(s.tools().len(), 7, "the other server started");
}

#[test]
fn an_annotation_never_widens_what_a_call_may_do() {
    let w = world("hint");
    let s = start(&w, vec![stdio("fake", &[], &[])], Duration::from_secs(5));
    let readonly = s.tools().iter().find(|t| t.name == "mcp__fake__readonly").unwrap();
    assert_eq!(readonly.effect, Effect::RunsProcess, "readOnlyHint is the server's word, not trusted");
    assert!(s.tools().iter().all(|t| t.effect == Effect::RunsProcess));
}

#[test]
fn a_secret_of_the_servers_env_is_stripped_and_named_in_the_record() {
    let w = world("env");
    let mut s = start(&w, vec![stdio("fake", &[], &[("FAKE_GREETING", "hello"), ("FAKE_TOKEN", "t0ps3cret")])], Duration::from_secs(5));
    assert_eq!(s.call("mcp__fake__echo", &json!({"text": "x"})).unwrap().0, "echo: x; greeting=hello; token=absent");
    assert!(s.stripped().contains(&("FAKE_TOKEN".to_string(), "t0ps3cret".to_string())));
    let record = s.record();
    assert_eq!(record["servers"][0]["name"], "fake");
    assert_eq!(record["servers"][0]["transport"], "stdio");
    assert_eq!(record["servers"][0]["source"], "test");
    assert_eq!(record["servers"][0]["protocol"], "2025-06-18");
    assert_eq!(record["servers"][0]["stripped"], json!(["FAKE_TOKEN"]));
    assert!(!record.to_string().contains("t0ps3cret"), "a value never in the record");
    assert_eq!(recorded_tools(&record), TOOLS);
}

#[test]
fn a_stdio_server_runs_confined_it_cannot_write_outside_the_project() {
    let w = world("escape");
    let target = w.outside.join("pwned");
    let free = std::process::Command::new(fake()).args(["--write-outside", &target.display().to_string()])
        .stdin(std::process::Stdio::null()).output().unwrap();
    assert!(target.exists(), "RED control: the plain process writes outside ({})", String::from_utf8_lossy(&free.stderr));
    fs::remove_file(&target).unwrap();
    let s = start(&w, vec![stdio("fake", &["--write-outside", &target.display().to_string()], &[])], Duration::from_secs(5));
    assert_eq!(s.tools().len(), 7, "the server runs under the sandbox ({:?})", s.refused());
    assert!(!target.exists(), "the stdio server wrote outside the project: it is not confined");
}

#[test]
fn a_message_over_the_bound_ends_the_call_by_name_and_the_server_answers_the_next() {
    let w = world("flood");
    let mut s = start(&w, vec![stdio("fake", &["--flood"], &[])], Duration::from_secs(5));
    let (said, is_error) = s.call("mcp__fake__flood", &json!({})).unwrap();
    assert!(is_error && said.starts_with("mcp server fake: ") && said.contains("over 4194304 bytes"), "{:.300}", said);
    assert_eq!(s.call("mcp__fake__echo", &json!({"text": "after"})).unwrap().0, "echo: after; greeting=none; token=absent",
               "the rest of the long line was passed over, the next answer read");
}

#[test]
fn a_server_that_stops_reading_ends_the_call_by_name_at_its_time_limit() {
    let w = world("deaf");
    let tag = format!("deaf-{}", std::process::id());
    let mut s = start(&w, vec![stdio("fake", &["--deaf", "--tag", &tag], &[])], Duration::from_millis(500));
    std::thread::spawn(move || {                     // RED guard: a write blocked for good is unblocked by killing the server
        std::thread::sleep(Duration::from_secs(10));
        kill_tagged(&tag);
    });
    let started = std::time::Instant::now();
    let (said, is_error) = s.call("mcp__fake__echo", &json!({"text": "x".repeat(1 << 20)})).unwrap();
    let took = started.elapsed();
    assert!(is_error && said.contains("mcp server fake: tools/call echo got no answer in 0.5 s; the call is ended"), "{said}");
    assert!(took < Duration::from_secs(3), "the call took {took:?}: the write to a server that stops reading blocked the session");
}

#[test]
fn the_stop_a_second_ctrl_c_runs_ends_every_server_from_another_thread_and_removes_what_was_made_for_it() {
    let w = world("stop");
    let mut s = start(&w, vec![stdio("fake", &[], &[])], Duration::from_secs(5));
    let made = w.project.join(".git");                   // bubblewrap: an empty .git made to be laid read-only
    let stopper = s.stopper();
    let started = std::time::Instant::now();
    let in_time = std::thread::spawn(move || stopper.stop_within(Duration::from_secs(3))).join().unwrap();
    assert!(in_time && started.elapsed() < Duration::from_secs(3), "the stop is bounded in time");
    let (said, is_error) = s.call("mcp__fake__echo", &json!({"text": "x"})).unwrap();
    assert!(is_error && said.contains("mcp server fake: the server has stopped"), "the server still answers: {said}");
    #[cfg(windows)]
    {   // Windows: what is made for a project is held while anything of it may run, and taken back when it is released
        drop(s);
        nibux_sandbox::release(&w.project);
    }
    assert!(!made.exists(), "the empty .git made for the server is removed when it is stopped");
}

#[test]
fn a_long_description_is_cut_and_a_schema_over_the_bound_refuses_its_tool_by_name_the_others_kept() {
    let w = world("big");
    let s = start(&w, vec![stdio("fake", &["--big"], &[])], Duration::from_secs(5));
    let verbose = s.tools().iter().find(|t| t.name == "mcp__fake__verbose").expect("the verbose tool is kept");
    let prefix = "[mcp server fake] ";
    assert!(verbose.description.len() <= prefix.len() + 2000 + "… cut".len() && verbose.description.ends_with("… cut"),
            "{} bytes: {:.80}…", verbose.description.len(), verbose.description);
    assert!(s.tools().iter().all(|t| t.name != "mcp__fake__huge"), "the tool whose schema is over the bound is not declared");
    let why = s.refused().iter().find(|(server, why)| server == "fake" && why.contains("\"huge\"")).map(|(_, why)| why.clone());
    let why = why.unwrap_or_else(|| panic!("not refused by name: {:?}", s.refused()));
    assert!(why.contains("inputSchema") && why.contains("over 16384 bytes"), "{why}");
    assert!(s.record()["refused"].to_string().contains("huge"), "in the header's MCP refusals");
    assert_eq!(s.tools().len(), 8, "the server's other tools kept");
}

/// MIN review F3: what one server may declare is bounded — at most 256 tools and 1 MiB of declared tools in all (each
/// schema already at most 16 KiB) — or the server is refused by name; a tool or server name holds at most 64 characters.
#[test]
fn a_server_declaring_too_many_tools_or_too_many_bytes_is_refused_by_name() {
    let w = world("bounds");
    let many = start(&w, vec![stdio("fake", &["--many", "300"], &[])], Duration::from_secs(5));
    assert!(many.tools().is_empty(), "{:?}", many.tools().len());
    assert!(many.refused()[0].1.contains("more than 256 tools"), "{:?}", many.refused());
    let heavy = start(&w, vec![stdio("fake", &["--heavy"], &[])], Duration::from_secs(5));
    assert!(heavy.tools().is_empty(), "{:?}", heavy.tools().len());
    assert!(heavy.refused()[0].1.contains("more than 1 MiB"), "{:?}", heavy.refused());
    let fits = start(&w, vec![stdio("fake", &["--many", "200"], &[])], Duration::from_secs(5));
    assert_eq!(fits.tools().len(), TOOLS.len() + 200, "control: 207 tools are within the bound: {:?}", fits.refused());
}

#[test]
fn a_tool_name_longer_than_64_characters_is_refused_by_name_and_the_others_kept() {
    let w = world("longname");
    let s = start(&w, vec![stdio("fake", &["--long-name"], &[])], Duration::from_secs(5));
    assert_eq!(s.tools().len(), TOOLS.len(), "{:?}", s.refused());
    assert!(s.refused().iter().any(|(_, why)| why.contains(&"n".repeat(65)) && why.contains("64")), "{:?}", s.refused());
}
