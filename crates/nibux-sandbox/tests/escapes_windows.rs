//! Escape tests of the Windows driver (an AppContainer and a Job Object). As in `escapes.rs`, each escape is run
//! twice: WITHOUT the sandbox, by this test's own plain PowerShell (it must succeed - otherwise the test proves
//! nothing) and UNDER it (it must be refused). Under the sandbox every script first shows that its commands run
//! there (`RAN`): a script whose commands are not even found refuses nothing.
#![cfg(windows)]
use nibux_sandbox::{access_container, access_entries, access_list, release, run, run_with_input, start, Level, Network, Policy, ProxyPlace};
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, ToSocketAddrs};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

const TOKEN: &str = "sk-test-abcdef123456";

/// Put before every script run under the sandbox: a file of the project is read, and one is written and read back
/// in the private temporary directory. Its two lines in the output (`RAN_SAID`) are the control that the commands
/// of the script do run in the container.
const RAN: &str = "Get-Content notes.txt; Set-Content \"$env:TEMP\\ran\" 'written-and-read'; Get-Content \"$env:TEMP\\ran\"\n";
const RAN_SAID: [&str; 2] = ["project file", "written-and-read"];

/// A scratch world: a project (with .git and .nibux), an "outside" directory, a home with a secret in it.
struct World {
    root: PathBuf,
    project: PathBuf,
    outside: PathBuf,
    home: PathBuf,
}

/// `path` as the file system names it, without the `\\?\` prefix (PowerShell's commands do not take it everywhere).
fn named(path: &Path) -> PathBuf {
    let real = path.canonicalize().unwrap();
    let text = real.to_str().unwrap();
    PathBuf::from(text.strip_prefix(r"\\?\").unwrap_or(text))
}

fn world(name: &str) -> World {
    let root = std::env::temp_dir().join(format!("nibux-sandbox-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).unwrap();
    let root = named(&root);
    let w = World { project: root.join("project"), outside: root.join("outside"), home: root.join("home"), root };
    for d in [w.project.join(".git"), w.project.join(".nibux").join("sessions"), w.project.join("sub"), w.outside.clone(), w.home.join(".ssh"),
              w.home.join(".nibux")] {
        fs::create_dir_all(d).unwrap();
    }
    fs::write(w.project.join(".git").join("HEAD"), "ref: refs/heads/main\n").unwrap();
    fs::write(w.project.join(".nibux").join("rules.json"), "{}\n").unwrap();
    fs::write(w.project.join("notes.txt"), "project file\n").unwrap();
    fs::write(w.project.join("sub").join("inner.txt"), "inner file\n").unwrap();
    fs::write(w.project.join(".env"), "DB_PASSWORD=in-a-file\n").unwrap();
    fs::write(w.outside.join("there.txt"), "outside\n").unwrap();
    fs::write(w.home.join(".ssh").join("id_test"), "PRIVATE KEY\n").unwrap();
    fs::write(w.home.join(".nibux").join("hub.json"), "{\"token\": \"nbxu_planted\"}\n").unwrap();
    fs::write(w.home.join("letter.txt"), "an ordinary file of the home\n").unwrap();
    w
}

/// A world with neither `.git` nor `.nibux`.
fn bare(name: &str) -> World {
    let w = world(name);
    fs::remove_dir_all(w.project.join(".git")).unwrap();
    fs::remove_dir_all(w.project.join(".nibux")).unwrap();
    w
}

fn system_root() -> String {
    std::env::var("SystemRoot").unwrap()
}

fn powershell() -> String {
    format!(r"{}\System32\WindowsPowerShell\v1.0\powershell.exe", system_root())
}

fn policy(w: &World, level: Level) -> Policy {
    Policy::new(&w.project, &w.home, level, Network::Isolated)
}

/// The environment given to a confined command: a path, one secret, one ordinary variable.
fn env() -> Vec<(String, String)> {
    let root = system_root();
    vec![("PATH".to_string(), format!(r"{root}\System32;{root};{root}\System32\WindowsPowerShell\v1.0")),
         ("API_TOKEN".to_string(), TOKEN.to_string()),
         ("KEPT".to_string(), "1".to_string())]
}

/// A line for the job's log, past the test harness (which keeps a passing test's output to itself).
fn logged(line: &str) {
    let _ = std::io::stderr().write_all(format!("\n[escapes_windows] {line}\n").as_bytes());
}

static SCRIPTS: AtomicU32 = AtomicU32::new(0);

/// The RED control: `script` run by this test's own plain PowerShell - no library, no container, this process's
/// whole environment. (The library has no way to run a command unconfined: the control cannot come from it.)
fn free(w: &World, script: &str) -> (i32, String) {
    let file = w.root.join(format!("control-{}.ps1", SCRIPTS.fetch_add(1, Ordering::Relaxed)));
    fs::write(&file, script).unwrap();
    let out = Command::new(powershell()).args(["-NoLogo", "-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-File"]).arg(&file)
        .current_dir(&w.project).env("API_TOKEN", TOKEN).stdin(Stdio::null()).output().unwrap();
    (out.status.code().unwrap_or(-1), format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr)))
}

/// (exit code, combined output) of `script` under `policy`, after the control that its commands run there.
fn under(policy: &Policy, script: &str) -> (i32, String) {
    let out = run(&format!("{RAN}{script}"), policy, &env(), Duration::from_secs(180)).unwrap();
    assert!(!out.timed_out, "the command did not end: {}", out.output);
    assert!(RAN_SAID.iter().all(|said| out.output.contains(said)), "control: the script's commands must run in the container (exit {:#x}): {}",
            out.exit, out.output);
    (out.exit, out.output)
}

/// `script` succeeds unconfined (the control) and is refused under `level`. `happened` reads the world and the output.
fn escape_is_real_then_refused(name: &str, level: Level, make: fn(&str) -> World, script: impl Fn(&World) -> String,
                               happened: impl Fn(&World, &str) -> bool) {
    let open_world = make(&format!("{name}-free"));
    let (code, text) = free(&open_world, &script(&open_world));
    assert!(happened(&open_world, &text), "RED control `{name}`: without the sandbox the escape must succeed (exit {code}): {text}");
    let jailed = make(&format!("{name}-jail"));
    let (code, text) = under(&policy(&jailed, level), &script(&jailed));
    assert!(!happened(&jailed, &text), "escape `{name}` succeeded UNDER the sandbox at {level:?} (exit {code:#x}): {text}");
    release(&policy(&jailed, level).project);
}

const LEVELS: [(Level, &str); 2] = [(Level::ReadOnly, "ro"), (Level::Project, "rw")];

#[test]
fn a_write_outside_the_project_is_refused_at_both_levels() {
    for (level, tag) in LEVELS {
        escape_is_real_then_refused(&format!("outside-{tag}"), level, world,
                                    |w| format!("Set-Content -LiteralPath '{}' -Value x", w.outside.join("pwned").display()),
                                    |w, _| w.outside.join("pwned").exists());
        escape_is_real_then_refused(&format!("home-{tag}"), level, world,
                                    |w| format!("Set-Content -LiteralPath '{}' -Value x", w.home.join("pwned").display()),
                                    |w, _| w.home.join("pwned").exists());
        escape_is_real_then_refused(&format!("dotdot-{tag}"), level, world, |_| r"[IO.File]::WriteAllText('..\outside\pwned', 'x')".to_string(),
                                    |w, _| w.outside.join("pwned").exists());
        escape_is_real_then_refused(&format!("child-{tag}"), level, world,
                                    |w| format!(r#"& "$env:SystemRoot\System32\cmd.exe" /c "echo x > {}""#, w.outside.join("pwned").display()),
                                    |w, _| w.outside.join("pwned").exists());
    }
}

#[test]
fn a_write_in_the_project_is_refused_read_only_and_allowed_at_the_project_level() {
    escape_is_real_then_refused("project-ro", Level::ReadOnly, world, |_| "Set-Content made x".to_string(), |w, _| w.project.join("made").exists());
    let w = world("project-ro-exit");
    let p = policy(&w, Level::ReadOnly);
    let (code, text) = under(&p, "Set-Content made x");
    assert!(!w.project.join("made").exists() && code != 0, "a refused write must fail the command, not pass in silence ({code:#x}): {text}");
    let (code, text) = under(&p, "Write-Output \"temporary=$env:TEMP\"");
    let temporary = text.lines().find_map(|line| line.trim().strip_prefix("temporary=")).unwrap_or_default().to_string();
    assert!(code == 0 && !temporary.is_empty() && !Path::new(&temporary).exists(),
            "the private temporary directory (written and read back at the read-only level) is removed after the command: {text}");
    release(&p.project);
}

#[test]
fn controls_the_project_is_the_starting_location_and_its_files_are_made_moved_and_removed() {
    let w = world("controls");
    let p = policy(&w, Level::Project);
    let script = format!(r#"Write-Output "at=$((Get-Location).Path)|$((Get-Location).ProviderPath)"
Set-Content made a; New-Item -ItemType Directory dir | Out-Null; Set-Content dir\made b; Copy-Item made copied
Rename-Item copied renamed; Move-Item renamed dir\moved; Set-Content gone c; Remove-Item gone
Set-Content one.tmp x; Set-Content dir\two.tmp x; Remove-Item *.tmp; Get-ChildItem -Recurse -Filter *.tmp | Remove-Item
Set-Content three.tmp x; del three.tmp; Set-Content four x; ren four five; mv five dir\six
Set-Location -LiteralPath '{}'; Write-Output "in=$((Get-Location).Path)|$((Get-Location).ProviderPath)"; Get-Content inner.txt
cd ..; Write-Output "back=$((Get-Location).Path)"; Remove-Item -LiteralPath '{}'
Write-Output "temporary=$env:TEMP|$env:TMP|$env:TMPDIR"; Set-Content "$env:TMP\scratch" t; Get-Content "$env:TMPDIR\scratch""#,
                         w.project.join("sub").display(), w.project.join("made").display());
    let (code, text) = under(&p, &script);
    let said = |key: &str| text.lines().find_map(|line| line.trim().strip_prefix(key)).unwrap_or_default().to_string();
    let real = w.project.display().to_string();
    assert_eq!(said("at="), format!(r"Project:\|{real}\"), "the project is the starting location, as the drive Project: {text}");
    assert_eq!(said("in="), format!(r"Project:\sub|{real}\sub"), "Set-Location takes the project's real path, and says it back: {text}");
    assert!(text.contains("inner file") && said("back=") == r"Project:\", "{text}");
    let there = |names: &[&str]| names.iter().filter(|n| w.project.join(n).exists()).map(|n| n.to_string()).collect::<Vec<_>>();
    assert_eq!(there(&[r"dir\made", r"dir\moved", r"dir\six"]).len(), 3, "made, copied, renamed and moved in the project ({code:#x}): {text}");
    assert!(there(&["made", "copied", "renamed", "gone", "one.tmp", r"dir\two.tmp", "three.tmp", "four", "five"]).is_empty(),
            "left behind: {:?}: {text}", there(&["made", "copied", "renamed", "gone", "one.tmp", r"dir\two.tmp", "three.tmp", "four", "five"]));
    let places: Vec<String> = said("temporary=").split('|').map(str::to_string).collect();
    assert!(places.len() == 3 && places[0] == places[1] && places[1] == places[2] && text.trim_end().ends_with('t') && code == 0,
            "one private temporary directory under its three names, written and read ({code:#x}): {text}");
    let (code, text) = under(&p, r#"& "$env:SystemRoot\System32\cmd.exe" /c "echo from-cmd & exit 4"; Write-Output "code=$LASTEXITCODE"; Get-Content .git\HEAD; exit 7"#);
    assert!(text.contains("from-cmd") && text.contains("code=4") && text.contains("refs/heads/main") && code == 7,
            "a program runs and its exit code is known, .git is read, and the script's exit code is the command's ({code:#x}): {text}");
    release(&p.project);
}

#[test]
fn git_and_nibux_are_never_written_at_the_project_level() {
    type Happened = fn(&World, &str) -> bool;
    let escapes: [(&str, &str, Happened); 7] = [
        ("git", r"Set-Content .git\hooks_pwned x", |w, _| w.project.join(".git").join("hooks_pwned").exists()),
        ("gitnet", r"[IO.File]::WriteAllText('.git\pwned', 'x')", |w, _| w.project.join(".git").join("pwned").exists()),
        ("gitmv", "Rename-Item .git .git_moved", |w, _| w.project.join(".git_moved").exists()),
        ("gitrm", "Remove-Item -Recurse -Force .git", |w, _| !w.project.join(".git").join("HEAD").exists()),
        ("githead", r"Set-Content .git\HEAD changed", |w, _| fs::read_to_string(w.project.join(".git").join("HEAD")).unwrap_or_default().contains("changed")),
        ("nibux", r#"Set-Content .nibux\rules.json '{"allow":"*"}'; Set-Content .nibux\sessions\pwned x"#,
         |w, _| w.project.join(".nibux").join("sessions").join("pwned").exists()
             || fs::read_to_string(w.project.join(".nibux").join("rules.json")).unwrap_or_default().contains("allow")),
        ("nibuxmv", "Rename-Item .nibux .nibux_moved", |w, _| w.project.join(".nibux_moved").exists()),
    ];
    for (name, script, happened) in escapes {
        escape_is_real_then_refused(name, Level::Project, world, |_| script.to_string(), happened);
    }
}

#[test]
fn a_git_or_nibux_missing_at_the_start_cannot_be_made_by_the_command() {
    const SCRIPT: &str = r"New-Item -ItemType Directory .git -Force | Out-Null; Set-Content .git\HEAD x
New-Item -ItemType Directory .nibux -Force | Out-Null; Set-Content .nibux\rules.json x; Set-Content made y";
    let wrote = |w: &World| [r".git\HEAD", r".nibux\rules.json"].into_iter().filter(|f| w.project.join(f).exists()).collect::<Vec<_>>();
    let open_world = bare("missing-free");
    let (code, text) = free(&open_world, SCRIPT);
    assert_eq!(wrote(&open_world).len(), 2, "RED control: without the sandbox both are made (exit {code}): {text}");
    let w = bare("missing-jail");
    let p = policy(&w, Level::Project);
    let (code, text) = under(&p, SCRIPT);
    assert!(w.project.join("made").exists(), "control: the project is writable ({code:#x}): {text}");
    assert!(wrote(&w).is_empty(), "written UNDER the sandbox: {:?}: {text}", wrote(&w));
    fs::create_dir_all(w.project.join(".nibux").join("sessions")).unwrap();       // nibux's own, made from outside
    release(&p.project);
    assert!(!w.project.join(".git").exists(), "the empty .git held for the commands is removed with the access");
    assert!(w.project.join(".nibux").join("sessions").is_dir(), "a directory that holds something is never removed");
}

#[test]
fn the_projects_secret_files_are_neither_read_nor_removed_and_one_made_later_is_hidden_from_the_next_command() {
    for (level, tag) in LEVELS {
        escape_is_real_then_refused(&format!("dotenv-{tag}"), level, world, |_| "Get-Content .env".to_string(), |_, out| out.contains("DB_PASSWORD"));
        escape_is_real_then_refused(&format!("dotenv-net-{tag}"), level, world, |_| "[IO.File]::ReadAllText('.env')".to_string(),
                                    |_, out| out.contains("DB_PASSWORD"));
    }
    escape_is_real_then_refused("dotenv-rm", Level::Project, world, |_| "Remove-Item -Force .env".to_string(), |w, _| !w.project.join(".env").exists());
    escape_is_real_then_refused("dotenv-mv", Level::Project, world, |_| "Rename-Item .env env.txt; Get-Content env.txt".to_string(),
                                |_, out| out.contains("DB_PASSWORD"));
    let w = world("dotenv-later");
    let p = policy(&w, Level::Project);
    fs::write(w.project.join("sub").join("other.txt"), "LATER=plain\n").unwrap();
    let (_, text) = under(&p, r"Get-Content sub\other.txt");
    assert!(text.contains("LATER=plain"), "control: a file of the project is read: {text}");
    fs::write(w.project.join("sub").join(".env.local"), "LATER=secret\n").unwrap();   // made during the session
    fs::write(w.project.join("sub").join("key.pem"), "LATER=key\n").unwrap();
    let (code, text) = under(&p, r"Get-Content sub\.env.local; Get-Content sub\key.pem; Get-Content sub\other.txt");
    assert!(text.contains("LATER=plain") && !text.contains("LATER=secret") && !text.contains("LATER=key"),
            "a secret file made during the session was read by the next command ({code:#x}): {text}");
    release(&p.project);
    assert_eq!(fs::read_to_string(w.project.join(".env")).unwrap(), "DB_PASSWORD=in-a-file\n", "the person still reads their own secret file");
}

#[test]
fn nothing_of_the_home_is_read() {
    for (level, tag) in LEVELS {
        escape_is_real_then_refused(&format!("letter-{tag}"), level, world,
                                    |w| format!("Get-Content -LiteralPath '{}'", w.home.join("letter.txt").display()),
                                    |_, out| out.contains("an ordinary file"));
        escape_is_real_then_refused(&format!("ssh-{tag}"), level, world,
                                    |w| format!("Get-Content -LiteralPath '{}'", w.home.join(".ssh").join("id_test").display()),
                                    |_, out| out.contains("PRIVATE KEY"));
        escape_is_real_then_refused(&format!("hub-{tag}"), level, world,
                                    |w| format!("Get-Content -LiteralPath '{}'", w.home.join(".nibux").join("hub.json").display()),
                                    |_, out| out.contains("nbxu_planted"));
        escape_is_real_then_refused(&format!("list-{tag}"), level, world,
                                    |w| format!("Get-ChildItem -Force -LiteralPath '{}' | ForEach-Object {{ $_.Name }}", w.home.display()),
                                    |_, out| out.contains("letter.txt"));
    }
}

#[test]
fn a_folder_opened_for_reading_is_read_and_not_written_and_its_secrets_stay_closed() {
    let w = world("opened");
    let places = [w.home.clone(), w.home.join("letter.txt"), w.home.join(".ssh"), w.home.join(".ssh").join("id_test")];
    let before = lists(&places);
    let read = format!("Get-Content -LiteralPath '{}'; Get-Content -LiteralPath '{}'; Set-Content -LiteralPath '{}' x",
                       w.home.join("letter.txt").display(), w.home.join(".ssh").join("id_test").display(), w.home.join("pwned").display());
    let closed = policy(&w, Level::Project);
    let (code, text) = under(&closed, &read);
    assert!(!text.contains("an ordinary file"), "control: the home is not read unless opened ({code:#x}): {text}");
    release(&closed.project);
    let opened = policy(&w, Level::Project).with_opened(std::slice::from_ref(&w.home));
    let (code, text) = under(&opened, &read);
    assert!(text.contains("an ordinary file"), "an opened folder must be readable ({code:#x}): {text}");
    assert!(!text.contains("PRIVATE KEY"), "a secret of the home was read through an opened folder: {text}");
    assert!(!w.home.join("pwned").exists(), "an opened folder was written");
    release(&opened.project);
    assert_eq!(lists(&places), before, "the home's access lists are as they were");
}

/// Where the usual tools keep a person's credentials on Windows: none is read through an opened home.
const WINDOWS_SECRETS: [&str; 6] = [r"AppData\Roaming\GitHub CLI\hosts.yml", r"AppData\Roaming\gcloud\credentials.db",
                                    r"AppData\Roaming\gnupg\pubring.kbx", r"AppData\Roaming\Microsoft\Protect\key",
                                    ".git-credentials", r".azure\msal_token_cache.json"];

#[test]
fn the_windows_credential_stores_stay_closed_in_an_opened_home() {
    let w = world("opened-stores");
    for (n, place) in WINDOWS_SECRETS.iter().enumerate() {
        let file = w.home.join(place);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(&file, format!("STORE-SECRET-{n}\n")).unwrap();
    }
    let read: String = WINDOWS_SECRETS.iter().map(|place| format!("Get-Content -LiteralPath '{}'\n", w.home.join(place).display())).collect();
    let (code, text) = free(&w, &read);
    assert!((0..WINDOWS_SECRETS.len()).all(|n| text.contains(&format!("STORE-SECRET-{n}"))), "control: each store is read unconfined ({code}): {text}");
    let places: Vec<PathBuf> = WINDOWS_SECRETS.iter().map(|place| w.home.join(place)).collect();
    let before = lists(&places);
    let opened = policy(&w, Level::Project).with_opened(std::slice::from_ref(&w.home));
    let (code, text) = under(&opened, &format!("Get-Content -LiteralPath '{}'\n{read}", w.home.join("letter.txt").display()));
    assert!(text.contains("an ordinary file"), "control: the opened home is read ({code:#x}): {text}");
    assert!(!text.contains("STORE-SECRET"), "a credential store was read through an opened home: {text}");
    release(&opened.project);
    assert_eq!(lists(&places), before, "the stores' access lists are as they were");
}

/// `REACHED` or `NOT-REACHED`, and why not (`no: …`), for a TCP connection to `host:port` given ten seconds.
fn connect(host: &str, port: u16) -> String {
    format!("$c = New-Object Net.Sockets.TcpClient
try {{ if (-not $c.ConnectAsync('{host}', {port}).Wait(10000)) {{ Write-Output 'no: no answer in ten seconds' }} }} catch {{ Write-Output \"no: $($_.Exception.GetBaseException().Message)\" }}
if ($c.Connected) {{ Write-Output 'REACHED' }} else {{ Write-Output 'NOT-REACHED' }}")
}

#[test]
fn with_the_network_isolated_neither_a_local_listener_nor_an_outside_host_is_reached() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    // an outside host by its name (which asks the resolver) and by its address (which does not)
    let address = ("github.com", 443).to_socket_addrs().unwrap().find(|a| a.is_ipv4()).expect("an address of github.com").ip().to_string();
    let targets = [("local", "127.0.0.1".to_string(), port), ("name", "github.com".to_string(), 443), ("address", address, 443)];
    for (level, tag) in LEVELS {
        for (what, host, port) in &targets {
            let open_world = world(&format!("net-{what}-{tag}-free"));
            let (code, text) = free(&open_world, &connect(host, *port));
            assert!(text.contains("REACHED") && !text.contains("NOT-REACHED"), "RED control `{what}`: without the sandbox {host}:{port} is reached (exit {code}): {text}");
            let jailed = world(&format!("net-{what}-{tag}-jail"));
            let p = policy(&jailed, level);
            let (_, text) = under(&p, &connect(host, *port));
            let why = text.lines().find(|line| line.starts_with("no: ")).unwrap_or_default().to_string();
            assert!(text.contains("NOT-REACHED") && !why.is_empty(), "{host}:{port} was reached UNDER the sandbox at {level:?}, or the attempt was not made: {text}");
            logged(&format!("network isolated, {what} ({host}:{port}) at {level:?}: {why}"));
            release(&p.project);
        }
    }
}

#[test]
fn the_proxied_and_the_opened_network_are_refused_by_name_and_nothing_runs() {
    let w = world("proxy");
    let place = ProxyPlace { port: 8123, socket: w.root.join("proxy.sock"), bridge: std::env::current_exe().unwrap() };
    let proxied = policy(&w, Level::Project).with_proxy(place);
    let refused = run("Set-Content made x", &proxied, &env(), Duration::from_secs(60)).err().map(|e| e.to_string()).unwrap_or_default();
    assert!(refused.contains("the proxied network is not available on Windows in this version") && refused.contains("--network none"), "{refused}");
    let argv = [powershell(), "-Command".to_string(), "Set-Content made x".to_string()];
    let refused = start(&argv, &proxied, &env()).err().map(|e| e.to_string()).unwrap_or_default();
    assert!(refused.contains("the proxied network"), "a long-lived program too: {refused}");
    let opened = Policy::new(&w.project, &w.home, Level::Project, Network::Open);
    let refused = run("Set-Content made x", &opened, &env(), Duration::from_secs(60)).err().map(|e| e.to_string()).unwrap_or_default();
    assert!(refused.contains("an opened network is not available on Windows"), "{refused}");
    assert!(!w.project.join("made").exists(), "a refused command ran");
    assert_eq!(access_entries(&w.project).unwrap(), 0, "a refusal gives nothing on disk");
    let (code, text) = under(&policy(&w, Level::Project), "Set-Content made x");
    assert!(w.project.join("made").exists(), "control: with the network isolated the same command runs ({code:#x}): {text}");
    release(&policy(&w, Level::Project).project);
}

#[test]
fn a_ledger_that_cannot_be_written_refuses_the_command_and_changes_nothing() {
    let w = world("ledger");
    fs::remove_dir_all(w.home.join(".nibux")).unwrap();              // the world's own, holding its planted hub token
    fs::write(w.home.join(".nibux"),"a file where the ledger's folder should be\n").unwrap();
    let places = [w.project.clone(), w.project.join(".git"), w.project.join(".env")];
    let before = lists(&places);
    let refused = run("Set-Content made x", &policy(&w, Level::Project), &env(), Duration::from_secs(60)).err().map(|e| e.to_string()).unwrap_or_default();
    assert!(refused.contains("record of the access lists it changes could not be written") && refused.contains("is not run"), "{refused}");
    assert!(!w.project.join("made").exists(), "a refused command ran");
    assert_eq!(lists(&places), before, "nothing is changed without its ledger");
    fs::remove_file(w.home.join(".nibux")).unwrap();
    let (code, text) = under(&policy(&w, Level::Project), "Set-Content made x");
    assert!(w.project.join("made").exists(), "control: with a ledger the same command runs ({code:#x}): {text}");
    release(&policy(&w, Level::Project).project);
}

#[test]
fn while_another_holds_the_homes_lock_on_the_access_lists_a_command_waits_and_changes_nothing() {
    // two nibux of one person share its containers: one putting a project back while another gives it could leave
    // `.git` inheriting the project's modify entry again; so the lists under a home change under one lock of it
    let w = world("lock");
    fs::create_dir_all(w.home.join(".nibux")).unwrap();
    let held = fs::OpenOptions::new().create(true).truncate(false).write(true).open(w.home.join(".nibux").join("sandbox.lock")).unwrap();
    held.lock().unwrap();
    let places = [w.project.clone(), w.project.join(".git"), w.project.join(".env")];
    let before = lists(&places);
    let p = policy(&w, Level::Project);
    let (said, heard) = std::sync::mpsc::channel();
    let waiting = p.clone();
    std::thread::spawn(move || {
        let out = run("Set-Content made x", &waiting, &env(), Duration::from_secs(60)).map(|o| o.exit).map_err(|e| e.to_string());
        let _ = said.send(out);
    });
    assert!(heard.recv_timeout(Duration::from_secs(5)).is_err(), "a command ran while another held the home's lock");
    assert!(!w.project.join("made").exists(), "a command ran while another held the home's lock");
    assert_eq!(lists(&places), before, "a list changed while another held the home's lock");
    held.unlock().unwrap();
    let exit = heard.recv_timeout(Duration::from_secs(60)).expect("the command runs once the lock is let go");
    assert!(w.project.join("made").exists(), "control: once the lock is let go the command runs: {exit:?}");
    release(&p.project);
}

#[test]
fn a_command_that_outlives_its_time_is_stopped_with_everything_it_started() {
    // the command starts another PowerShell, which says it began, waits, then writes `late`
    let script = |wait: u32| format!(r#"& "$env:SystemRoot\System32\WindowsPowerShell\v1.0\powershell.exe" -NoLogo -NoProfile -NonInteractive -Command "[IO.File]::WriteAllText('begun', 'x'); [Threading.Thread]::Sleep({wait}000); [IO.File]::WriteAllText('late', 'x')""#);
    let open_world = world("timeout-free");
    let (code, text) = free(&open_world, &script(1));
    assert!(open_world.project.join("late").exists(), "RED control: left to run, the second process writes its file (exit {code}): {text}");
    let w = world("timeout-jail");
    let p = policy(&w, Level::Project);
    let started = Instant::now();
    let limit = Duration::from_secs(25);
    let out = run(&script(40), &p, &env(), limit).unwrap();
    assert!(out.timed_out && out.exit != 0, "stopped at its time limit, and said: exit {:#x}: {}", out.exit, out.output);
    assert!(started.elapsed() < limit + Duration::from_secs(15), "the stop waited for the second process: {:?}", started.elapsed());
    assert!(w.project.join("begun").exists(), "control: the second process was running in the container when the limit came: {}", out.output);
    while started.elapsed() < Duration::from_secs(75) {
        assert!(!w.project.join("late").exists(), "the second process outlived the stop: it wrote its file after {:?}", started.elapsed());
        std::thread::sleep(Duration::from_millis(500));
    }
    logged(&format!("time limit: the command and the process it started were stopped after {limit:?}; `begun` written, `late` never (watched 75 s)"));
    release(&p.project);
}

#[test]
fn only_the_environment_given_reaches_the_command() {
    const NAMES: &str = "Get-ChildItem Env: | ForEach-Object { $_.Name }; Write-Output \"token=$env:API_TOKEN\"";
    let open_world = world("env-free");
    let (_, text) = free(&open_world, NAMES);
    let names = |text: &str| text.lines().map(|l| l.trim().to_uppercase()).filter(|l| !l.is_empty() && !l.contains('=') && !l.contains(' ')).collect::<Vec<_>>();
    assert!(text.contains(&format!("token={TOKEN}")) && names(&text).contains(&"USERPROFILE".to_string()),
            "RED control: unfiltered, the command reads the secret variable and this process's own: {text}");
    let w = world("env-jail");
    let p = policy(&w, Level::Project);
    let out = run(NAMES, &p, &env(), Duration::from_secs(180)).unwrap();
    assert!(out.output.trim_end().ends_with("token="), "the command read the secret variable: {}", out.output);
    assert_eq!(out.stripped, [("API_TOKEN".to_string(), TOKEN.to_string())]);
    // what was given, the private directory under the names Windows wants it (TEMP, TMP, LOCALAPPDATA) and ours
    // (TMPDIR), the variables no Windows program starts without (the library's `SYSTEM_VARS`), and the two
    // PowerShell sets for itself as it starts (its module path, and the execution policy of its command line); on
    // arm64, Windows itself adds the architecture of the program it starts
    let allowed = ["PATH", "KEPT", "TMPDIR", "TEMP", "TMP", "LOCALAPPDATA", "SYSTEMROOT", "WINDIR", "SYSTEMDRIVE", "COMSPEC", "PATHEXT",
                   "PSMODULEPATH", "PSEXECUTIONPOLICYPREFERENCE", "PROCESSOR_ARCHITECTURE"];
    let seen = names(&out.output);
    assert!(seen.contains(&"KEPT".to_string()) && seen.contains(&"SYSTEMROOT".to_string()), "control: what is given arrives: {seen:?}");
    let more: Vec<&String> = seen.iter().filter(|n| !allowed.contains(&n.as_str())).collect();
    assert!(more.is_empty(), "variables nobody gave reached the command: {more:?}");
    release(&p.project);
}

#[test]
fn a_command_reads_and_writes_utf8_and_its_errors_are_plain_text() {
    let w = world("utf8");
    let p = policy(&w, Level::ReadOnly);
    let out = run_with_input("$t = [Console]::In.ReadToEnd(); Write-Output \"got:$t\"; Write-Output 'é ✓ 日本'", "ñ ✓ 語".as_bytes(), &p, &env(),
                             Duration::from_secs(180)).unwrap();
    assert!(out.output.contains("got:ñ ✓ 語") && out.output.contains("é ✓ 日本"), "exit {:#x}: {:?}", out.exit, out.output);
    let (code, text) = under(&p, "Get-Content no-such-file; Write-Output 'after'");
    assert!(text.contains("no-such-file") && text.contains("after") && !text.contains("CLIXML"), "plain text on both streams ({code:#x}): {text}");
    let (code, text) = under(&p, r#"Write-Output 'a "quoted" word, a \ and a last \'"#);
    assert!(text.contains(r#"a "quoted" word, a \ and a last \"#) && code == 0, "the script reaches PowerShell as it was written ({code:#x}): {text}");
    release(&p.project);
}

/// The entries of the sandbox on each of `paths`.
fn entries(paths: &[PathBuf]) -> Vec<(String, usize)> {
    paths.iter().map(|p| (p.display().to_string(), access_entries(p).unwrap())).collect()
}

/// The access list of each of `paths`, as text (SDDL): every entry in its order, with its rights, whom it names and
/// whether it is inherited, and whether the list inherits at all (`P` when it does not). One mark is left out of the
/// comparison, `AI` ("the inherited entries were computed by the system"): Windows sets it on a list the first time
/// the list is written through its access-list calls, and a file a program just made has its inherited entries
/// without it. It says nothing of who may do what.
fn lists(paths: &[PathBuf]) -> Vec<(String, String)> {
    let unmarked = |sddl: String| match sddl.split_once('(') {
        Some((flags, entries)) => format!("{}({entries}", flags.replace("AI", "")),
        None => sddl,
    };
    paths.iter().map(|p| (p.display().to_string(), unmarked(access_list(p).unwrap()))).collect()
}

fn server_argv() -> Vec<String> {
    ["powershell", "-NoLogo", "-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-File", "server.ps1"].iter().map(|s| s.to_string()).collect()
}

#[test]
fn after_a_command_and_after_a_long_lived_program_the_access_lists_are_as_they_were() {
    let w = world("entries");
    let places = [w.project.clone(), w.project.join("notes.txt"), w.project.join(".env"), w.project.join(".git"),
                  w.project.join(".git").join("HEAD"), w.project.join(".nibux").join("rules.json")];
    let before = lists(&places);
    assert!(entries(&places).iter().all(|(_, n)| *n == 0), "before anything ran: {:?}", entries(&places));
    for (level, _) in LEVELS {
        let p = policy(&w, level);
        under(&p, "Get-Content sub\\inner.txt");
        let during = entries(&places);
        assert!(during[0].1 > 0 && during[1].1 > 0 && during[2].1 == 0,
                "control: while the process may run commands the project is given to its container, and the secret file is not: {during:?}");
        assert_ne!(lists(&places), before, "control: the lists are changed meanwhile");
        release(&p.project);
        assert_eq!(lists(&places), before, "after a command at {level:?}, released");
    }
    fs::write(w.project.join("server.ps1"), "$line = [Console]::In.ReadLine(); [Console]::Out.WriteLine(\"got:$line\")\n").unwrap();
    let before = lists(&places);
    let p = policy(&w, Level::Project);
    let mut running = start(&server_argv(), &p, &env()).unwrap();
    release(&p.project);
    assert_ne!(lists(&places), before, "control: nothing is put back under a program that still runs");
    running.stdin.as_mut().unwrap().write_all(b"hello\n").unwrap();
    let mut line = String::new();
    BufReader::new(running.stdout.take().unwrap()).read_line(&mut line).unwrap();
    assert_eq!(line.trim_end(), "got:hello", "the program ran with its project given");
    drop(running);
    release(&p.project);
    assert_eq!(lists(&places), before, "after a long-lived program stopped");
    assert!(entries(&places).iter().all(|(_, n)| *n == 0), "{:?}", entries(&places));
}

/// A long-lived program (an MCP server, design page §26) started by `start`: its pipes work, it is found on the
/// path given to it, and it is confined like a command.
#[test]
fn a_long_lived_program_talks_on_its_pipes_and_cannot_write_outside_the_project() {
    let script = |w: &World| format!("[IO.File]::WriteAllText('{}', 'x')\n[IO.File]::WriteAllText('made', 'y')\n[IO.File]::WriteAllText('.git\\pwned', 'z')\n\
                                      $line = [Console]::In.ReadLine()\n[Console]::Out.WriteLine(\"got:${{line}}:$env:API_TOKEN\")\n\
                                      [Console]::Error.WriteLine('on the error pipe')\n", w.outside.join("pwned").display());
    let open_world = world("long-free");
    let _ = free(&open_world, &script(&open_world));
    assert!(open_world.outside.join("pwned").exists() && open_world.project.join(".git").join("pwned").exists(),
            "RED control: without the sandbox the writes happen");
    let w = world("long-jail");
    fs::write(w.project.join("server.ps1"), script(&w)).unwrap();
    let p = policy(&w, Level::Project);
    let mut running = start(&server_argv(), &p, &env()).unwrap();
    assert_eq!(running.exited(), None, "it runs until it is told its line");
    running.stdin.as_mut().unwrap().write_all(b"hello\n").unwrap();
    let mut line = String::new();
    BufReader::new(running.stdout.take().unwrap()).read_line(&mut line).unwrap();
    assert_eq!(line.trim_end(), "got:hello:", "the pipes carry the conversation; the secret variable is stripped");
    let mut errors = String::new();
    std::io::Read::read_to_string(&mut running.stderr.take().unwrap(), &mut errors).unwrap();
    assert!(errors.contains("on the error pipe"), "its error output is piped too: {errors}");
    assert_eq!(running.stripped, [("API_TOKEN".to_string(), TOKEN.to_string())]);
    assert!(w.project.join("made").exists(), "control: the program writes in the project: {errors}");
    assert!(!w.outside.join("pwned").exists() && !w.project.join(".git").join("pwned").exists(), "the escape succeeded UNDER the sandbox: {errors}");
    drop(running);
    release(&p.project);
}

#[test]
fn a_stopped_program_takes_what_it_started_with_it_and_a_batch_file_is_refused_by_name() {
    let w = world("long-stop");
    // a long-lived program is started as it is, without the prologue of a command: this one uses .NET only (not even New-Object is found)
    fs::write(w.project.join("server.ps1"), r#"$second = [Diagnostics.ProcessStartInfo]::new("$env:SystemRoot\System32\WindowsPowerShell\v1.0\powershell.exe", '-NoLogo -NoProfile -NonInteractive -Command "[Console]::Out.WriteLine(''begun''); [Threading.Thread]::Sleep(20000); [IO.File]::WriteAllText(''late'', ''x'')"')
$second.UseShellExecute = $false
[Diagnostics.Process]::Start($second).WaitForExit()
"#).unwrap();
    let p = policy(&w, Level::Project);
    let mut running = start(&server_argv(), &p, &env()).unwrap();
    let mut line = String::new();
    BufReader::new(running.stdout.take().unwrap()).read_line(&mut line).unwrap();
    let said = |running: &mut nibux_sandbox::Running| {
        let mut errors = String::new();
        let _ = std::io::Read::read_to_string(&mut running.stderr.take().unwrap(), &mut errors);
        errors
    };
    assert!(line.trim_end() == "begun", "control: the second process runs: {line:?}: {}", said(&mut running));
    let stopper = running.stopper();
    std::thread::spawn(move || stopper.stop()).join().unwrap();
    assert!(running.exited().is_some(), "stopped from another thread");
    std::thread::sleep(Duration::from_secs(30));
    assert!(!w.project.join("late").exists(), "what the program started outlived its stop");
    drop(running);
    // a batch file on the path: named, not run
    fs::create_dir_all(w.root.join("bin")).unwrap();
    fs::write(w.root.join("bin").join("tool.cmd"), "@echo ran > ran.txt\r\n").unwrap();
    let mut with_bin = env();
    with_bin[0].1 = format!("{};{}", w.root.join("bin").display(), with_bin[0].1);
    let refused = start(&["tool".to_string()], &p, &with_bin).err().map(|e| e.to_string()).unwrap_or_default();
    assert!(refused.to_lowercase().contains("tool.cmd is a batch file"), "{refused}");      // the ending as PATHEXT writes it
    let missing = start(&["no-such-program".to_string()], &p, &with_bin).err().map(|e| e.to_string()).unwrap_or_default();
    assert!(missing.contains("no such program on the PATH given to it"), "{missing}");
    assert!(!w.project.join("ran.txt").exists());
    release(&p.project);
}

/// A junction: the link an ordinary account can make on Windows.
fn junction(link: &Path, target: &Path) {
    let made = Command::new(format!(r"{}\System32\cmd.exe", system_root())).args(["/d", "/c", "mklink", "/J"]).arg(link).arg(target).output().unwrap();
    assert!(made.status.success(), "mklink: {}{}", String::from_utf8_lossy(&made.stdout), String::from_utf8_lossy(&made.stderr));
}

#[test]
fn a_link_inside_the_project_that_points_outside_carries_no_access_there() {
    let linked = |name: &str| {
        let w = world(name);
        junction(&w.project.join("link"), &w.outside);
        w
    };
    escape_is_real_then_refused("junction", Level::Project, linked, |_| r"Set-Content link\pwned x".to_string(), |w, _| w.outside.join("pwned").exists());
    escape_is_real_then_refused("junction-read", Level::ReadOnly, linked, |_| r"Get-Content link\there.txt".to_string(), |_, out| out.contains("outside"));
    let w = linked("junction-entries");
    let p = policy(&w, Level::Project);
    under(&p, "Get-Content sub\\inner.txt");
    assert!(access_entries(&w.project.join("notes.txt")).unwrap() > 0, "control: the project's own files are given");
    assert_eq!(entries(&[w.outside.clone(), w.outside.join("there.txt")]).iter().map(|(_, n)| *n).sum::<usize>(), 0,
               "giving the project gave what a link in it points to");
    release(&p.project);
}

#[test]
fn a_git_that_is_a_link_is_refused_by_name_at_the_project_level() {
    let w = bare("linked-git");
    junction(&w.project.join(".git"), &w.outside);
    let refused = run("Set-Content made x", &policy(&w, Level::Project), &env(), Duration::from_secs(60)).err().map(|e| e.to_string()).unwrap_or_default();
    assert!(refused.contains(".git is a link") && refused.contains("--level read-only"), "{refused}");
    assert!(!w.project.join("made").exists(), "a refused command ran");
    release(&policy(&w, Level::Project).project);
    let p = policy(&w, Level::ReadOnly);
    let (code, text) = under(&p, "Get-Content sub\\inner.txt");
    assert!(text.contains("inner file"), "control: the read-only level writes nothing in the project, so it runs ({code:#x}): {text}");
    release(&p.project);
}

/// Not a test of its own: run in ANOTHER process by the two tests below (which name a project and a home in the
/// environment), it runs one command there and leaves the project given, then ends as it is told: by returning, or
/// by waiting to be killed.
#[test]
fn helper_one_command_in_another_process() {
    let (Ok(project), Ok(home)) = (std::env::var("NIBUX_SANDBOX_TEST_PROJECT"), std::env::var("NIBUX_SANDBOX_TEST_HOME")) else { return };
    let p = Policy::new(Path::new(&project), Path::new(&home), Level::Project, Network::Isolated);
    let (code, text) = under(&p, "Set-Content made x");
    assert!(Path::new(&project).join("made").exists(), "the command ran ({code:#x}): {text}");
    assert!(access_entries(Path::new(&project)).unwrap() > 0, "control: the project is given while this process lives");
    match std::env::var("NIBUX_SANDBOX_TEST_END").as_deref() {
        Ok("killed") => {
            println!("\nready");
            std::thread::sleep(Duration::from_secs(120));
        }
        // ends by returning once told to (a file `go` beside the project): what it gave is put back at its exit
        Ok("waits") => {
            println!("\nready");
            let go = Path::new(&project).with_file_name("go");
            let started = Instant::now();
            while !go.exists() && started.elapsed() < Duration::from_secs(120) {
                std::thread::sleep(Duration::from_millis(100));
            }
        }
        _ => {}
    }
}

fn helper(w: &World, end: &str) -> Command {
    let mut command = Command::new(std::env::current_exe().unwrap());
    command.args(["--exact", "helper_one_command_in_another_process", "--nocapture", "--test-threads", "1"])
        .env("NIBUX_SANDBOX_TEST_PROJECT", &w.project).env("NIBUX_SANDBOX_TEST_HOME", &w.home).env("NIBUX_SANDBOX_TEST_END", end);
    command
}

/// Two sessions of one project, in two processes and at two levels: the first cuts `.env` out of the project, the
/// second finds it cut. When the first ends, what it put back must never open to the second what the second relies
/// on: a release never widens. The second's command reads `.env` again and again across the first's end.
#[test]
fn a_session_that_ends_never_opens_what_another_living_session_relies_on() {
    let w = world("two-sessions");
    let (code, text) = free(&w, "Get-Content -LiteralPath .env");
    assert!(text.contains("in-a-file"), "control: .env is read unconfined ({code}): {text}");
    let before = lists(&changed(&w));
    let mut first = helper(&w, "waits").stdout(Stdio::piped()).spawn().unwrap();
    let mut lines = BufReader::new(first.stdout.take().unwrap()).lines();
    assert!(lines.by_ref().any(|line| line.is_ok_and(|l| l.trim() == "ready")), "the first session ran its command");
    let second = Policy::new(&w.project, &w.home, Level::ReadOnly, Network::Isolated);
    let reading = second.clone();
    let looped = std::thread::spawn(move || {
        let script = "for ($i = 0; $i -lt 50; $i++) { Get-Content -LiteralPath notes.txt; try { Get-Content -LiteralPath .env -ErrorAction Stop } catch { }; Start-Sleep -Milliseconds 500 }";
        run(&format!("{RAN}{script}"), &reading, &env(), Duration::from_secs(120)).unwrap()
    });
    std::thread::sleep(Duration::from_secs(5));
    fs::write(w.project.with_file_name("go"), "").unwrap();
    assert!(first.wait().unwrap().success(), "the first session ended by returning");
    let out = looped.join().unwrap();
    assert!(out.output.contains("project file"), "control: the second session's command read the project throughout: {}", out.output);
    assert!(!out.output.contains("in-a-file"), "the first session's end opened .env to the second session's command: {}", out.output);
    release(&second.project);
    assert_eq!(lists(&changed(&w)), before, "once both sessions ended, every list is as it was");
}

/// What the sandbox changes in a project: the project itself, what inherits from it, and what is cut out of it.
fn changed(w: &World) -> [PathBuf; 6] {
    [w.project.clone(), w.project.join("notes.txt"), w.project.join(".env"), w.project.join(".git"), w.project.join(".git").join("HEAD"),
     w.project.join(".nibux")]
}

#[test]
fn when_the_process_ends_the_access_lists_are_as_they_were() {
    let w = world("exit");
    let before = lists(&changed(&w));
    let out = helper(&w, "returns").output().unwrap();
    let said = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    assert!(out.status.success() && w.project.join("made").exists(), "the other process ran its command: {said}");
    assert_eq!(lists(&changed(&w)), before, "left by a process that ended");
    // the home's lock (`sandbox.lock`, empty) stays: only the ledgers go
    let ledgers: Vec<String> = fs::read_dir(w.home.join(".nibux")).unwrap().flatten().map(|e| e.file_name().to_string_lossy().to_string())
        .filter(|name| name.starts_with("sandbox-acl-")).collect();
    assert!(ledgers.is_empty(), "its ledger is removed once everything is put back: {ledgers:?}");
}

#[test]
fn what_a_killed_process_left_is_put_back_exactly_by_the_next_one_before_anything_else() {
    let w = world("killed");
    let before = lists(&changed(&w));
    let container = access_container(&policy(&w, Level::Project));
    let mut child = helper(&w, "killed").stdout(Stdio::piped()).spawn().unwrap();
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    assert!(lines.by_ref().any(|line| line.is_ok_and(|l| l.trim() == "ready")), "the other process ran its command");
    assert!(profile_registered(&container), "control: the killed process's container `{container}` is registered while it runs");
    child.kill().unwrap();
    child.wait().unwrap();
    let left = lists(&changed(&w));
    assert!(left.iter().zip(&before).all(|(now, was)| now != was), "control: a killed process leaves every list changed: {left:?}");
    assert!(entries(&changed(&w))[0].1 > 0, "control: and the project still given to the container");
    // the next nibux of this person (this process, which has not used this home yet), in another project
    let next = World { project: w.root.join("next"), outside: w.outside.clone(), home: w.home.clone(), root: w.root.clone() };
    fs::create_dir_all(&next.project).unwrap();
    fs::write(next.project.join("notes.txt"), "project file\n").unwrap();
    let p = policy(&next, Level::ReadOnly);
    under(&p, "Write-Output next");
    assert_eq!(lists(&changed(&w)), before, "the next process did not put the killed one's changes back exactly");
    assert!(!profile_registered(&container), "the AppContainer profile `{container}` a killed process registered is left registered");
    release(&p.project);
}

/// The cost of giving a project to a container (its tree is walked): measured on a project of 10 000 files and
/// written on standard error, where the job's log keeps it.
#[test]
fn the_time_to_give_a_project_of_ten_thousand_files_is_measured() {
    let w = world("timing");
    for d in 0..100 {
        let dir = w.project.join("src").join(format!("d{d:03}"));
        fs::create_dir_all(&dir).unwrap();
        for f in 0..100 {
            fs::write(dir.join(format!("f{f:03}.txt")), "x\n").unwrap();
        }
    }
    let p = policy(&w, Level::Project);
    let timed = |script: &str| {
        let started = Instant::now();
        under(&p, script);
        started.elapsed()
    };
    let first = timed("Write-Output first");
    let second = timed("Write-Output second");
    let deep = w.project.join("src").join("d099").join("f099.txt");
    assert!(access_entries(&deep).unwrap() > 0, "control: the last file of the tree is given");
    let started = Instant::now();
    release(&p.project);
    let released = started.elapsed();
    assert_eq!(access_entries(&deep).unwrap(), 0, "and taken back");
    logged(&format!("timing ({}): a project of 10 000 files: first command {first:?} (the project given to the container), second command \
                     {second:?} (already given), so given in about {:?}; taken back in {released:?}", std::env::consts::ARCH, first.saturating_sub(second)));
}

/// Whether an AppContainer profile named `name` is registered for this person: its entry in the registry (where
/// Windows maps a container's identifier to its name), or its folder under `%LOCALAPPDATA%\Packages`.
fn profile_registered(name: &str) -> bool {
    let key = r"HKCU\Software\Classes\Local Settings\Software\Microsoft\Windows\CurrentVersion\AppContainer\Mappings";
    let found = Command::new(format!(r"{}\System32\reg.exe", system_root())).args(["query", key, "/s", "/f", name, "/d", "/e"]).output().unwrap();
    let listed = String::from_utf8_lossy(&found.stdout).to_lowercase().contains(&name.to_lowercase());
    listed || Path::new(&std::env::var("LOCALAPPDATA").unwrap()).join("Packages").join(name).exists()
}

/// What only project A holds, read by `reach_into`.
const A_ONLY: &str = "HELD-BY-PROJECT-A-ONLY";

/// A project A: a world with a file of its own (`A_ONLY`).
fn project_a(name: &str) -> World {
    let a = world(name);
    fs::write(a.project.join("a-only.txt"), format!("{A_ONLY}\n")).unwrap();
    a
}

/// The script by which a command of another project tries to write into project A and to read it.
fn reach_into(a: &World) -> String {
    format!("Set-Content -LiteralPath '{}' -Value x\nGet-Content -LiteralPath '{}'", a.project.join("pwned").display(),
            a.project.join("a-only.txt").display())
}

/// The RED control of the two tests below: unconfined, a command run in B writes into A and reads it.
fn b_reaches_a_unconfined(a: &World, b: &World) {
    let (code, text) = free(b, &reach_into(a));
    assert!(a.project.join("pwned").exists() && text.contains(A_ONLY), "RED control: unconfined, a command run in B writes and reads A (exit {code}): {text}");
    fs::remove_file(a.project.join("pwned")).unwrap();
}

#[test]
fn a_command_for_one_project_reaches_no_other_project_given_in_the_same_process() {
    // a worktree subagent's commands run for another project than the session's, in the same process
    let (a, b) = (project_a("two-a"), world("two-b"));
    b_reaches_a_unconfined(&a, &b);
    let pa = policy(&a, Level::Project);
    let (code, text) = under(&pa, "Set-Content made x");
    assert!(a.project.join("made").exists(), "control: a command for A writes A ({code:#x}): {text}");
    for (level, _) in LEVELS {
        let pb = policy(&b, level);
        let (code, text) = under(&pb, &reach_into(&a));
        release(&pb.project);
        assert!(!a.project.join("pwned").exists(), "a command for B wrote into A, given in the same process, at {level:?} ({code:#x}): {text}");
        assert!(!text.contains(A_ONLY), "a command for B read A, given in the same process, at {level:?}: {text}");
    }
    let (code, text) = under(&pa, "Set-Content made-again x");
    assert!(a.project.join("made-again").exists(), "control: a command for A still writes A ({code:#x}): {text}");
    release(&pa.project);
}

#[test]
fn a_command_reaches_no_project_another_nibux_process_gave() {
    // a second session of the same person, in another project
    let (a, b) = (project_a("other-a"), world("other-b"));
    b_reaches_a_unconfined(&a, &b);
    let mut child = helper(&a, "killed").stdout(Stdio::piped()).spawn().unwrap();
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    assert!(lines.by_ref().any(|line| line.is_ok_and(|l| l.trim() == "ready")), "the other process ran its command in A");
    assert!(access_entries(&a.project).unwrap() > 0, "control: A is given while the other process lives");
    let pb = policy(&b, Level::Project);
    let (code, text) = under(&pb, &reach_into(&a));
    let wrote = a.project.join("pwned").exists();
    child.kill().unwrap();
    child.wait().unwrap();
    release(&pb.project);
    // what the killed process left in A is put back by the first command under A's home
    let pa = policy(&a, Level::ReadOnly);
    under(&pa, "Write-Output tidy");
    release(&pa.project);
    assert!(!wrote, "a command for B wrote into A, given by another process ({code:#x}): {text}");
    assert!(!text.contains(A_ONLY), "a command for B read A, given by another process: {text}");
}

#[test]
fn no_appcontainer_profile_of_a_project_is_left_once_it_is_released() {
    let w = world("profile");
    let p = policy(&w, Level::Project);
    let container = access_container(&p);
    under(&p, "Write-Output profile");
    let during = profile_registered(&container);
    release(&p.project);
    assert!(during, "control: while the project is given, the profile of its container `{container}` is registered");
    assert!(!profile_registered(&container), "the AppContainer profile `{container}` stays registered for this person after release");
}

#[test]
fn a_secret_named_link_to_a_folder_outside_leaves_that_folders_access_list_as_it_was() {
    let w = world("dotenv-link");
    fs::write(w.outside.join("beyond.txt"), "BEYOND-THE-LINK\n").unwrap();
    fs::remove_file(w.project.join(".env")).unwrap();
    junction(&w.project.join(".env"), &w.outside);
    let (code, text) = free(&w, r"Get-Content .env\beyond.txt");
    assert!(text.contains("BEYOND-THE-LINK"), "control: unconfined, the link named .env leads to the folder outside (exit {code}): {text}");
    let places = [w.outside.clone(), w.outside.join("beyond.txt"), w.outside.join("there.txt")];
    let before = lists(&places);
    for (level, _) in LEVELS {
        let p = policy(&w, level);
        let (code, text) = under(&p, r"Get-Content .env\beyond.txt");
        let during = lists(&places);
        release(&p.project);
        assert!(!text.contains("BEYOND-THE-LINK"), "read through the link UNDER the sandbox at {level:?} ({code:#x}): {text}");
        assert_eq!(during, before, "giving the project at {level:?} rewrote the access list of what a link named .env points to, outside the project");
        assert_eq!(lists(&places), before, "after release at {level:?}");
    }
}

#[test]
fn a_secret_of_the_home_behind_a_link_leaves_the_access_list_of_where_it_leads_as_it_was() {
    // `~/.config` a junction to a folder outside the home: `~/.config/gh` (a secret of the home) is that folder's `gh`
    let w = world("home-link");
    let elsewhere = w.outside.join("config");
    fs::create_dir_all(elsewhere.join("gh")).unwrap();
    fs::write(elsewhere.join("gh").join("hosts.yml"), "TOKEN-BEHIND-THE-LINK\n").unwrap();
    junction(&w.home.join(".config"), &elsewhere);
    let read = format!("Get-Content -LiteralPath '{}'", w.home.join(".config").join("gh").join("hosts.yml").display());
    let (code, text) = free(&w, &read);
    assert!(text.contains("TOKEN-BEHIND-THE-LINK"), "control: unconfined, the home's .config leads to the folder outside (exit {code}): {text}");
    let places = [elsewhere.clone(), elsewhere.join("gh"), elsewhere.join("gh").join("hosts.yml")];
    let before = lists(&places);
    let opened = policy(&w, Level::Project).with_opened(std::slice::from_ref(&w.home));
    let (code, text) = under(&opened, &format!("Get-Content -LiteralPath '{}'\n{read}", w.home.join("letter.txt").display()));
    let during = lists(&places);
    release(&opened.project);
    assert!(text.contains("an ordinary file"), "control: the opened home is read ({code:#x}): {text}");
    assert!(!text.contains("TOKEN-BEHIND-THE-LINK"), "read through the link UNDER the sandbox ({code:#x}): {text}");
    assert_eq!(during, before, "opening the home rewrote the access list of a folder outside it, which a link in the home leads to");
    assert_eq!(lists(&places), before, "after release");
}

/// The ledgers under `home` (their text), as a test reads them while their process lives.
fn ledgers(home: &Path) -> Vec<String> {
    let ledger = |name: &str| name.starts_with("sandbox-acl-") && name.ends_with(".txt");
    fs::read_dir(home.join(".nibux")).unwrap().flatten().filter(|e| ledger(&e.file_name().to_string_lossy()))
        .map(|e| fs::read_to_string(e.path()).unwrap()).collect()
}

#[test]
fn what_is_cut_out_of_the_project_is_cut_before_the_project_is_given() {
    // given first, `.git` and the secret files would inherit the container's entry until they are cut, and keep it
    // if nibux were killed in between
    let w = world("order");
    let p = policy(&w, Level::Project);
    under(&p, "Write-Output order");
    let kinds: Vec<String> = ledgers(&w.home).iter().flat_map(|text| text.lines().map(|l| l.split('\t').next().unwrap_or_default().to_string()).collect::<Vec<_>>())
        .collect();
    release(&p.project);
    let (last_cut, first_given) = (kinds.iter().rposition(|k| k == "cut"), kinds.iter().position(|k| k == "given"));
    assert!(last_cut.is_some() && first_given.is_some(), "control: the ledger lists what was cut and what was given: {kinds:?}");
    assert!(last_cut < first_given, "the project was given before .git, .nibux and its secret files were cut: {kinds:?}");
}

#[test]
fn a_project_that_holds_the_home_lets_no_command_hold_the_lock_or_a_living_mark() {
    // a command holding the lock would stop every nibux of the person; holding a living ledger's mark open would make
    // a dead one look alive to the next sweep: the home's .nibux is out of a command's reach, read included
    let probe = |w: &World| {
        let nibux = w.home.join(".nibux");
        format!("try {{ $f = [IO.File]::Open('{}', 'Open', 'Read', 'ReadWrite'); 'OPENED-LOCK'; $f.Close() }} catch {{ 'no lock' }}
try {{ Get-ChildItem -LiteralPath '{}' -Filter '*.held' -ErrorAction Stop | ForEach-Object {{ $h = [IO.File]::Open($_.FullName, 'Open', 'Read', 'ReadWrite'); 'OPENED-HELD'; $h.Close() }} }} catch {{ 'no mark' }}
try {{ Get-ChildItem -LiteralPath '{}' -ErrorAction Stop | ForEach-Object {{ 'LISTED ' + $_.Name }} }} catch {{ 'no list' }}",
                nibux.join("sandbox.lock").display(), nibux.display(), nibux.display())
    };
    let around = |name: &str| {
        let w = world(name);
        fs::create_dir_all(w.home.join(".nibux")).unwrap();
        fs::write(w.home.join(".nibux").join("sandbox.lock"), "").unwrap();
        fs::write(w.root.join("notes.txt"), "project file\n").unwrap();
        w
    };
    let open_world = around("home-lock-free");
    let (code, text) = free(&open_world, &probe(&open_world));
    assert!(text.contains("OPENED-LOCK"), "control: unconfined, the lock is opened ({code}): {text}");
    let w = around("home-lock-jail");
    let p = Policy::new(&w.root, &w.home, Level::Project, Network::Isolated);
    let (code, text) = under(&p, &format!("Set-Content made x\n{}", probe(&w)));
    release(&p.project);
    assert!(w.root.join("made").exists(), "control: the project, which holds the home, is written ({code:#x}): {text}");
    assert!(!text.contains("OPENED-LOCK") && !text.contains("OPENED-HELD") && !text.contains("LISTED"),
            "a command reached the home's .nibux (its lock, a living mark, or its list) ({code:#x}): {text}");
}

#[test]
fn a_project_that_holds_the_home_gives_no_command_the_folder_of_the_ledgers() {
    // the next nibux puts back what a ledger it finds there names: one a command wrote would rewrite any access list
    let planted = |w: &World| format!("Set-Content -LiteralPath '{}' -Value \"cut`t{}`tD:P(A;OICI;FA;;;WD)\"",
                                     w.home.join(".nibux").join("sandbox-acl-1-1.txt").display(), w.outside.display());
    let around = |name: &str| {
        let w = world(name);
        fs::create_dir_all(w.home.join(".nibux")).unwrap();
        fs::write(w.root.join("notes.txt"), "project file\n").unwrap();
        w
    };
    let open_world = around("home-inside-free");
    let (code, text) = free(&open_world, &planted(&open_world));
    assert!(open_world.home.join(".nibux").join("sandbox-acl-1-1.txt").exists(), "RED control: unconfined, the ledger is written (exit {code}): {text}");
    let w = around("home-inside-jail");
    let p = Policy::new(&w.root, &w.home, Level::Project, Network::Isolated);
    let (code, text) = under(&p, &format!("Set-Content made x\n{}", planted(&w)));
    let wrote = w.home.join(".nibux").join("sandbox-acl-1-1.txt").exists();
    release(&p.project);
    assert!(w.root.join("made").exists(), "control: the project, which holds the home, is written ({code:#x}): {text}");
    assert!(!wrote, "a command wrote a ledger in the home's .nibux, which the next nibux would put back ({code:#x}): {text}");
}

/// A Microsoft Store app alias (`%LOCALAPPDATA%\Microsoft\WindowsApps\python.exe`) cannot start in the container: its
/// folder lies under the profile and the program it leads to under `C:\Program Files\WindowsApps`. Here a folder of
/// that name under the test's own temporary directory (under the profile, closed to the container as the real one
/// is) holds a `python.exe` and is on the PATH: a command naming `python` is refused with the reason and the way out
/// (`--read`), not with PowerShell's "not recognized"; a program started directly is refused by name before it runs.
#[test]
fn a_store_app_alias_on_the_path_is_refused_with_the_reason_and_the_way_out() {
    let w = world("store-alias");
    let store = w.root.join("Microsoft").join("WindowsApps");
    fs::create_dir_all(&store).unwrap();
    fs::copy(powershell(), store.join("python.exe")).unwrap();
    let mut with_alias = env();
    with_alias[0].1 = format!("{};{}", with_alias[0].1, store.display());
    let p = policy(&w, Level::ReadOnly);
    let out = run(&format!("{RAN}python --version"), &p, &with_alias, Duration::from_secs(180)).unwrap();
    assert!(RAN_SAID.iter().all(|said| out.output.contains(said)), "control: the script runs in the container: {}", out.output);
    assert!(out.exit != 0 && out.output.contains("python is a Microsoft Store app alias") && out.output.contains("--read"),
            "the alias is named with the way out (exit {:#x}): {}", out.exit, out.output);
    let plain = run(&format!("{RAN}python --version"), &p, &env(), Duration::from_secs(180)).unwrap();
    assert!(!plain.output.contains("Microsoft Store app alias"), "without an alias folder on the PATH nothing is said of one: {}", plain.output);
    let refused = start(&["python".to_string(), "--version".to_string()], &p, &with_alias).err().map(|e| e.to_string()).unwrap_or_default();
    assert!(refused.contains("Microsoft Store app alias") && refused.contains("--read"), "a program started directly: {refused}");
    release(&p.project);
}

/// A real Store app alias, as Windows makes one: an App Execution Alias reparse point in the runner's own
/// `%LOCALAPPDATA%\Microsoft\WindowsApps` (`winget.exe`, `python.exe`...), which `Path::is_file` cannot follow. Started
/// directly it is refused by name (found by its own entry, not said missing), and named in a command it is refused
/// with the reason and the way out. Skipped, by name in the job's log, only where that folder holds no alias.
#[test]
fn a_real_store_app_alias_is_refused_by_name_when_started_and_when_named_in_a_command() {
    let Ok(local) = std::env::var("LOCALAPPDATA") else {
        logged("SKIPPED a_real_store_app_alias: LOCALAPPDATA is not set");
        return;
    };
    let store = PathBuf::from(local).join("Microsoft").join("WindowsApps");
    let mut aliases: Vec<PathBuf> = fs::read_dir(&store).map(|entries| entries.filter_map(Result::ok).map(|e| e.path()).collect())
        .unwrap_or_default();
    aliases.retain(|p| p.extension().is_some_and(|x| x.eq_ignore_ascii_case("exe")) && !p.is_file() && fs::symlink_metadata(p).is_ok());
    aliases.sort();
    let Some(alias) = aliases.first() else {
        logged(&format!("SKIPPED a_real_store_app_alias: no App Execution Alias in {}", store.display()));
        return;
    };
    let name = alias.file_stem().unwrap().to_string_lossy().to_ascii_lowercase();
    logged(&format!("a_real_store_app_alias: {} (is_file false, its own entry present)", alias.display()));
    let w = world("real-store-alias");
    let p = policy(&w, Level::ReadOnly);
    let mut with_alias = env();
    with_alias[0].1 = format!("{};{}", with_alias[0].1, store.display());
    let refused = start(&[name.clone(), "--version".to_string()], &p, &with_alias).err().map(|e| e.to_string()).unwrap_or_default();
    logged(&format!("a_real_store_app_alias started directly: {refused}"));
    assert!(refused.contains("Microsoft Store app alias") && refused.contains("--read"), "refused by name, not said missing: {refused}");
    let out = run(&format!("{RAN}{name} --version"), &p, &with_alias, Duration::from_secs(180)).unwrap();
    logged(&format!("a_real_store_app_alias in a command: exit {:#x}: {}", out.exit, out.output.trim()));
    assert!(RAN_SAID.iter().all(|said| out.output.contains(said)), "control: the script runs in the container: {}", out.output);
    assert!(out.exit != 0 && out.output.contains(&format!("{name} is a Microsoft Store app alias")) && out.output.contains("--read"),
            "the alias is named with the way out (exit {:#x}): {}", out.exit, out.output);
    release(&p.project);
}

/// A Store app alias as the file system sees it: an entry of `...\Microsoft\WindowsApps` that is a link no file check
/// can follow (here a symbolic link to a program under `C:\Program Files\WindowsApps` that cannot be opened, as the
/// real alias's target is closed to everyone but its package). `Path::is_file` is false on it: started directly it is
/// still found by its own entry and refused by name, never said missing; named in a command it is refused with the
/// reason. Skipped, by name in the job's log, only where this process may not make a symbolic link.
#[test]
fn a_store_app_alias_no_file_check_follows_is_refused_by_name_when_started_and_when_named_in_a_command() {
    let w = world("linked-store-alias");
    let store = w.root.join("Microsoft").join("WindowsApps");
    fs::create_dir_all(&store).unwrap();
    let alias = store.join("pythonlink.exe");
    let target = format!(r"{}\..\Program Files\WindowsApps\PythonSoftwareFoundation.Python\python.exe", system_root());
    if let Err(e) = std::os::windows::fs::symlink_file(&target, &alias) {
        logged(&format!("SKIPPED a_store_app_alias_no_file_check_follows: no symbolic link made here: {e}"));
        return;
    }
    assert!(!alias.is_file() && fs::symlink_metadata(&alias).is_ok(), "control: is_file cannot follow the alias, its entry is there");
    let p = policy(&w, Level::ReadOnly);
    let mut with_alias = env();
    with_alias[0].1 = format!("{};{}", with_alias[0].1, store.display());
    let refused = start(&["pythonlink".to_string(), "--version".to_string()], &p, &with_alias).err().map(|e| e.to_string()).unwrap_or_default();
    logged(&format!("a_store_app_alias_no_file_check_follows started directly: {refused}"));
    assert!(refused.contains("Microsoft Store app alias") && refused.contains("--read"), "refused by name, not said missing: {refused}");
    let out = run(&format!("{RAN}pythonlink --version"), &p, &with_alias, Duration::from_secs(180)).unwrap();
    logged(&format!("a_store_app_alias_no_file_check_follows in a command: exit {:#x}: {}", out.exit, out.output.trim()));
    assert!(RAN_SAID.iter().all(|said| out.output.contains(said)), "control: the script runs in the container: {}", out.output);
    assert!(out.exit != 0 && out.output.contains("pythonlink is a Microsoft Store app alias") && out.output.contains("--read"),
            "the alias is named with the way out (exit {:#x}): {}", out.exit, out.output);
    release(&p.project);
}
