//! A file's access list (its DACL), read and rewritten for the sandbox's containers. A container reaches a file
//! only where an entry names it: an `Allow` entry on the project opens it, a `Deny` entry before it closes a part
//! (`.git`, a secret file). On a folder an entry is inheritable: Windows carries it to everything beneath, and takes
//! it back from there when it is removed (that walk of the tree is the cost of a grant).
//!
//! The list is rebuilt entry by entry rather than through `SetEntriesInAclW`: that call merges an entry with the
//! trustee's other ones by rules of its own, and its "revoke" leaves the deny entries behind.
use std::ffi::c_void;
use std::io;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use windows_sys::Win32::Foundation::LocalFree;
use windows_sys::Win32::Security::Authorization::{GetNamedSecurityInfoW, SetNamedSecurityInfoW, SE_FILE_OBJECT};
use windows_sys::Win32::Security::{
    AddAccessAllowedAceEx, AddAccessDeniedAceEx, AddAce, EqualSid, GetAce, GetLengthSid, InitializeAcl, ACCESS_ALLOWED_ACE, ACL,
    CONTAINER_INHERIT_ACE, DACL_SECURITY_INFORMATION, INHERITED_ACE, OBJECT_INHERIT_ACE, PSECURITY_DESCRIPTOR, PSID,
};
use windows_sys::Win32::Storage::FileSystem::{
    DELETE, FILE_ALL_ACCESS, FILE_APPEND_DATA, FILE_DELETE_CHILD, FILE_GENERIC_EXECUTE, FILE_GENERIC_READ, FILE_GENERIC_WRITE,
    FILE_WRITE_ATTRIBUTES, FILE_WRITE_DATA, FILE_WRITE_EA, WRITE_DAC, WRITE_OWNER,
};

/// Read, list and run.
pub(crate) const READ: u32 = FILE_GENERIC_READ | FILE_GENERIC_EXECUTE;
/// Read and write, make and remove — each thing by its own right to be deleted, not by its folder's
/// (`FILE_DELETE_CHILD` is left out): so a deny entry on `.git` is not undone by a right on the project.
pub(crate) const MODIFY: u32 = READ | FILE_GENERIC_WRITE | DELETE;
/// The private temporary directory: everything, removing what lies in it too.
pub(crate) const OWN: u32 = MODIFY | FILE_DELETE_CHILD;
/// Every way to change a thing or what is beneath it: write, append, make, remove, rename, and its own access list.
/// `SYNCHRONIZE` is not in it (a read needs it).
pub(crate) const WRITES: u32 = FILE_WRITE_DATA | FILE_APPEND_DATA | FILE_WRITE_EA | FILE_WRITE_ATTRIBUTES | FILE_DELETE_CHILD
    | DELETE | WRITE_DAC | WRITE_OWNER;
/// Everything: a secret file is neither read, written, renamed nor removed.
pub(crate) const ALL: u32 = FILE_ALL_ACCESS;

/// `ACCESS_ALLOWED_ACE_TYPE` and `ACCESS_DENIED_ACE_TYPE` (winnt.h): the two kinds of entry this module writes, both
/// laid out as `ACCESS_ALLOWED_ACE` (a header, a mask, then the SID).
const ALLOWED: u8 = 0;
const DENIED: u8 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Allow,
    Deny,
}

/// One entry for a container: what it allows or denies.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Entry {
    pub(crate) kind: Kind,
    pub(crate) mask: u32,
}

/// A file's access list as the system gave it, freed when dropped.
struct Dacl {
    descriptor: PSECURITY_DESCRIPTOR,
    acl: *mut ACL,
}

impl Drop for Dacl {
    fn drop(&mut self) {
        // SAFETY: the descriptor `GetNamedSecurityInfoW` allocated, freed once (the list points into it)
        unsafe { LocalFree(self.descriptor) };
    }
}

/// One entry of a list, as it lies in it.
struct Ace {
    raw: *const c_void,
    kind: u8,
    flags: u8,
    size: u16,
    mask: u32,
}

impl Ace {
    fn inherited(&self) -> bool {
        u32::from(self.flags) & INHERITED_ACE != 0
    }

    /// Whether this entry is an allow or a deny for one of `sids`.
    fn names(&self, sids: &[PSID]) -> bool {
        if self.kind != ALLOWED && self.kind != DENIED {
            return false;
        }
        // SAFETY: an allow or deny entry holds its SID after its header and mask (`ACCESS_ALLOWED_ACE`), inside the
        // list this entry was read from, which outlives it
        let sid = unsafe { self.raw.cast::<u8>().add(std::mem::offset_of!(ACCESS_ALLOWED_ACE, SidStart)) } as PSID;
        // SAFETY: two valid SIDs
        sids.iter().any(|s| unsafe { EqualSid(sid, *s) } != 0)
    }
}

fn wide(path: &Path) -> Vec<u16> {
    path.as_os_str().encode_wide().chain([0]).collect()
}

fn failed(code: u32) -> io::Error {
    io::Error::from_raw_os_error(code as i32)
}

fn read(path: &Path) -> io::Result<Dacl> {
    let name = wide(path);
    let mut dacl = Dacl { descriptor: std::ptr::null_mut(), acl: std::ptr::null_mut() };
    // SAFETY: a NUL-ended path, and valid places for the list and for the descriptor that holds it
    let code = unsafe {
        GetNamedSecurityInfoW(name.as_ptr(), SE_FILE_OBJECT, DACL_SECURITY_INFORMATION, std::ptr::null_mut(), std::ptr::null_mut(),
                              &mut dacl.acl, std::ptr::null_mut(), &mut dacl.descriptor)
    };
    if code != 0 {
        return Err(failed(code));
    }
    if dacl.acl.is_null() {
        // no list at all (a volume without permissions, as FAT): nothing there can keep a container out
        return Err(io::Error::other("it has no access list (its volume keeps no permissions)"));
    }
    Ok(dacl)
}

fn aces(dacl: &Dacl) -> io::Result<Vec<Ace>> {
    // SAFETY: a valid list (`read` refused a null one)
    let count = unsafe { (*dacl.acl).AceCount };
    let mut all = Vec::with_capacity(usize::from(count));
    for index in 0..u32::from(count) {
        let mut raw: *mut c_void = std::ptr::null_mut();
        // SAFETY: a valid list, an index below its count, a valid place for the entry's address
        if unsafe { GetAce(dacl.acl, index, &mut raw) } == 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: every entry starts with a header and a mask, as `ACCESS_ALLOWED_ACE` does
        let ace = unsafe { &*raw.cast::<ACCESS_ALLOWED_ACE>() };
        all.push(Ace { raw, kind: ace.Header.AceType, flags: ace.Header.AceFlags, size: ace.Header.AceSize, mask: ace.Mask });
    }
    Ok(all)
}

/// Whether `path` itself (not by inheritance) carries `entry` for `sid`.
pub(crate) fn has(path: &Path, sid: PSID, entry: Entry) -> io::Result<bool> {
    let dacl = read(path)?;
    let kind = if entry.kind == Kind::Allow { ALLOWED } else { DENIED };
    Ok(aces(&dacl)?.iter().any(|a| !a.inherited() && a.kind == kind && a.mask & entry.mask == entry.mask && a.names(&[sid])))
}

/// How many entries of `path`, its own or inherited, name one of `sids`.
pub(crate) fn count(path: &Path, sids: &[PSID]) -> io::Result<usize> {
    let dacl = read(path)?;
    Ok(aces(&dacl)?.iter().filter(|a| a.names(sids)).count())
}

/// Give `path` this one entry for `sid`, in place of any it had for it; inheritable when `path` is a folder.
pub(crate) fn set(path: &Path, sid: PSID, entry: Entry) -> io::Result<()> {
    rewritten(path, &[sid], Some((sid, entry))).map(|_| ())
}

/// Remove from `path` its own entries for `sids`. Says whether there was one.
pub(crate) fn clear(path: &Path, sids: &[PSID]) -> io::Result<bool> {
    rewritten(path, sids, None)
}

/// The list of `path` written again without its own entries for `sids`, and with `add`. The order the system
/// expects is kept: the deny entry first, the other entries of the file as they were, the allow entry after them,
/// then the inherited ones (which the system computes again from the parent anyway).
fn rewritten(path: &Path, sids: &[PSID], add: Option<(PSID, Entry)>) -> io::Result<bool> {
    let dacl = read(path)?;
    let all = aces(&dacl)?;
    let ours = |a: &Ace| !a.inherited() && a.names(sids);
    let had = all.iter().any(ours);
    if add.is_none() && !had {
        return Ok(false);
    }
    // SAFETY: a valid SID
    let added = add.map_or(0, |(sid, _)| std::mem::offset_of!(ACCESS_ALLOWED_ACE, SidStart) + unsafe { GetLengthSid(sid) } as usize);
    let size = std::mem::size_of::<ACL>() + all.iter().filter(|a| !ours(a)).map(|a| usize::from(a.size)).sum::<usize>() + added;
    let size = size.next_multiple_of(4);
    if size > usize::from(u16::MAX) {
        return Err(io::Error::other("its access list is full"));
    }
    let mut buffer = vec![0u32; size / 4];                       // a list is aligned as its 32-bit masks are
    let new = buffer.as_mut_ptr().cast::<ACL>();
    // SAFETY: a valid list
    let revision = u32::from(unsafe { (*dacl.acl).AclRevision });
    let inherit = if path.is_dir() { OBJECT_INHERIT_ACE | CONTAINER_INHERIT_ACE } else { 0 };
    let ok = |done: i32| if done == 0 { Err(io::Error::last_os_error()) } else { Ok(()) };
    // SAFETY: `buffer` is `size` bytes, aligned, and outlives every call below that takes `new`
    ok(unsafe { InitializeAcl(new, size as u32, revision) })?;
    let copy = |a: &Ace| ok(unsafe {
        // SAFETY: `a.raw` is an entry of `a.size` bytes inside `dacl`, which is alive; `new` has room for it (`size`)
        AddAce(new, revision, u32::MAX, a.raw, u32::from(a.size))
    });
    if let Some((sid, Entry { kind: Kind::Deny, mask })) = add {
        // SAFETY: `new` has room for this entry (`added`), and `sid` is valid
        ok(unsafe { AddAccessDeniedAceEx(new, revision, inherit, mask, sid) })?;
    }
    for ace in all.iter().filter(|a| !a.inherited() && !ours(a)) {
        copy(ace)?;
    }
    if let Some((sid, Entry { kind: Kind::Allow, mask })) = add {
        // SAFETY: as for the deny entry above
        ok(unsafe { AddAccessAllowedAceEx(new, revision, inherit, mask, sid) })?;
    }
    for ace in all.iter().filter(|a| a.inherited()) {
        copy(ace)?;
    }
    let name = wide(path);
    // SAFETY: a NUL-ended path and the list just built; nothing else of the security descriptor is touched
    let code = unsafe {
        SetNamedSecurityInfoW(name.as_ptr(), SE_FILE_OBJECT, DACL_SECURITY_INFORMATION, std::ptr::null_mut(), std::ptr::null_mut(),
                              new, std::ptr::null())
    };
    if code != 0 {
        return Err(failed(code));
    }
    Ok(had)
}
