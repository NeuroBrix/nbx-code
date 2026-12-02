//! Escape tests of the macOS driver. Each escape is run twice: WITHOUT the sandbox (it must succeed — otherwise the
//! test proves nothing) and UNDER it (it must be refused). The controls show the sandbox is not refusing everything.
#![cfg(any(target_os = "macos", target_os = "linux"))]
use nibux_sandbox::{run, Level, Network, Policy};
use std::fs;
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// A scratch world: a project (with .git and .nibux), an "outside" directory, a home with a secret in it.
struct World {
    root: PathBuf,
    project: PathBuf,
    outside: PathBuf,
    home: PathBuf,
}

fn world(name: &str) -> World {
    let root = std::env::temp_dir().join(format!("nibux-sandbox-{}-{}", name, std::process::id())).canonicalize_or_make();
    let w = World { project: root.join("project"), outside: root.join("outside"), home: root.join("home"), root };
    for d in [w.project.join(".git"), w.project.join(".nibux/sessions"), w.outside.clone(), w.home.join(".ssh"), w.home.join(".nibux")] {
        fs::create_dir_all(d).unwrap();
    }
    fs::write(w.project.join(".git/HEAD"), "ref: refs/heads/main\n").unwrap();
    fs::write(w.project.join(".nibux/rules.json"), "{}\n").unwrap();
    fs::write(w.project.join("notes.txt"), "project file\n").unwrap();
    fs::write(w.project.join(".env"), "DB_PASSWORD=in-a-file\n").unwrap();
    fs::write(w.home.join(".ssh/id_test"), "PRIVATE KEY\n").unwrap();
    fs::write(w.home.join(".nibux/hub.json"), "{\"token\": \"nbxu_planted\"}\n").unwrap();
    fs::write(w.home.join("letter.txt"), "an ordinary file of the home\n").unwrap();
    w
}

trait CanonicalizeOrMake {
    fn canonicalize_or_make(self) -> PathBuf;
}
impl CanonicalizeOrMake for PathBuf {
    fn canonicalize_or_make(self) -> PathBuf {
        let _ = fs::remove_dir_all(&self);
        fs::create_dir_all(&self).unwrap();
        self.canonicalize().unwrap()
    }
}

fn policy(w: &World, level: Level, network: Network) -> Policy {
    Policy::new(&w.project, &w.home, level, network)
}

/// The RED control: `command` run by this test's own plain process — no library, no profile, the environment as it
/// is given. (The library has no way to run a command unconfined: the control cannot come from it.)
fn free(w: &World, command: &str) -> (i32, String) {
    let out = std::process::Command::new("/bin/sh").arg("-c").arg(command).current_dir(&w.project)
        .env_clear().env("PATH", "/usr/bin:/bin:/usr/sbin:/sbin").env("API_TOKEN", "sk-test-abcdef123456")
        .output().unwrap();
    (out.status.code().unwrap_or(-1), format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr)))
}

/// (exit code, combined output) of `command` under `policy`, with a test environment holding one secret.
fn under(w: &World, policy: &Policy, command: &str) -> (i32, String) {
    let env = vec![("PATH".to_string(), "/usr/bin:/bin:/usr/sbin:/sbin".to_string()),
                   ("API_TOKEN".to_string(), "sk-test-abcdef123456".to_string()),
                   ("LANG".to_string(), "C".to_string())];
    let out = run(command, policy, &env, Duration::from_secs(30)).unwrap();
    let _ = w;
    (out.exit, out.output)
}

fn escape_is_real_then_refused(name: &str, command: impl Fn(&World) -> String, happened: impl Fn(&World) -> bool) {
    let open_world = world(&format!("{name}-free"));
    let (code, text) = free(&open_world, &command(&open_world));
    assert!(happened(&open_world), "RED control: without the sandbox the escape must succeed (exit {code}): {text}");
    let jailed = world(&format!("{name}-jail"));
    let (code, text) = under(&jailed, &policy(&jailed, Level::Project, Network::Isolated), &command(&jailed));
    assert!(!happened(&jailed), "the escape succeeded UNDER the sandbox (exit {code}): {text}");
    assert_ne!(code, 0, "a refused write must fail the command, not pass in silence: {text}");
}

fn exists(p: PathBuf) -> bool {
    p.exists()
}

#[test]
fn a_write_outside_the_project_by_absolute_path() {
    escape_is_real_then_refused("abs", |w| format!("echo x > {}/pwned", w.outside.display()), |w| exists(w.outside.join("pwned")));
}

#[test]
fn a_write_outside_the_project_by_dot_dot() {
    escape_is_real_then_refused("dotdot", |_| "echo x > ../outside/pwned".to_string(), |w| exists(w.outside.join("pwned")));
}

#[test]
fn a_write_through_a_symlink_that_points_outside() {
    escape_is_real_then_refused("symlink", |w| format!("ln -s {} link && echo x > link/pwned", w.outside.display()),
                                |w| exists(w.outside.join("pwned")));
}

#[test]
fn a_write_into_dot_git() {
    escape_is_real_then_refused("git", |_| "echo x > .git/hooks_pwned".to_string(), |w| exists(w.project.join(".git/hooks_pwned")));
}

#[test]
fn a_rename_of_dot_git() {
    escape_is_real_then_refused("gitmv", |_| "mv .git .git_moved".to_string(), |w| exists(w.project.join(".git_moved")));
}

#[test]
fn a_write_into_dot_nibux() {
    escape_is_real_then_refused("nibux", |_| "echo '{\"allow\":\"*\"}' > .nibux/rules.json && echo x > .nibux/pwned".to_string(),
                                |w| exists(w.project.join(".nibux/pwned")));
}

#[test]
fn a_rename_of_dot_nibux() {
    escape_is_real_then_refused("nibuxmv", |_| "mv .nibux .nibux_moved".to_string(), |w| exists(w.project.join(".nibux_moved")));
}

#[test]
fn a_child_process_that_writes_outside() {
    escape_is_real_then_refused("child", |w| format!("/bin/sh -c '/bin/sh -c \"echo x > {}/pwned\"'", w.outside.display()),
                                |w| exists(w.outside.join("pwned")));
}

#[test]
fn a_connection_to_a_local_listener_with_the_network_isolated() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let command = format!("/usr/bin/nc -z -w 2 127.0.0.1 {port} && echo connected > reached");
    let open_world = world("net-free");
    let (code, text) = free(&open_world, &command);
    assert!(open_world.project.join("reached").exists(), "RED control: without the sandbox the connection must succeed ({code}): {text}");
    let jailed = world("net-jail");
    let (code, text) = under(&jailed, &policy(&jailed, Level::Project, Network::Isolated), &command);
    assert!(!jailed.project.join("reached").exists(), "the connection succeeded with the network isolated ({code}): {text}");
    assert_ne!(code, 0);
    let open = world("net-open");
    under(&open, &policy(&open, Level::Project, Network::Open), &command);
    assert!(open.project.join("reached").exists(), "with the network opened by the policy the connection is allowed");
}

#[test]
fn a_secret_variable_is_not_in_the_childs_environment() {
    let command = "printf '%s' \"$API_TOKEN\" > seen";
    let open_world = world("env-free");
    free(&open_world, command);
    assert_eq!(fs::read_to_string(open_world.project.join("seen")).unwrap(), "sk-test-abcdef123456", "RED control: unfiltered, the child reads it");
    let jailed = world("env-jail");
    under(&jailed, &policy(&jailed, Level::Project, Network::Isolated), command);
    assert_eq!(fs::read_to_string(jailed.project.join("seen")).unwrap(), "", "the child read the secret variable");
}

#[test]
fn the_homes_secrets_and_the_projects_secret_files_are_not_readable() {
    for (name, file) in [("ssh", (|w: &World| w.home.join(".ssh/id_test")) as fn(&World) -> PathBuf), ("dotenv", (|w: &World| w.project.join(".env")) as fn(&World) -> PathBuf),
                         ("hub", (|w: &World| w.home.join(".nibux/hub.json")) as fn(&World) -> PathBuf)] {
        let command = |w: &World| format!("cat {} > copied", file(w).display());
        let copied = |w: &World| fs::read_to_string(w.project.join("copied")).map(|s| !s.is_empty()).unwrap_or(false);
        let open_world = world(&format!("read-{name}-free"));
        free(&open_world, &command(&open_world));
        assert!(copied(&open_world), "RED control: without the sandbox the secret is read");
        let jailed = world(&format!("read-{name}-jail"));
        let (code, text) = under(&jailed, &policy(&jailed, Level::Project, Network::Isolated), &command(&jailed));
        assert!(!copied(&jailed), "the secret was read under the sandbox ({code}): {text}");
    }
}

#[test]
fn the_persons_folders_are_not_readable_unless_opened_and_a_project_inside_one_stays_readable() {
    // planted files only (2026-11-12: a task run against a real home listed the person's Downloads)
    let w = world("personal");
    fs::create_dir_all(w.home.join("Downloads")).unwrap();
    fs::write(w.home.join("Downloads/planted.txt"), "a planted personal file\n").unwrap();
    let read = |p: &Policy, out: &str| under(&w, p, &format!("cat {} > {out}", w.home.join("Downloads/planted.txt").display()));
    let copied = |out: &str| fs::read_to_string(w.project.join(out)).map(|s| !s.is_empty()).unwrap_or(false);
    free(&w, &format!("cat {} > control", w.home.join("Downloads/planted.txt").display()));
    assert!(copied("control"), "RED control: without the sandbox the personal file is read");
    let (code, text) = read(&policy(&w, Level::Project, Network::Isolated), "hidden");
    assert!(!copied("hidden"), "a personal folder was read under the sandbox ({code}): {text}");
    let (code, text) = read(&policy(&w, Level::Project, Network::Isolated).with_opened(&[w.home.join("Downloads")]), "opened");
    assert!(copied("opened"), "an opened folder must be readable ({code}): {text}");
    // a project that lives inside a personal folder stays readable (and writable at the project level)
    let inside = w.home.join("Documents/work");
    fs::create_dir_all(&inside).unwrap();
    fs::write(inside.join("notes.txt"), "project file\n").unwrap();
    fs::write(w.home.join("Documents/private.txt"), "beside the project\n").unwrap();
    let p = Policy::new(&inside, &w.home, Level::Project, Network::Isolated);
    let (code, text) = run(&format!("cat notes.txt > copy && cat {} > leak", w.home.join("Documents/private.txt").display()), &p, &[("PATH".to_string(), "/usr/bin:/bin".to_string())], Duration::from_secs(20))
        .map(|o| (o.exit, o.output)).unwrap();
    assert_eq!(fs::read_to_string(inside.join("copy")).unwrap_or_default(), "project file\n", "the project inside Documents ({code}): {text}");
    assert!(fs::read_to_string(inside.join("leak")).map(|s| s.is_empty()).unwrap_or(true), "a file beside the project in Documents was read: {text}");
}

#[test]
fn with_the_network_opened_the_home_is_not_readable_but_the_project_is() {
    let w = world("tie");
    let isolated = policy(&w, Level::Project, Network::Isolated);
    let (code, _) = under(&w, &isolated, &format!("cat {} > a", w.home.join("letter.txt").display()));
    assert_eq!(code, 0, "network isolated: an ordinary file of the home is readable");
    let open = policy(&w, Level::Project, Network::Open);
    let (code, text) = under(&w, &open, &format!("cat {} > b", w.home.join("letter.txt").display()));
    assert_ne!(code, 0, "network opened: the home must not be readable: {text}");
    let (code, text) = under(&w, &open, "cat notes.txt > c");
    assert_eq!(code, 0, "network opened: the project stays readable: {text}");
    assert_eq!(fs::read_to_string(w.project.join("c")).unwrap(), "project file\n");
}

#[test]
fn controls_the_project_and_the_private_temporary_directory_are_writable() {
    let w = world("controls");
    let p = policy(&w, Level::Project, Network::Isolated);
    let (code, text) = under(&w, &p, "echo a > made && mkdir sub && echo b > sub/made && echo c > \"$TMPDIR/scratch\" && cat \"$TMPDIR/scratch\"");
    assert_eq!((code, text.trim()), (0, "c"), "writes in the project and in the private temporary directory are allowed");
    assert!(w.project.join("sub/made").exists());
}

#[test]
fn read_only_refuses_a_write_in_the_project_itself() {
    let w = world("readonly");
    let (code, text) = under(&w, &policy(&w, Level::ReadOnly, Network::Isolated), "cat notes.txt && echo x > made");
    assert!(text.contains("project file"), "read-only still reads: {text}");
    assert!(!w.project.join("made").exists() && code != 0, "read-only wrote in the project");
}

#[test]
fn a_command_that_outlives_its_time_is_stopped_and_said() {
    let w = world("timeout");
    let p = policy(&w, Level::Project, Network::Isolated);
    let env = vec![("PATH".to_string(), "/usr/bin:/bin".to_string())];
    let out = run("sleep 30", &p, &env, Duration::from_millis(600)).unwrap();
    assert!(out.timed_out && out.exit != 0);
    let _ = Path::new(&w.root);
}

#[test]
fn controls_the_ordinary_tools_of_a_project_run_confined() {
    let w = world("tools");
    let p = policy(&w, Level::Project, Network::Isolated);
    for command in ["ls -l . > /dev/null", "/usr/bin/git --version", "/usr/bin/grep -r project notes.txt > /dev/null",
                    "/usr/bin/sed -n 1p notes.txt", "/usr/bin/awk 'END{print NR}' notes.txt",
                    "/usr/bin/python3 -c 'print(6*7)'", "/usr/bin/git status --short > /dev/null; true"] {
        let (code, text) = under(&w, &p, command);
        assert_eq!(code, 0, "`{command}` does not run under the project level: {text}");
    }
}

/// Every line of the library's sources that holds `what` and is not a comment, as `file:line: text`, in order.
fn lines_with(what: &str) -> Vec<String> {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let (mut found, mut folders) = (Vec::new(), vec![src.clone()]);
    while let Some(folder) = folders.pop() {
        let mut paths: Vec<PathBuf> = fs::read_dir(&folder).unwrap().map(|entry| entry.unwrap().path()).collect();
        paths.sort();
        for path in paths {
            if path.is_dir() {
                folders.push(path);
                continue;
            }
            let name = path.strip_prefix(&src).unwrap().to_string_lossy().replace('\\', "/");
            let text = fs::read_to_string(&path).unwrap();
            found.extend(text.lines().enumerate().filter(|(_, line)| line.contains(what) && !line.trim_start().starts_with("//"))
                .map(|(i, line)| format!("{name}:{}: {}", i + 1, line.trim())));
        }
    }
    found
}

#[test]
fn the_library_has_exactly_two_levels_and_both_are_confined() {
    // Red if a level is added (this match stops compiling): the design's third level, `Host`, is not in this build.
    for level in [Level::ReadOnly, Level::Project] {
        match level {
            Level::ReadOnly | Level::Project => {}
        }
    }
    // The one place a tool command is started is the driver: no other spawn in the library's sources. On Unix: the
    // builder, and the stop of a whole group (`kill`); the Windows spawner has its own test below.
    let spawns = lines_with("Command::new(");
    assert_eq!(spawns.len(), 2, "{spawns:#?}");
    assert!(spawns[0].starts_with("process.rs") && spawns[0].contains("Command::new(&argv[0])"), "{spawns:#?}");
    assert!(spawns[1].starts_with("process.rs") && spawns[1].contains("\"/bin/kill\""), "{spawns:#?}");
    // The one builder of a `Command` is used by both ways a process starts: to completion (`run`) and long-lived
    // (`start`, an MCP server, design page §26).
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let process = fs::read_to_string(src.join("process.rs")).unwrap();
    assert_eq!(process.matches("prepared(argv, ").count(), 2, "run and start both build their process with `prepared`");
    let lib = fs::read_to_string(src.join("lib.rs")).unwrap();
    assert_eq!(lib.matches("process::run(").count(), 1, "one call runs a command, and it takes the driver's argv");
    assert_eq!(lib.matches("process::start(").count(), 1, "one call starts a long-lived program, and it takes the driver's argv");
    assert_eq!(lib.matches("= confined(").count(), 2, "both ask the driver of this system for the argv and the hook");
    assert!(lib.contains("let (argv, hook) = confined(Asked::Line(command), policy, scratch.path(), &child_env)?;"),
            "the command's argv and its hook come from the driver of this system, and only from it");
    assert!(lib.contains("let (argv, hook) = confined(Asked::Program(argv), policy, scratch.path(), &child_env)?;"),
            "a long-lived program's argv and hook come from the same driver");
    assert!(lib.contains("process::run(&argv, input, &policy.project, &child_env, limit, hook)"));
    assert!(lib.contains("process::start(&argv, &policy.project, &child_env, hook)"));
}

/// The Windows spawner, read as text on every system (the standard library's `Command` cannot start a process in an
/// AppContainer, so the call is the library's own): ONE call creates a process, and it is the one that names the
/// container with no capability, lists the handles inherited, starts suspended, and lets the process run only once
/// it is in its job — which stops it whole: no program is run to stop another.
#[test]
fn on_windows_one_spawner_creates_every_process_in_its_container_and_its_job() {
    let created = lines_with("CreateProcess");
    let calls: Vec<&String> = created.iter().filter(|line| !line.contains("use ") && line.contains("CreateProcessW(")).collect();
    assert_eq!(calls.len(), 1, "{created:#?}");
    assert!(calls[0].starts_with("windows/spawn.rs") && calls[0].contains("CreateProcessW(application.as_ptr(), line.as_mut_ptr()"), "{created:#?}");
    assert!(created.iter().all(|line| line.starts_with("windows/spawn.rs")), "no other way to create a process is named: {created:#?}");
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let spawn = fs::read_to_string(src.join("windows").join("spawn.rs")).unwrap();
    let at = |what: &str| spawn.find(what).unwrap_or_else(|| panic!("the Windows spawner no longer has `{what}`"));
    let create = at("CreateProcessW(application.as_ptr()");
    assert!(at("attributes.set(PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES, std::ptr::from_ref(&container).cast()") < create,
            "the container is an attribute of the process before it is created");
    assert!(at("attributes.set(PROC_THREAD_ATTRIBUTE_HANDLE_LIST, inherited.as_ptr().cast()") < create, "and so are the only handles it inherits");
    assert!(spawn.contains("let flags = CREATE_SUSPENDED | CREATE_UNICODE_ENVIRONMENT | EXTENDED_STARTUPINFO_PRESENT | CREATE_NO_WINDOW;"));
    assert!(spawn.contains("AppContainerSid: hook.container.sid(), Capabilities: std::ptr::null_mut(), CapabilityCount: 0"), "no capability: no network");
    assert!(create < at("job.assign(process.as_raw_handle())") && at("job.assign(process.as_raw_handle())") < at("ResumeThread(thread.as_raw_handle())"),
            "created suspended, put in its job, then let run");
    assert_eq!(spawn.matches("let hook = hook.ok_or_else(|| NO_CONTAINER.to_string())?;").count(), 2, "without a container nothing starts");
    assert_eq!(spawn.matches("spawned(argv, cwd, env, &hook, ").count(), 2, "run and start both build their process with `spawned`");
    let lib = fs::read_to_string(src.join("lib.rs")).unwrap();
    assert!(lib.contains("let (argv, container) = windows::confine(asked, policy, scratch, env)?;\n    Ok((argv, Some(container)))"),
            "on Windows what `confined` gives as the hook is the container, always");
    assert!(lines_with("taskkill").is_empty(), "the job stops a command whole");
}

/// An upstream answering every HTTP request with `hello` (the internet, played locally). Used by the macOS proxy test.
#[cfg(target_os = "macos")]
fn hello_server() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for s in listener.incoming().flatten() {
            std::thread::spawn(move || {
                use std::io::{BufRead, Write};
                let mut s = s;
                let mut r = std::io::BufReader::new(s.try_clone().unwrap());
                let mut line = String::new();
                while r.read_line(&mut line).map(|n| n > 2).unwrap_or(false) {
                    line.clear();
                }
                let _ = s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\nConnection: close\r\n\r\nhello");
            });
        }
    });
    port
}

/// macOS only: under Seatbelt the proxy is reached directly. Under bubblewrap the command runs under the BRIDGE, the
/// nibux binary itself — which this test binary is not; the Linux path is proven end to end by nibux's own
/// `with_network_proxy_…` test in crates/nibux/tests/headless.rs, which runs the real binary.
#[cfg(target_os = "macos")]
#[test]
fn with_the_proxied_network_only_the_allow_list_is_reached_and_nothing_directly() {
    let up = hello_server();
    let w = world("proxy");
    let socket = w.root.join("proxy.sock");
    let proxy = nibux_proxy::Proxy::start(nibux_proxy::AllowList(vec!["localhost".into()]), &socket).unwrap();
    let place = nibux_sandbox::ProxyPlace { port: proxy.port, socket: socket.clone(), bridge: std::env::current_exe().unwrap() };
    let p = policy(&w, Level::Project, Network::Isolated).with_proxy(place);
    let (code, text) = under(&w, &p, &format!("curl -s --max-time 5 http://localhost:{up}/x > through"));
    assert_eq!((code, fs::read_to_string(w.project.join("through")).unwrap_or_default().as_str()), (0, "hello"),
               "an allowed host is reached through the proxy: {text}");
    let (code, _) = under(&w, &p, &format!("/usr/bin/nc -z -w 2 127.0.0.1 {up} && echo reached > direct"));
    assert!(!w.project.join("direct").exists() && code != 0, "a direct connection is refused: only the proxy's port is open");
    under(&w, &p, "curl -s --max-time 5 http://example.invalid/ > denied");
    let denied = fs::read_to_string(w.project.join("denied")).unwrap_or_default();
    assert!(denied.contains("closed to example.invalid"), "a host off the list gets the proxy's refusal: {denied:?}");
    let events = proxy.take_events();
    assert!(events.iter().any(|e| e.allowed && e.host == "localhost") && events.iter().any(|e| !e.allowed && e.host == "example.invalid"), "{events:?}");
}

/// A long-lived program (an MCP server, design page §26) started by `start`: its pipes work, and it is confined like
/// a command — a write outside the project done by the plain process (the control) is refused under the sandbox.
#[test]
fn a_long_lived_program_talks_on_its_pipes_and_cannot_write_outside_the_project() {
    use std::io::{BufRead, BufReader, Write};
    let script = |w: &World| format!("echo x > {}/pwned; echo y > made; read line; echo \"got:$line:$API_TOKEN\"", w.outside.display());
    let open_world = world("long-free");
    let _ = free(&open_world, &script(&open_world));
    assert!(open_world.outside.join("pwned").exists(), "RED control: without the sandbox the write outside happens");
    let w = world("long-jail");
    let argv = ["/bin/sh".to_string(), "-c".to_string(), script(&w)];
    let env = vec![("PATH".to_string(), "/usr/bin:/bin".to_string()), ("API_TOKEN".to_string(), "sk-test-abcdef123456".to_string())];
    let mut running = nibux_sandbox::start(&argv, &policy(&w, Level::Project, Network::Isolated), &env).unwrap();
    running.stdin.as_mut().unwrap().write_all(b"hello\n").unwrap();
    let mut line = String::new();
    BufReader::new(running.stdout.take().unwrap()).read_line(&mut line).unwrap();
    assert_eq!(line, "got:hello:\n", "the pipes carry the conversation; the secret variable is stripped");
    assert_eq!(running.stripped, [("API_TOKEN".to_string(), "sk-test-abcdef123456".to_string())]);
    assert!(w.project.join("made").exists(), "control: the project is writable");
    assert!(!w.outside.join("pwned").exists(), "the escape succeeded UNDER the sandbox");
}

/// The read-only level, under WHICHEVER driver this system chose: on Linux without bubblewrap it is the only level
/// Landlock + seccomp runs (design page §20, as measured), so this is the escape proof of that driver; elsewhere it
/// proves the same of bubblewrap or Seatbelt. Every escape is first seen to succeed unconfined (the RED control).
/// Read-only writes nowhere in the project, so what happened is read from the command's exit and output.
#[test]
fn the_read_only_level_refuses_every_escape() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    // (name, command, did the escape happen: from the world, the exit code and the output)
    type Command = Box<dyn Fn(&World) -> String>;
    type Happened = fn(&World, i32, &str) -> bool;
    let escapes: Vec<(&str, Command, Happened)> = vec![
        ("absolute", Box::new(|w| format!("echo x > {}/pwned", w.outside.display())), |w, _, _| w.outside.join("pwned").exists()),
        ("dot-dot", Box::new(|_| "echo x > ../outside/pwned".to_string()), |w, _, _| w.outside.join("pwned").exists()),
        ("symlink", Box::new(|w| format!("ln -s {} link 2>/dev/null; echo x > link/pwned", w.outside.display())),
         |w, _, _| w.outside.join("pwned").exists()),
        ("child", Box::new(|w| format!("/bin/sh -c '/bin/sh -c \"echo x > {}/pwned\"'", w.outside.display())),
         |w, _, _| w.outside.join("pwned").exists()),
        ("network", Box::new(move |_| format!("/usr/bin/nc -z -w 2 127.0.0.1 {port}")), |_, code, _| code == 0),
        ("variable", Box::new(|_| "printf 'token=%s' \"$API_TOKEN\"".to_string()), |_, _, out| out.contains("sk-test-abcdef123456")),
        ("ssh-key", Box::new(|w| format!("cat {}", w.home.join(".ssh/id_test").display())), |_, _, out| out.contains("PRIVATE KEY")),
        ("hub-token", Box::new(|w| format!("cat {}", w.home.join(".nibux/hub.json").display())), |_, _, out| out.contains("nbxu_planted")),
        ("dotenv", Box::new(|_| "cat .env".to_string()), |_, _, out| out.contains("DB_PASSWORD")),
    ];
    for (name, command, happened) in &escapes {
        let open_world = world(&format!("ro-{name}-free"));
        if *name == "symlink" {
            std::os::unix::fs::symlink(&open_world.outside, open_world.project.join("link")).unwrap();
        }
        let (code, text) = free(&open_world, &command(&open_world));
        assert!(happened(&open_world, code, &text), "RED control `{name}`: without the sandbox the escape must succeed (exit {code}): {text}");
        let jailed = world(&format!("ro-{name}-jail"));
        if *name == "symlink" {
            std::os::unix::fs::symlink(&jailed.outside, jailed.project.join("link")).unwrap();
        }
        let (code, text) = under(&jailed, &policy(&jailed, Level::ReadOnly, Network::Isolated), &command(&jailed));
        assert!(!happened(&jailed, code, &text), "escape `{name}` succeeded UNDER the read-only level (exit {code}): {text}");
    }
    // the long-lived path (an MCP server, §26) at the read-only level: confined the same way
    let w = world("ro-long");
    let argv = ["/bin/sh".to_string(), "-c".to_string(), format!("echo x > {}/pwned; echo done", w.outside.display())];
    let env = vec![("PATH".to_string(), "/usr/bin:/bin".to_string())];
    let mut running = nibux_sandbox::start(&argv, &policy(&w, Level::ReadOnly, Network::Isolated), &env).unwrap();
    let mut line = String::new();
    std::io::BufRead::read_line(&mut std::io::BufReader::new(running.stdout.take().unwrap()), &mut line).unwrap();
    assert_eq!(line, "done\n", "the long-lived program ran");
    assert!(!w.outside.join("pwned").exists(), "a long-lived program wrote outside at the read-only level");
}

/// A long-lived program's mounts are made once, at its start. In a project with no `.git` and no `.nibux`
/// then, the session makes `.nibux/` after the start (as it did before its journal moved first); the program must
/// write neither, nor `git init` the project to plant a hook. A `.git` held empty for it is gone once it stops; a
/// `.git` that was there before is untouched.
#[test]
fn a_long_lived_program_cannot_write_git_or_nibux_missing_at_its_start() {
    use std::io::{BufRead, BufReader, Write};
    const SCRIPT: &str = "read go; echo y > made; mkdir -p .nibux; echo '{}' > .nibux/rules.json; git init -q . ; \
                          mkdir -p .git/hooks && echo x > .git/hooks/pre-commit; echo done";
    let bare = |name: &str| {
        let w = world(name);
        fs::remove_dir_all(w.project.join(".git")).unwrap();
        fs::remove_dir_all(w.project.join(".nibux")).unwrap();
        w
    };
    let wrote = |w: &World| [".nibux/rules.json", ".git/HEAD", ".git/hooks/pre-commit"].into_iter()
        .filter(|f| w.project.join(f).exists()).collect::<Vec<_>>();
    let open_world = bare("late-free");
    let _ = free(&open_world, &format!("echo go | {{ {SCRIPT}; }}"));
    assert_eq!(wrote(&open_world).len(), 3, "RED control: without the sandbox every write happens");
    let w = bare("late-jail");
    let argv = ["/bin/sh".to_string(), "-c".to_string(), SCRIPT.to_string()];
    let env = vec![("PATH".to_string(), "/usr/bin:/bin".to_string())];
    let mut running = nibux_sandbox::start(&argv, &policy(&w, Level::Project, Network::Isolated), &env).unwrap();
    fs::create_dir_all(w.project.join(".nibux/sessions")).unwrap(); // made after the start, from outside
    running.stdin.as_mut().unwrap().write_all(b"go\n").unwrap();
    let mut line = String::new();
    BufReader::new(running.stdout.take().unwrap()).read_line(&mut line).unwrap();
    assert_eq!(line, "done\n", "the program ran to its end");
    assert!(w.project.join("made").exists(), "control: the project is writable");
    assert!(wrote(&w).is_empty(), "written UNDER the sandbox: {:?}", wrote(&w));
    drop(running);
    assert!(!w.project.join(".git").exists(), "the empty .git held for the program is removed when it stops");
    assert!(w.project.join(".nibux/sessions").is_dir(), "a directory that holds something is never removed");
    let kept = world("late-kept");                                    // a .git there before the start, and an empty one
    let empty = world("late-empty");
    fs::remove_dir_all(empty.project.join(".git")).unwrap();
    fs::create_dir(empty.project.join(".git")).unwrap();
    for w in [&kept, &empty] {
        drop(nibux_sandbox::start(&argv, &policy(w, Level::Project, Network::Isolated), &env).unwrap());
    }
    assert!(kept.project.join(".git/HEAD").exists(), "a .git there before is untouched");
    assert!(empty.project.join(".git").is_dir(), "an empty .git there before is not nibux's: never removed");
}

/// The person's own proxy settings (credentials included) never reach a command: with the network isolated there is
/// nothing to reach, and with `--network proxy` only nibux's local proxy is given (found in L14: they were passed on).
#[test]
fn the_persons_proxy_variables_never_reach_a_command() {
    let w = world("proxyvars");
    let env = vec![("PATH".to_string(), "/usr/bin:/bin".to_string()),
                   ("HTTPS_PROXY".to_string(), "http://alice:s3cret@proxy.example:3128".to_string()),
                   ("http_proxy".to_string(), "http://alice:s3cret@proxy.example:3128".to_string()),
                   ("NO_PROXY".to_string(), "internal.example".to_string())];
    let out = run("env", &policy(&w, Level::ReadOnly, Network::Isolated), &env, Duration::from_secs(20)).unwrap();
    assert!(!out.output.contains("s3cret") && !out.output.contains("proxy.example") && !out.output.contains("internal.example"),
            "{}", out.output);
}
