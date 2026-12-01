//! The AppContainers commands run in: one per level, per person, under a fixed name. A process started in one holds
//! no capability, so Windows gives it no network; and it reaches a file only where the file's access list names the
//! container (or every container, as the system's own folders do). One container per level, because the access a
//! project gives is the level: a command at the read-only level must not find the entry of the project level.
use crate::Level;
use std::sync::OnceLock;
use windows_sys::Win32::Security::Isolation::{CreateAppContainerProfile, DeriveAppContainerSidFromAppContainerName};
use windows_sys::Win32::Security::PSID;

/// A container: its name and its identifier (a SID), which lives as long as the process.
pub(crate) struct Container {
    name: &'static str,
    sid: PSID,
}

// SAFETY: the SID is memory this value alone owns, never written after it is made and never freed (a static holds it)
unsafe impl Send for Container {}
// SAFETY: as above: shared reads of memory nothing writes
unsafe impl Sync for Container {}

static READ_ONLY: OnceLock<Result<Container, String>> = OnceLock::new();
static PROJECT: OnceLock<Result<Container, String>> = OnceLock::new();

impl Container {
    pub(crate) fn sid(&self) -> PSID {
        self.sid
    }
}

/// The container of `level`, made at its first use.
pub(crate) fn of(level: Level) -> Result<&'static Container, String> {
    let (cell, name) = match level {
        Level::ReadOnly => (&READ_ONLY, "nibux.sandbox.read-only"),
        Level::Project => (&PROJECT, "nibux.sandbox.project"),
    };
    cell.get_or_init(|| made(name)).as_ref().map_err(String::clone)
}

/// Every container of the sandbox that could be had: what an access list is cleaned of.
pub(crate) fn all() -> Vec<&'static Container> {
    [Level::ReadOnly, Level::Project].into_iter().filter_map(|level| of(level).ok()).collect()
}

/// The profile registered for this person, or, when it is there already (or cannot be registered), its identifier
/// alone: the identifier is a function of the name, and a process starts in a container by its identifier.
fn made(name: &'static str) -> Result<Container, String> {
    let wide: Vec<u16> = name.encode_utf16().chain([0]).collect();
    let description: Vec<u16> = "Commands NBX Code runs, confined".encode_utf16().chain([0]).collect();
    let mut sid: PSID = std::ptr::null_mut();
    // SAFETY: three NUL-ended strings that outlive the call, no capability, and a valid place for the SID
    let created = unsafe { CreateAppContainerProfile(wide.as_ptr(), wide.as_ptr(), description.as_ptr(), std::ptr::null(), 0, &mut sid) };
    if created >= 0 && !sid.is_null() {
        return Ok(Container { name, sid });
    }
    // SAFETY: a NUL-ended string that outlives the call, and a valid place for the SID
    let derived = unsafe { DeriveAppContainerSidFromAppContainerName(wide.as_ptr(), &mut sid) };
    if derived >= 0 && !sid.is_null() {
        return Ok(Container { name, sid });
    }
    Err(format!("the AppContainer {name} could neither be registered (0x{created:08x}) nor named (0x{derived:08x})"))
}

impl std::fmt::Debug for Container {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.name)
    }
}
