//! The Windows driver: an AppContainer and a Job Object.
//! - `container`: the AppContainer of each level. A process in it has no capability: no network; and no file but
//!   those whose access list names the container — nothing of the home, so its secrets are out of reach unnamed.
//! - `acl`, `grants`: the policy as access lists. The project: read and run (read-only level) or modify (project
//!   level), inherited by everything in it; `.git` and `.nibux` (project level) and each secret file: cut out of
//!   that inheritance, the first two keeping read and run; each folder opened with `--read`: read and run. Made once
//!   for the life of the process, checked at each command, written in a ledger first and put back at the end.
//! - `spawn`, `job`, `pipe`: the process, created suspended in the container, put in a job, then let run.
//! - `shell`: the text of it all — a one-shot command is a Windows PowerShell 5.1 script, run after `prologue.ps1`.
//!
//! Not here in this version, each refused by name: the proxied network (a container reaches a local proxy only
//! with an administrator's loopback exemption) and the opened one.
pub(crate) mod shell;

/// The name of the container of `level`: fixed, one per level, per person.
pub(crate) fn container_name(level: crate::Level) -> &'static str {
    match level {
        crate::Level::ReadOnly => "nibux.sandbox.read-only",
        crate::Level::Project => "nibux.sandbox.project",
    }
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

    /// What confines a process on Windows: the container it is created in, and its hold on what the container was
    /// given of the project.
    pub(crate) struct Confinement {
        pub(crate) container: &'static container::Container,
        _hold: grants::Use,
    }

    /// The command line that runs what is `asked`, and the container it runs in, the container given what `policy`
    /// says. `env` is the child's environment: a program is found on ITS path.
    pub(crate) fn confine(asked: Asked<'_>, policy: &Policy, scratch: &Path, env: &[(String, String)]) -> Result<(Vec<String>, Confinement), SandboxError> {
        if policy.network != Network::Isolated {
            return Err(SandboxError::WindowsNetwork(policy.network));
        }
        let private = shell::plain(scratch);
        let argv = match asked {
            Asked::Line(script) => {
                let prologue = private.join("prologue.ps1");
                std::fs::write(&prologue, shell::PROLOGUE).map_err(|why| SandboxError::Access { path: prologue.clone(), why })?;
                shell::powershell(&system_root(), &prologue.to_string_lossy(), script)
            }
            Asked::Program(argv) => {
                let cwd = shell::plain(&policy.project);
                let program = shell::resolved(&argv[0], env, &cwd.to_string_lossy(), &|path| Path::new(path).is_file()).map_err(SandboxError::Spawn)?;
                std::iter::once(program).chain(argv[1..].iter().cloned()).collect()
            }
        };
        shell::command_line(&argv).map_err(SandboxError::Spawn)?;   // refused here, before anything is given on disk
        let container = container::of(policy.level).map_err(SandboxError::Spawn)?;
        // where Windows points the container's TEMP and TMP, under the LOCALAPPDATA given to it (`environment`)
        let temporary = shell::temporary(&private.to_string_lossy(), super::container_name(policy.level));
        std::fs::create_dir_all(&temporary).map_err(|why| SandboxError::Access { path: temporary.into(), why })?;
        let hold = grants::prepare(policy, container, scratch)?;
        Ok((argv, Confinement { container, _hold: hold }))
    }

    /// Where Windows is, as nibux's own environment says (PowerShell is started by its full path under it).
    fn system_root() -> String {
        std::env::var("SystemRoot").ok().filter(|root| !root.is_empty()).unwrap_or_else(|| r"C:\Windows".to_string())
    }
}
