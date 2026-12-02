//! The policy: data only. What a command may write, read and reach.
//!
//! There is no level that means "no sandbox": every level is a profile the operating system enforces. The third
//! level of the design (`Host`: allowed to act on the machine, with its guards) is NOT in this build — design page §9.
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    /// Writes only in the private temporary directory.
    ReadOnly,
    /// Writes in the project too, never in `.git` nor `.nibux`.
    Project,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Network {
    Isolated,
    Open,
    /// Only through nibux's local proxy and its allow-list (design page §22): `Policy::proxy` says where it listens.
    Proxy,
}

impl Network {
    /// Whether a command can reach anything outside the machine (then the home is hidden from it: data could leave).
    pub fn reaches_out(self) -> bool {
        self != Network::Isolated
    }
}

/// Where the session's proxy listens, and the binary that bridges it into a Linux sandbox's own network.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProxyPlace {
    pub port: u16,
    pub socket: PathBuf,
    pub bridge: PathBuf,
}

/// A variable whose NAME contains one of these (any case) is removed from the child's environment.
const SECRET_PATTERNS: [&str; 9] = ["KEY", "TOKEN", "SECRET", "PASSWORD", "PASSWD", "CREDENTIAL", "AUTH", "COOKIE", "PRIVATE"];

/// Under the home, never readable (below the full-access level): where credentials live, on every system (a name
/// absent on this machine is skipped): Unix's dot folders, macOS's keychains, and on Windows the folders the same
/// tools use under `AppData` with the system's own credential stores, vault and DPAPI keys, PowerShell's secret
/// store; git's credential store, Azure, Vault, Terraform, cargo's registry token, PostgreSQL's password file, and
/// Firefox's profiles (its saved logins) on the three systems.
/// nibux's own files under `~/.nibux/` are on it too: `mcp.json` may hold a server's `Authorization` header, `hooks.json`
/// and `trusted.json` say what runs and what is trusted, `hub.json` holds the person's hub token.
const HOME_SECRETS: [&str; 37] = [".ssh", ".aws", ".gnupg", ".netrc", ".config/gh", ".config/gcloud", ".docker", ".kube",
                                  ".npmrc", ".pypirc", "Library/Keychains",
                                  ".git-credentials", ".config/git/credentials", ".azure", ".vault-token", ".terraform.d",
                                  "AppData/Roaming/GitHub CLI", "AppData/Roaming/gcloud", "AppData/Roaming/gnupg",
                                  "AppData/Roaming/Microsoft/Credentials", "AppData/Local/Microsoft/Credentials",
                                  "AppData/Roaming/Microsoft/Protect", "AppData/Roaming/NuGet",
                                  ".cargo/credentials", ".cargo/credentials.toml", ".pgpass", ".mozilla",
                                  "Library/Application Support/Firefox", "AppData/Roaming/Mozilla",
                                  "AppData/Local/Microsoft/Vault", "AppData/Roaming/Microsoft/Vault",
                                  "AppData/Local/Microsoft/PowerShell/secretmanagement",
                                  ".nibux/mcp.json", ".nibux/hooks.json", ".nibux/trusted.json", ".nibux/settings.json",
                                  ".nibux/hub.json"];

/// Under the home, never readable unless the person opens one (`with_opened`): the person's own files (documents,
/// downloads, photos, mail, messages, the trash). macOS and Linux names; a name absent on this machine is skipped.
/// The rule of 2026-11-12: a coding agent reads the project, never the person's files by default.
const HOME_PERSONAL: [&str; 15] = ["Desktop", "Documents", "Downloads", "Pictures", "Movies", "Music", "Videos", "Public",
                                   ".Trash", ".local/share/Trash", "Library/Mail", "Library/Messages",
                                   "Library/Mobile Documents", "Library/Photos", "Library/CloudStorage"];

/// Inside the project, never readable (below the full-access level): file NAMES that hold secrets, as regular
/// expressions over one path component.
/// In any case (Windows and macOS name `.ENV` and `.env` the same file), spelt with classes so every regular-expression
/// dialect reads it the same.
const PROJECT_SECRETS: [&str; 3] = [r"\.[eE][nN][vV](\.[^/]*)?", r"[^/]*\.[pP][eE][mM]", r"[iI][dD]_[^/]*"];

/// Inside the project, never writable: git's own state, and nibux's (its journal and its permission rules).
const PROJECT_READ_ONLY: [&str; 2] = [".git", ".nibux"];

/// Whether `path` (links resolved), read from under `root`, is a secret the sandbox never lets a command read: under
/// one of the home's `HOME_SECRETS`, or with a part below `root` named as one of them or as a project's secret file
/// (`PROJECT_SECRETS`). For a reader outside the sandbox (the instruction files, brick 16): one list, this one.
pub fn is_secret_path(home: &Path, root: &Path, path: &Path) -> bool {
    let parts: Vec<&std::ffi::OsStr> = path.strip_prefix(root).unwrap_or(path).iter().collect();
    let named = |secret: &str| {
        let want: Vec<&std::ffi::OsStr> = Path::new(secret).iter().collect();
        parts.windows(want.len()).any(|w| w == want.as_slice())
    };
    HOME_SECRETS.iter().any(|s| path.starts_with(home.join(s)) || named(s))
        || parts.iter().any(|p| crate::bwrap::is_secret_name(&p.to_string_lossy()))
}

#[derive(Debug, Clone)]
pub struct Policy {
    pub level: Level,
    pub network: Network,
    /// The project's directory, as the file system names it (symlinks resolved).
    pub project: PathBuf,
    pub home: PathBuf,
    pub secret_patterns: Vec<String>,
    pub home_secrets: Vec<String>,
    /// The person's folders under the home, hidden from reading (`HOME_PERSONAL`).
    pub home_personal: Vec<String>,
    /// Folders the person opened for reading (`--read`), symlinks resolved: readable even inside a personal folder.
    pub opened: Vec<PathBuf>,
    pub project_secrets: Vec<String>,
    pub project_read_only: Vec<String>,
    /// Set with `Network::Proxy` (`with_proxy`).
    pub proxy: Option<ProxyPlace>,
}

impl Policy {
    pub fn new(project: &Path, home: &Path, level: Level, network: Network) -> Policy {
        let own = |items: &[&str]| items.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        Policy {
            level,
            network,
            project: project.canonicalize().unwrap_or_else(|_| project.to_path_buf()),
            home: home.canonicalize().unwrap_or_else(|_| home.to_path_buf()),
            secret_patterns: own(&SECRET_PATTERNS),
            home_secrets: own(&HOME_SECRETS),
            home_personal: own(&HOME_PERSONAL),
            opened: Vec::new(),
            project_secrets: own(&PROJECT_SECRETS),
            project_read_only: own(&PROJECT_READ_ONLY),
            proxy: None,
        }
    }

    /// The network only through the session's proxy at `place`.
    pub fn with_proxy(mut self, place: ProxyPlace) -> Policy {
        self.network = Network::Proxy;
        self.proxy = Some(place);
        self
    }

    /// Open these folders for reading (the person's `--read`), personal or not; a secret stays unreadable.
    pub fn with_opened(mut self, folders: &[PathBuf]) -> Policy {
        self.opened = folders.iter().map(|f| f.canonicalize().unwrap_or_else(|_| f.clone())).collect();
        self
    }

    /// The personal folders that exist, as paths: (path, is a directory).
    pub fn personal_found(&self) -> Vec<(PathBuf, bool)> {
        self.home_personal.iter().map(|s| self.home.join(s))
            .filter_map(|p| std::fs::symlink_metadata(&p).ok().map(|m| (p, m.is_dir()))).collect()
    }

    /// What is readable again after the personal folders are hidden: the project and the opened folders.
    pub fn reopened(&self) -> Vec<PathBuf> {
        std::iter::once(self.project.clone()).chain(self.opened.iter().cloned()).collect()
    }

    /// Whether a variable of this name is removed from the child's environment.
    pub fn strips(&self, name: &str) -> bool {
        let upper = name.to_uppercase();
        self.secret_patterns.iter().any(|p| upper.contains(p.as_str()))
    }
}

#[cfg(test)]
mod secrets {
    use super::is_secret_path;
    use std::path::Path;

    /// Where the usual tools keep a person's credentials on Windows (under the profile, `AppData\\Roaming` and the
    /// profile's root), and the git credential store on every system: each a secret of the home.
    #[test]
    fn the_credential_stores_of_windows_and_git_are_secrets_of_the_home() {
        let (home, project) = (Path::new("/h"), Path::new("/p"));
        for place in ["AppData/Roaming/GitHub CLI/hosts.yml", "AppData/Roaming/gcloud/credentials.db",
                      "AppData/Roaming/gnupg/private-keys-v1.d/k.key", "AppData/Roaming/Microsoft/Credentials/c",
                      "AppData/Local/Microsoft/Credentials/c", "AppData/Roaming/Microsoft/Protect/k",
                      "AppData/Roaming/NuGet/NuGet.Config", ".azure/msal_token_cache.json", ".git-credentials",
                      ".config/git/credentials", ".vault-token", ".terraform.d/credentials.tfrc.json"] {
            assert!(is_secret_path(home, project, &home.join(place)), "~/{place}");
        }
    }

    /// More places credentials are kept: cargo's registry token, PostgreSQL's password file, Firefox's saved logins
    /// (its profiles on the three systems), the Windows vault and PowerShell's secret store.
    #[test]
    fn more_credential_stores_are_secrets_of_the_home() {
        let (home, project) = (Path::new("/h"), Path::new("/p"));
        for place in [".cargo/credentials", ".cargo/credentials.toml", ".pgpass", ".mozilla/firefox/x.default/logins.json",
                      "Library/Application Support/Firefox/Profiles/x/key4.db", "AppData/Roaming/Mozilla/Firefox/Profiles/x/logins.json",
                      "AppData/Local/Microsoft/Vault/v", "AppData/Roaming/Microsoft/Vault/v",
                      "AppData/Local/Microsoft/PowerShell/secretmanagement/localstore/s"] {
            assert!(is_secret_path(home, project, &home.join(place)), "~/{place}");
        }
    }

    /// The person's settings file may hold the proxy's credentials: as hidden as their MCP and hook files.
    #[test]
    fn the_persons_settings_file_is_a_secret_as_their_mcp_and_hooks_files_are() {
        let (home, project) = (Path::new("/h"), Path::new("/p"));
        for file in ["settings.json", "mcp.json", "hooks.json", "trusted.json"] {
            assert!(is_secret_path(home, project, &home.join(".nibux").join(file)), "~/.nibux/{file}");
        }
    }

    /// The person's hub token (`nibux login`) is theirs: no command reads it, whatever the level.
    #[test]
    fn the_persons_hub_token_file_is_a_secret() {
        let (home, project) = (Path::new("/h"), Path::new("/p"));
        assert!(is_secret_path(home, project, &home.join(".nibux").join("hub.json")), "~/.nibux/hub.json");
        assert!(!is_secret_path(home, project, &home.join(".nibux").join("sessions")), "not every file of ~/.nibux");
    }
}
