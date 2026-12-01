//! The Linux driver: the policy as a bubblewrap (`bwrap`) argument list (design page §20). Mounts are applied in
//! order, a later one lying over an earlier one: the order below is the policy, as the rules' order is in Seatbelt.
//! `argv` is pure (what exists on disk is gathered first by `gather`), so it is tested on any system.
use crate::{Level, Network, Policy};
use std::path::{Path, PathBuf};

pub(crate) const BWRAP: &str = "/usr/bin/bwrap";

/// The names of the project's secret files — the same as Seatbelt's expressions over one path component
/// (`policy::PROJECT_SECRETS`): `.env` and `.env.<anything>`, `<anything>.pem`, `id_<anything>`.
pub(crate) fn is_secret_name(name: &str) -> bool {
    // in any case: Windows and macOS name `.ENV` and `.env` the same file (on Linux this only hides more)
    let name = name.to_lowercase();
    name == ".env" || name.starts_with(".env.") || (name.ends_with(".pem") && name.len() > 4) || (name.starts_with("id_") && name.len() > 3)
}

/// What exists on disk, read before each command: the paths a mount needs to exist to be mounted over.
#[derive(Debug, Default, Clone, PartialEq)]
pub(crate) struct Found {
    /// The home's secrets that exist: (path, is a directory).
    pub(crate) home_secrets: Vec<(PathBuf, bool)>,
    /// The person's folders under the home that exist: (path, is a directory).
    pub(crate) personal: Vec<(PathBuf, bool)>,
    /// The project's read-only directories that exist (`.git`, `.nibux`).
    pub(crate) read_only: Vec<PathBuf>,
    /// The project's files whose name is a secret's.
    pub(crate) secret_files: Vec<PathBuf>,
}

/// Look at the disk for what `argv` must mount over.
pub(crate) fn gather(policy: &Policy) -> Found {
    let home_secrets = policy.home_secrets.iter().map(|s| policy.home.join(s))
        .filter_map(|p| std::fs::symlink_metadata(&p).ok().map(|m| (p, m.is_dir()))).collect();
    let read_only = policy.project_read_only.iter().map(|n| policy.project.join(n)).filter(|p| p.exists()).collect();
    Found { home_secrets, personal: policy.personal_found(), read_only, secret_files: secret_files(&policy.project) }
}

/// The files of `project` whose name is a secret's, as they are now: looked for again before each command, on
/// every system that hides them one by one (a secret file made during the session is hidden from the next command).
pub(crate) fn secret_files(project: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    walk(project, &mut found);
    found
}

/// The project's files whose name is a secret's; `.git` is not walked (read-only already, and large).
fn walk(dir: &Path, found: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        let Ok(kind) = entry.file_type() else { continue };
        if kind.is_dir() && name != ".git" {
            walk(&entry.path(), found);
        } else if !kind.is_dir() && is_secret_name(&name) {
            found.push(entry.path());
        }
    }
}

/// The command line that runs `command` confined by `policy`, given what exists on disk.
pub(crate) fn argv(command: &str, policy: &Policy, scratch: &Path, found: &Found) -> Vec<String> {
    let mut a: Vec<String> = [BWRAP, "--die-with-parent", "--new-session", "--unshare-pid", "--ro-bind", "/", "/",
                              "--dev", "/dev", "--proc", "/proc"].iter().map(|s| s.to_string()).collect();
    let hide = |a: &mut Vec<String>, (path, is_dir): &(PathBuf, bool)| {
        if *is_dir { tmpfs(a, path) } else { bind(a, "--ro-bind", Path::new("/dev/null"), path) }
    };
    if policy.network.reaches_out() {
        tmpfs(&mut a, &policy.home);                             // the home unreadable (network open: data could leave)
    } else {
        found.personal.iter().for_each(|p| hide(&mut a, p));     // the person's folders unreadable
    }
    for folder in policy.reopened() {                            // the project and the opened folders, laid back
        bind(&mut a, "--ro-bind", &folder, &folder);             // over whatever hid them (a personal folder, the home)
    }
    found.home_secrets.iter().for_each(|s| hide(&mut a, s));     // last: an opened folder never shows a secret
    bind(&mut a, "--bind", scratch, scratch);
    if policy.level == Level::Project {
        bind(&mut a, "--bind", &policy.project, &policy.project);
        for dir in &found.read_only {
            bind(&mut a, "--ro-bind", dir, dir);
        }
    }
    for file in &found.secret_files {
        bind(&mut a, "--ro-bind", Path::new("/dev/null"), file);
    }
    if policy.network != Network::Open {
        a.push("--unshare-net".to_string());               // isolated, or proxied: then only the bridge reaches out
    }
    let proxy = match (policy.network, &policy.proxy) {
        (Network::Proxy, Some(place)) => Some(place),
        _ => None,
    };
    if let Some(place) = proxy {
        // the proxy's socket and the bridge's binary, laid over whatever hid them (the home)
        bind(&mut a, "--bind", &place.socket, &place.socket);
        bind(&mut a, "--ro-bind", &place.bridge, &place.bridge);
    }
    a.extend(["--chdir".to_string(), show(&policy.project)]);
    if let Some(place) = proxy {
        // the command runs under the bridge: it listens on this namespace's 127.0.0.1:<port> and passes each
        // connection to the proxy's socket (design page §22)
        a.extend([show(&place.bridge), "__bridge".to_string(), show(&place.socket), place.port.to_string(), "--".to_string()]);
    }
    a.extend(["/bin/sh".to_string(), "-c".to_string(), command.to_string()]);
    a
}

fn bind(a: &mut Vec<String>, how: &str, from: &Path, to: &Path) {
    a.extend([how.to_string(), show(from), show(to)]);
}

fn tmpfs(a: &mut Vec<String>, at: &Path) {
    a.extend(["--tmpfs".to_string(), show(at)]);
}

fn show(p: &Path) -> String {
    p.display().to_string()
}

#[cfg(test)]
mod names {
    /// Windows and macOS name files without regard to case: `.ENV` is the same file as `.env` there.
    #[test]
    fn a_secret_files_name_is_known_in_any_case() {
        for name in [".ENV", ".Env.local", "KEY.PEM", "Server.Pem", "ID_RSA", "Id_ed25519"] {
            assert!(super::is_secret_name(name), "{name}");
        }
        for name in ["environment", "pem", "id_", "readme.md"] {
            assert!(!super::is_secret_name(name), "{name}");
        }
    }
}

#[cfg(test)]
mod tests {
    //! The argument list for each level and network setting, and what is gathered on disk: card-less, any system.
    use super::*;

    fn policy(level: Level, network: Network) -> Policy {
        Policy::new(Path::new("/work/p"), Path::new("/home/u"), level, network)
    }

    fn found() -> Found {
        Found { home_secrets: vec![(PathBuf::from("/home/u/.ssh"), true), (PathBuf::from("/home/u/.netrc"), false)], personal: vec![],
                read_only: vec![PathBuf::from("/work/p/.git")], secret_files: vec![PathBuf::from("/work/p/.env")] }
    }

    fn pos(a: &[String], seq: &[&str]) -> Option<usize> {
        a.windows(seq.len()).position(|w| w.iter().zip(seq).all(|(x, y)| x == y))
    }

    #[test]
    fn the_project_level_writes_the_project_but_never_git_and_the_network_is_cut() {
        let a = argv("make", &policy(Level::Project, Network::Isolated), Path::new("/tmp/s"), &found());
        let project = pos(&a, &["--bind", "/work/p", "/work/p"]).expect("the project writable");
        let git = pos(&a, &["--ro-bind", "/work/p/.git", "/work/p/.git"]).expect(".git read-only");
        assert!(git > project, "the read-only bind lies over the project's: {a:?}");
        assert!(pos(&a, &["--bind", "/tmp/s", "/tmp/s"]).is_some() && pos(&a, &["--unshare-net"]).is_some());
        assert!(pos(&a, &["--tmpfs", "/home/u/.ssh"]).is_some() && pos(&a, &["--ro-bind", "/dev/null", "/home/u/.netrc"]).is_some());
        assert!(pos(&a, &["--ro-bind", "/dev/null", "/work/p/.env"]).is_some(), "a secret file hidden");
        assert_eq!(&a[..4], &[BWRAP, "--die-with-parent", "--new-session", "--unshare-pid"]);
        assert_eq!(&a[a.len() - 5..], &["--chdir", "/work/p", "/bin/sh", "-c", "make"]);
    }

    #[test]
    fn the_read_only_level_writes_only_its_scratch_directory() {
        let a = argv("ls", &policy(Level::ReadOnly, Network::Isolated), Path::new("/tmp/s"), &found());
        assert!(pos(&a, &["--bind", "/work/p", "/work/p"]).is_none(), "{a:?}");
        assert!(pos(&a, &["--bind", "/tmp/s", "/tmp/s"]).is_some());
    }

    #[test]
    fn with_the_network_open_the_home_is_hidden_and_the_project_shown_again() {
        let a = argv("curl x", &policy(Level::Project, Network::Open), Path::new("/tmp/s"), &found());
        let home = pos(&a, &["--tmpfs", "/home/u"]).expect("the home hidden");
        assert!(pos(&a, &["--ro-bind", "/work/p", "/work/p"]).is_some_and(|p| p > home), "{a:?}");
        assert!(pos(&a, &["--unshare-net"]).is_none());
    }

    #[test]
    fn the_persons_folders_are_hidden_the_project_and_opened_folders_laid_back_and_the_secrets_last() {
        let mut f = found();
        f.personal = vec![(PathBuf::from("/home/u/Downloads"), true), (PathBuf::from("/home/u/Documents"), true)];
        let p = Policy::new(Path::new("/home/u/Documents/work"), Path::new("/home/u"), Level::ReadOnly, Network::Isolated)
            .with_opened(&[PathBuf::from("/home/u")]);
        let a = argv("ls", &p, Path::new("/tmp/s"), &f);
        let docs = pos(&a, &["--tmpfs", "/home/u/Documents"]).expect("Documents hidden");
        assert!(pos(&a, &["--tmpfs", "/home/u/Downloads"]).is_some(), "Downloads hidden: {a:?}");
        let project = pos(&a, &["--ro-bind", "/home/u/Documents/work", "/home/u/Documents/work"]).expect("the project laid back");
        let opened = pos(&a, &["--ro-bind", "/home/u", "/home/u"]).expect("the opened folder laid back");
        let ssh = pos(&a, &["--tmpfs", "/home/u/.ssh"]).expect("the secret hidden");
        assert!(docs < project && project < ssh && opened < ssh, "hide, lay back, then the secrets last: {a:?}");
    }

    #[test]
    fn the_secret_names_are_seatbelts() {
        // policy::PROJECT_SECRETS: \.env(\.[^/]*)? , [^/]*\.pem , id_[^/]* in any case — over one whole path component
        for yes in [".env", ".env.local", "key.pem", "id_rsa", "id_ed25519.pub"] {
            assert!(is_secret_name(yes), "{yes}");
        }
        for no in ["env", ".envrc", "a.env", "pem", ".pem.bak", "my_id", "id_"] {
            assert!(!is_secret_name(no), "{no}");
        }
    }

    #[test]
    fn a_proxied_command_runs_under_the_bridge_with_the_socket_and_no_other_network() {
        let place = crate::ProxyPlace { port: 8123, socket: PathBuf::from("/run/n/proxy.sock"), bridge: PathBuf::from("/home/u/bin/nibux") };
        let p = policy(Level::Project, Network::Isolated).with_proxy(place);
        let a = argv("pip install x", &p, Path::new("/tmp/s"), &found());
        assert!(pos(&a, &["--unshare-net"]).is_some(), "its own network: only the bridge reaches out");
        assert!(pos(&a, &["--bind", "/work/p", "/work/p"]).is_some(), "the project stays writable: {a:?}");
        let home = pos(&a, &["--tmpfs", "/home/u"]).expect("the home hidden: data could leave");
        assert!(pos(&a, &["--ro-bind", "/home/u/bin/nibux", "/home/u/bin/nibux"]).is_some_and(|b| b > home), "the bridge shown again");
        assert!(pos(&a, &["--bind", "/run/n/proxy.sock", "/run/n/proxy.sock"]).is_some());
        assert_eq!(&a[a.len() - 10..], &["--chdir", "/work/p", "/home/u/bin/nibux", "__bridge", "/run/n/proxy.sock", "8123", "--",
                                         "/bin/sh", "-c", "pip install x"]);
    }

    #[test]
    fn what_is_gathered_is_what_exists() {
        let root = std::env::temp_dir().join(format!("nibux-bwrap-{}", std::process::id()));
        let (p, h) = (root.join("p"), root.join("h"));
        for d in [p.join(".git/keys"), p.join("src"), h.join(".ssh")] {
            std::fs::create_dir_all(d).unwrap();
        }
        for f in [p.join(".env"), p.join("src/key.pem"), p.join(".git/keys/id_rsa"), p.join("src/main.rs"), h.join(".netrc")] {
            std::fs::write(f, "x").unwrap();
        }
        let got = gather(&Policy::new(&p, &h, Level::Project, Network::Isolated));
        let p = p.canonicalize().unwrap();
        let mut files = got.secret_files.clone();
        files.sort();
        assert_eq!(files, [p.join(".env"), p.join("src/key.pem")], ".git is not walked");
        assert_eq!(got.read_only, [p.join(".git")], ".nibux does not exist here");
        let h = h.canonicalize().unwrap();
        assert!(got.home_secrets.contains(&(h.join(".ssh"), true)) && got.home_secrets.contains(&(h.join(".netrc"), false)));
        assert_eq!(got.home_secrets.len(), 2, "only what exists");
        let _ = std::fs::remove_dir_all(&root);
    }
}
