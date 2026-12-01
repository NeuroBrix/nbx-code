//! The AppContainers commands run in: one per project and level (`super::container_name`). A process started in
//! one holds no capability, so Windows gives it no network; and it reaches a file only where the file's access list
//! names the container (or every container, as the system's own folders do). One per level, because the access a
//! project gives is the level: a command at the read-only level must not find the entry of the project level. One
//! per project, because an entry naming a container is all a command needs to reach a file: a container shared by
//! two projects would let a command of one write into the other.
//!
//! A container's identifier (a SID) is a function of its name alone. Windows creates a process in it only once a
//! profile of that name is registered for the person (it names the container's folders after it), and keeps the
//! profile in the registry until it is deleted: so the profile is registered when the project is given
//! (`register`) and deleted when it is put back (`unregister`), and the ledger lists it in between (`ledger`).
use std::io;
use windows_sys::Win32::Security::Isolation::{CreateAppContainerProfile, DeleteAppContainerProfile, DeriveAppContainerSidFromAppContainerName};
use windows_sys::Win32::Security::{FreeSid, PSID};

/// A container: its name and its identifier.
pub(crate) struct Container {
    name: String,
    sid: PSID,
}

// SAFETY: the SID is memory this value alone owns, never written after it is made, freed once when it is dropped
unsafe impl Send for Container {}
// SAFETY: as above: shared reads of memory nothing writes
unsafe impl Sync for Container {}

impl Drop for Container {
    fn drop(&mut self) {
        // SAFETY: the SID `DeriveAppContainerSidFromAppContainerName` gave, freed once
        unsafe { FreeSid(self.sid) };
    }
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

impl Container {
    /// The container named `name`, its identifier derived from the name (nothing is registered by this).
    pub(crate) fn named(name: &str) -> io::Result<Container> {
        let wide = wide(name);
        let mut sid: PSID = std::ptr::null_mut();
        // SAFETY: a NUL-ended string that outlives the call, and a valid place for the SID
        let derived = unsafe { DeriveAppContainerSidFromAppContainerName(wide.as_ptr(), &mut sid) };
        if derived < 0 || sid.is_null() {
            return Err(io::Error::other(format!("the AppContainer {name} could not be named (0x{derived:08x})")));
        }
        Ok(Container { name: name.to_string(), sid })
    }

    pub(crate) fn sid(&self) -> PSID {
        self.sid
    }

    pub(crate) fn name(&self) -> &str {
        &self.name
    }

    /// Its profile registered for this person, if it is not already. One that cannot be registered is not refused
    /// here: Windows then refuses to create the process, and the command is refused by name there.
    pub(crate) fn register(&self) {
        let name = wide(&self.name);
        let description = wide("Commands NBX Code runs, confined to one project");
        let mut sid: PSID = std::ptr::null_mut();
        // SAFETY: three NUL-ended strings that outlive the call, no capability, and a valid place for the SID
        let created = unsafe { CreateAppContainerProfile(name.as_ptr(), name.as_ptr(), description.as_ptr(), std::ptr::null(), 0, &mut sid) };
        if created >= 0 && !sid.is_null() {
            // SAFETY: the SID the call just allocated; this value keeps its own copy
            unsafe { FreeSid(sid) };
        }
    }
}

/// Delete the profile named `name` for this person, if it is registered: its registry entries and its folders.
pub(crate) fn unregister(name: &str) {
    let wide = wide(name);
    // SAFETY: a NUL-ended string that outlives the call
    unsafe { DeleteAppContainerProfile(wide.as_ptr()) };
}

impl std::fmt::Debug for Container {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.name)
    }
}
