//! The Windows driver: an AppContainer and a Job Object.
//! - `container`: the AppContainer of a project at a level - one per (project, level), named from the project's
//!   path (`container_name`). A process in it has no capability: no network; and no file but those whose access
//!   list names the container - nothing of the home, and nothing of any other project, given or not.
//! - `acl`, `grants`, `ledger`: the policy as access lists. The project: read and run (read-only level) or modify
//!   (project level), inherited by everything in it; `.git` and `.nibux` (project level) and each secret file: cut
//!   out of that inheritance first, the first two keeping read and run; each folder opened with `--read`: read and
//!   run. Made once for the life of the process, checked at each command, written in a ledger first and put back
//!   when the project is released or the process ends.
//! - `spawn`, `job`, `pipe`: the process, created suspended in the container, put in a job, then let run.
//! - `shell`: the text of it all - a one-shot command is a Windows PowerShell 5.1 script, run after `prologue.ps1`.
//!
//! Not here in this version, each refused by name: the proxied network (a container reaches a local proxy only
//! with an administrator's loopback exemption) and the opened one.
use crate::Level;
use std::path::Path;

pub(crate) mod shell;

/// What the name of every container of the sandbox starts with: a ledger naming another is not followed.
pub(crate) const CONTAINER_PREFIX: &str = "nibux.";

/// The name of the container of `project` at `level`: `nibux.<level>.<32 hex digits>`, the digits the start of the
/// SHA-256 of the project's path (its `\\?\` prefix taken off). The same project and level give the same name in
/// every process of the person (so a ledger names it, and a profile is found again); two projects never share one,
/// so an access list giving one project names a container no command of another project runs in. 48 characters at
/// most: Windows takes 64.
pub(crate) fn container_name(project: &Path, level: Level) -> String {
    let path = crate::named::windows_named(project);
    let digest = ring::digest::digest(&ring::digest::SHA256, path.as_os_str().as_encoded_bytes());
    let hex: String = digest.as_ref()[..16].iter().map(|byte| format!("{byte:02x}")).collect();
    let level = match level {
        Level::ReadOnly => "read-only",
        Level::Project => "project",
    };
    format!("{CONTAINER_PREFIX}{level}.{hex}")
}

#[cfg(windows)]
mod acl;
#[cfg(windows)]
mod container;
#[cfg(windows)]
mod grants;
#[cfg(windows)]
mod job;
#[cfg(windows)]
mod ledger;
#[cfg(windows)]
mod pipe;
#[cfg(windows)]
pub(crate) mod spawn;

#[cfg(windows)]
pub(crate) use driver::{confine, Confinement};
#[cfg(windows)]
pub(crate) use grants::{entries, list, release};

#[cfg(windows)]
mod driver {
    use super::{container, grants, shell};
    use crate::{Asked, Network, Policy, SandboxError};
    use std::path::Path;
    use std::sync::Arc;

    /// What confines a process on Windows: the container it is created in, and its hold on what the container was
    /// given of the project.
    pub(crate) struct Confinement {
        pub(crate) container: Arc<container::Container>,
        _hold: grants::Use,
    }

    /// The command line that runs what is `asked`, and the container it runs in, the container given what `policy`
    /// says. `env` is the child's environment: a program is found on ITS path.
    pub(crate) fn confine(asked: Asked<'_>, policy: &Policy, scratch: &Path, env: &[(String, String)]) -> Result<(Vec<String>, Confinement), SandboxError> {
        if policy.network != Network::Isolated {
            return Err(SandboxError::WindowsNetwork(policy.network));
        }
        let private = crate::named::windows_named(scratch);
        let argv = match asked {
            Asked::Line(script) => {
                let prologue = private.join("prologue.ps1");
                std::fs::write(&prologue, shell::PROLOGUE).map_err(|why| SandboxError::Access { path: prologue.clone(), why })?;
                shell::powershell(&system_root(), &prologue.to_string_lossy(), script)
            }
            Asked::Program(argv) => {
                let cwd = crate::named::windows_named(&policy.project);
                // a Store app alias is a link the file system will not open from here: found by its own entry, so that
                // it is refused by name (`shell::store_alias_refusal`) rather than said missing
                let present = |path: &str| Path::new(path).is_file()
                    || path.rsplit_once('\\').is_some_and(|(folder, _)| shell::is_store_alias_folder(folder)) && std::fs::symlink_metadata(path).is_ok();
                let program = shell::resolved(&argv[0], env, &cwd.to_string_lossy(), &present).map_err(SandboxError::Spawn)?;
                std::iter::once(program).chain(argv[1..].iter().cloned()).collect()
            }
        };
        shell::command_line(&argv).map_err(SandboxError::Spawn)?;   // refused here, before anything is given on disk
        // where Windows points the container's TEMP and TMP, under the LOCALAPPDATA given to it (`environment`)
        let temporary = shell::temporary(&private.to_string_lossy(), &super::container_name(&policy.project, policy.level));
        std::fs::create_dir_all(&temporary).map_err(|why| SandboxError::Access { path: temporary.into(), why })?;
        let (container, hold) = grants::prepare(policy, scratch)?;
        Ok((argv, Confinement { container, _hold: hold }))
    }

    /// Where Windows is, as nibux's own environment says (PowerShell is started by its full path under it).
    fn system_root() -> String {
        std::env::var("SystemRoot").ok().filter(|root| !root.is_empty()).unwrap_or_else(|| r"C:\Windows".to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn each_project_at_each_level_has_a_container_of_its_own_always_named_the_same() {
        let (a, b) = (PathBuf::from(r"C:\work\a"), PathBuf::from(r"C:\work\b"));
        let names = [container_name(&a, Level::Project), container_name(&a, Level::ReadOnly), container_name(&b, Level::Project),
                     container_name(&b, Level::ReadOnly)];
        for (i, name) in names.iter().enumerate() {
            assert!(names[i + 1..].iter().all(|other| other != name), "two projects or two levels share a container: {names:?}");
            assert!(name.starts_with(CONTAINER_PREFIX) && name.len() <= 64, "{name}");
            assert!(name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '.' || c == '-'), "{name}");
        }
        assert!(names[0].starts_with("nibux.project.") && names[1].starts_with("nibux.read-only."), "{names:?}");
        assert_eq!(container_name(&a, Level::Project), names[0], "the same project and level, the same name");
        assert_eq!(container_name(Path::new(r"\\?\C:\work\a"), Level::Project), names[0], "with or without the prefix canonicalize gives");
    }
}
