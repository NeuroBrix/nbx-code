//! A file's access list (its DACL), read and rewritten for the sandbox's containers. A container reaches a file
//! only where an entry names it, so the policy is made of two things:
//! - `give`: an allow entry on a folder, inheritable — Windows carries it to everything beneath, and takes it back
//!   from there when it is removed (that walk of the tree is the cost of a grant);
//! - `cut`: for what must stay closed inside a folder that was given (`.git`, a secret file), the access list stops
//!   inheriting — it keeps a copy of every entry it inherited, so the person's own rights do not move, less every
//!   container's. A DENY entry does not do it: Windows ignores one that names a container (seen on both Windows
//!   runners: the entry stood first in the list, and the file was read and written all the same).
//!
//! A list is read and written through a handle on the file itself, never by its path alone: the path is opened
//! without following a link at its end (`FILE_FLAG_OPEN_REPARSE_POINT`), a link (a symbolic link, a junction) is
//! refused by name, and so is a path the system resolves to another place (a link in a folder above it). So nibux
//! never rewrites the list of what a link points to — a link named `.env` in the project, made to point at a folder
//! outside it, cannot have nibux change that folder's list.
//!
//! The list is rebuilt entry by entry rather than through `SetEntriesInAclW`, which merges an entry with the
//! trustee's other ones by rules of its own.
use crate::named::windows_named as plain;
use std::ffi::c_void;
use std::io;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::{Path, PathBuf};
use windows_sys::Win32::Foundation::{LocalFree, INVALID_HANDLE_VALUE};
use windows_sys::Win32::Security::Authorization::{
    ConvertSecurityDescriptorToStringSecurityDescriptorW, ConvertStringSecurityDescriptorToSecurityDescriptorW, GetSecurityInfo,
    SetSecurityInfo, SDDL_REVISION_1, SE_FILE_OBJECT,
};
use windows_sys::Win32::Security::{
    AddAccessAllowedAceEx, AddAce, EqualSid, GetAce, GetLengthSid, GetSecurityDescriptorControl, GetSecurityDescriptorDacl,
    GetSidIdentifierAuthority, GetSidSubAuthority, GetSidSubAuthorityCount, InitializeAcl, ACCESS_ALLOWED_ACE, ACE_HEADER, ACL,
    CONTAINER_INHERIT_ACE, DACL_SECURITY_INFORMATION, INHERITED_ACE, OBJECT_INHERIT_ACE, PROTECTED_DACL_SECURITY_INFORMATION,
    PSECURITY_DESCRIPTOR, PSID, SE_DACL_PROTECTED, UNPROTECTED_DACL_SECURITY_INFORMATION,
};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, FileAttributeTagInfo, GetFileInformationByHandleEx, GetFinalPathNameByHandleW, DELETE, FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_TAG_INFO,
    FILE_ATTRIBUTE_REPARSE_POINT, FILE_DELETE_CHILD, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_GENERIC_EXECUTE,
    FILE_GENERIC_READ, FILE_GENERIC_WRITE, FILE_NAME_NORMALIZED, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
    READ_CONTROL, VOLUME_NAME_DOS, WRITE_DAC,
};

/// Read, list and run.
pub(crate) const READ: u32 = FILE_GENERIC_READ | FILE_GENERIC_EXECUTE;
/// Read and write, make and remove — each thing by its own right to be deleted, not by its folder's
/// (`FILE_DELETE_CHILD` is left out): so what is cut out of the project is not removed by a right on the project.
pub(crate) const MODIFY: u32 = READ | FILE_GENERIC_WRITE | DELETE;
/// The private temporary directory: everything, removing what lies in it too.
pub(crate) const OWN: u32 = MODIFY | FILE_DELETE_CHILD;

/// `ACCESS_ALLOWED_ACE_TYPE` and `ACCESS_DENIED_ACE_TYPE` (winnt.h): the two kinds of entry that name one SID right
/// after their mask, as `ACCESS_ALLOWED_ACE` is laid out.
const ALLOWED: u8 = 0;
const DENIED: u8 = 1;

/// A file or folder opened for its access list: the object itself, never what a link points to.
struct Object {
    handle: OwnedHandle,
    dir: bool,
}

/// `path`, opened for `access` without following a link at its end. A link is refused by name, and so is a path
/// that leads elsewhere than where it says (through a link in a folder above): the list nibux would change is then
/// not the one of the path it was given.
fn opened(path: &Path, access: u32) -> io::Result<Object> {
    let name = wide(path);
    let share = FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE;
    // SAFETY: a NUL-ended path, no security attributes, no template
    let raw = unsafe { CreateFileW(name.as_ptr(), access, share, std::ptr::null(), OPEN_EXISTING,
                                   FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT, std::ptr::null_mut()) };
    if raw == INVALID_HANDLE_VALUE {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: a handle just opened, owned by nothing else
    let handle = unsafe { OwnedHandle::from_raw_handle(raw) };
    let mut info = FILE_ATTRIBUTE_TAG_INFO::default();
    // SAFETY: a valid handle, and a place of the size given for the information of that class
    if unsafe { GetFileInformationByHandleEx(handle.as_raw_handle(), FileAttributeTagInfo, std::ptr::from_mut(&mut info).cast(),
                                             std::mem::size_of::<FILE_ATTRIBUTE_TAG_INFO>() as u32) } == 0 {
        return Err(io::Error::last_os_error());
    }
    // a link stands for another place (a "name surrogate": a symbolic link, a junction, a mount point); another
    // reparse point is the file itself (a file of OneDrive not yet downloaded)
    if info.FileAttributes & FILE_ATTRIBUTE_REPARSE_POINT != 0 && info.ReparseTag & NAME_SURROGATE != 0 {
        return Err(io::Error::other("it is a link (a symbolic link or a junction): nibux changes the access list of no link, nor of \
                                     what one points to"));
    }
    let real = final_path(&handle)?;
    if !same(&real, path) {
        return Err(io::Error::other(format!("it leads to {} (a link stands in a folder above it): nibux changes the access list of \
                                             nothing reached through a link", real.display())));
    }
    Ok(Object { handle, dir: info.FileAttributes & FILE_ATTRIBUTE_DIRECTORY != 0 })
}

/// The bit of a reparse tag that says the reparse point stands for another name (`IsReparseTagNameSurrogate`, winnt.h).
const NAME_SURROGATE: u32 = 0x2000_0000;

/// Where the system says the opened object is, every link resolved.
fn final_path(handle: &OwnedHandle) -> io::Result<PathBuf> {
    let mut buffer = vec![0u16; 512];
    loop {
        // SAFETY: a valid handle, and a buffer of the length given
        let length = unsafe { GetFinalPathNameByHandleW(handle.as_raw_handle(), buffer.as_mut_ptr(), buffer.len() as u32,
                                                        FILE_NAME_NORMALIZED | VOLUME_NAME_DOS) } as usize;
        match length {
            0 => return Err(io::Error::last_os_error()),
            fits if fits < buffer.len() => return Ok(PathBuf::from(std::ffi::OsString::from_wide(&buffer[..fits]))),
            needed => buffer.resize(needed + 1, 0),
        }
    }
}

/// Whether two paths name one place, as Windows compares them: part by part, whatever the case or the separator,
/// without the `\\?\` prefix.
fn same(a: &Path, b: &Path) -> bool {
    let parts = |path: &Path| plain(path).components().map(|c| c.as_os_str().to_string_lossy().to_lowercase()).collect::<Vec<_>>();
    parts(a) == parts(b)
}

/// A security descriptor the system allocated, freed when dropped; `acl` points into it.
struct Dacl {
    descriptor: PSECURITY_DESCRIPTOR,
    acl: *mut ACL,
}

impl Drop for Dacl {
    fn drop(&mut self) {
        // SAFETY: the descriptor the system allocated with `LocalAlloc`, freed once (the list points into it)
        unsafe { LocalFree(self.descriptor) };
    }
}

impl Dacl {
    /// Whether the list inherits nothing (it is "protected").
    fn is_cut(&self) -> io::Result<bool> {
        let (mut control, mut revision) = (0u16, 0u32);
        // SAFETY: a valid descriptor and two valid places
        if unsafe { GetSecurityDescriptorControl(self.descriptor, &mut control, &mut revision) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(control & SE_DACL_PROTECTED != 0)
    }

    fn aces(&self) -> io::Result<Vec<Ace>> {
        // SAFETY: a valid list (`read` and `parsed` refuse a null one)
        let count = unsafe { (*self.acl).AceCount };
        let mut all = Vec::with_capacity(usize::from(count));
        for index in 0..u32::from(count) {
            let mut raw: *mut c_void = std::ptr::null_mut();
            // SAFETY: a valid list, an index below its count, a valid place for the entry's address
            if unsafe { GetAce(self.acl, index, &mut raw) } == 0 {
                return Err(io::Error::last_os_error());
            }
            // SAFETY: every entry starts with a header and a mask, as `ACCESS_ALLOWED_ACE` does
            let ace = unsafe { &*raw.cast::<ACCESS_ALLOWED_ACE>() };
            all.push(Ace { raw, kind: ace.Header.AceType, flags: ace.Header.AceFlags, size: ace.Header.AceSize, mask: ace.Mask });
        }
        Ok(all)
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

    /// The SID of an allow or deny entry.
    fn sid(&self) -> Option<PSID> {
        if self.kind != ALLOWED && self.kind != DENIED {
            return None;
        }
        // SAFETY: an allow or deny entry holds its SID after its header and mask (`ACCESS_ALLOWED_ACE`), inside the
        // list this entry was read from, which outlives it
        Some(unsafe { self.raw.cast::<u8>().add(std::mem::offset_of!(ACCESS_ALLOWED_ACE, SidStart)) } as PSID)
    }

    /// Whether this entry is an allow or a deny for one of `sids`.
    fn names(&self, sids: &[PSID]) -> bool {
        // SAFETY: two valid SIDs
        self.sid().is_some_and(|sid| sids.iter().any(|s| unsafe { EqualSid(sid, *s) } != 0))
    }

    /// Whether this entry is an allow or a deny for one AppContainer (any: this process's, another nibux's).
    fn names_a_container(&self) -> bool {
        self.sid().is_some_and(is_container)
    }
}

/// Whether `sid` is one AppContainer's own identifier, `S-1-15-2-` and seven numbers (`SECURITY_APP_PACKAGE_AUTHORITY`,
/// `SECURITY_APP_PACKAGE_BASE_RID`, `SECURITY_APP_PACKAGE_RID_COUNT`): never one of the two groups every container is
/// in (`S-1-15-2-1`, `S-1-15-2-2`), which the system's own folders name.
fn is_container(sid: PSID) -> bool {
    // SAFETY: a valid SID; the three calls return pointers into it
    unsafe { (*GetSidIdentifierAuthority(sid)).Value == [0, 0, 0, 0, 0, 15] && *GetSidSubAuthorityCount(sid) == 8 && *GetSidSubAuthority(sid, 0) == 2 }
}

fn wide(path: &Path) -> Vec<u16> {
    path.as_os_str().encode_wide().chain([0]).collect()
}

fn failed(code: u32) -> io::Error {
    io::Error::from_raw_os_error(code as i32)
}

/// The access list of the opened `object`.
fn read(object: &Object) -> io::Result<Dacl> {
    let mut dacl = Dacl { descriptor: std::ptr::null_mut(), acl: std::ptr::null_mut() };
    // SAFETY: a valid handle, and valid places for the list and for the descriptor that holds it
    let code = unsafe {
        GetSecurityInfo(object.handle.as_raw_handle(), SE_FILE_OBJECT, DACL_SECURITY_INFORMATION, std::ptr::null_mut(), std::ptr::null_mut(),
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

/// `path` opened to be read, and its list.
fn looked_at(path: &Path) -> io::Result<(Object, Dacl)> {
    let object = opened(path, READ_CONTROL)?;
    let dacl = read(&object)?;
    Ok((object, dacl))
}

/// `path` opened to be read and rewritten, and its list.
fn to_change(path: &Path) -> io::Result<(Object, Dacl)> {
    let object = opened(path, READ_CONTROL | WRITE_DAC)?;
    let dacl = read(&object)?;
    Ok((object, dacl))
}

/// A list being built: its buffer, aligned as a list must be, with room for `size` bytes of entries.
struct Building {
    buffer: Vec<u32>,
    revision: u32,
}

impl Building {
    /// Room for `entries` bytes of entries, in a list of the same revision as `like`.
    fn new(entries: usize, like: &Dacl) -> io::Result<Building> {
        let size = (std::mem::size_of::<ACL>() + entries).next_multiple_of(4);
        if size > usize::from(u16::MAX) {
            return Err(io::Error::other("its access list is full"));
        }
        // SAFETY: a valid list
        let mut list = Building { buffer: vec![0u32; size / 4], revision: u32::from(unsafe { (*like.acl).AclRevision }) };
        // SAFETY: the buffer is `size` bytes and aligned
        done(unsafe { InitializeAcl(list.acl(), size as u32, list.revision) })?;
        Ok(list)
    }

    fn acl(&mut self) -> *mut ACL {
        self.buffer.as_mut_ptr().cast()
    }

    /// A copy of `ace` at the end; `own` makes the copy the list's own entry (no longer marked inherited).
    fn copy(&mut self, ace: &Ace, own: bool) -> io::Result<()> {
        // SAFETY: `ace.raw` is an entry of `ace.size` bytes in a list that is alive; this list has room for it
        done(unsafe { AddAce(self.acl(), self.revision, u32::MAX, ace.raw, u32::from(ace.size)) })?;
        if own {
            // SAFETY: the list holds at least the entry just added
            let last = u32::from(unsafe { (*self.acl()).AceCount }) - 1;
            let mut raw: *mut c_void = std::ptr::null_mut();
            // SAFETY: a valid list and the index of its last entry
            done(unsafe { GetAce(self.acl(), last, &mut raw) })?;
            // SAFETY: the entry just copied into this list's own buffer, which nothing else reads
            unsafe { (*raw.cast::<ACE_HEADER>()).AceFlags &= !(INHERITED_ACE as u8) };
        }
        Ok(())
    }

    /// An allow entry for `sid` at the end, for everything beneath too when `beneath`.
    fn allow(&mut self, sid: PSID, mask: u32, beneath: bool) -> io::Result<()> {
        let inherit = if beneath { OBJECT_INHERIT_ACE | CONTAINER_INHERIT_ACE } else { 0 };
        // SAFETY: the list has room for this entry (counted by `room`), and `sid` is valid
        done(unsafe { AddAccessAllowedAceEx(self.acl(), self.revision, inherit, mask, sid) })
    }

    /// Make this the list of the opened `object`. `inherits`: Some(false) cuts it from its folder's, Some(true) joins
    /// it again, None leaves that as it is. Windows carries the inheritable entries to what lies beneath.
    fn written(mut self, object: &Object, inherits: Option<bool>) -> io::Result<()> {
        let what = DACL_SECURITY_INFORMATION | match inherits {
            Some(false) => PROTECTED_DACL_SECURITY_INFORMATION,
            Some(true) => UNPROTECTED_DACL_SECURITY_INFORMATION,
            None => 0,
        };
        // SAFETY: a handle opened with `WRITE_DAC` and a list this value built; nothing else of the descriptor is touched
        let code = unsafe {
            SetSecurityInfo(object.handle.as_raw_handle(), SE_FILE_OBJECT, what, std::ptr::null_mut(), std::ptr::null_mut(), self.acl(),
                            std::ptr::null())
        };
        if code != 0 {
            return Err(failed(code));
        }
        Ok(())
    }
}

fn done(result: i32) -> io::Result<()> {
    if result == 0 { Err(io::Error::last_os_error()) } else { Ok(()) }
}

/// The bytes an allow entry for `sid` takes.
fn room(sid: PSID) -> usize {
    // SAFETY: a valid SID
    std::mem::offset_of!(ACCESS_ALLOWED_ACE, SidStart) + unsafe { GetLengthSid(sid) } as usize
}

/// Whether `path` itself (not by inheritance) allows `sid` at least `mask`.
pub(crate) fn gives(path: &Path, sid: PSID, mask: u32) -> io::Result<bool> {
    let (_, dacl) = looked_at(path)?;
    Ok(dacl.aces()?.iter().any(|a| !a.inherited() && a.kind == ALLOWED && a.mask & mask == mask && a.names(&[sid])))
}

/// How many entries of `path`, its own or inherited, name an AppContainer.
pub(crate) fn count(path: &Path) -> io::Result<usize> {
    let (_, dacl) = looked_at(path)?;
    Ok(dacl.aces()?.iter().filter(|a| a.names_a_container()).count())
}

/// Allow `sid` this `mask` on `path` and, when it is a folder, on everything beneath, in place of any entry `path`
/// had for it. The order the system expects is kept: the file's own entries as they were, the new one after them,
/// then the inherited ones (which the system computes again from the folder above anyway).
pub(crate) fn give(path: &Path, sid: PSID, mask: u32) -> io::Result<()> {
    let (object, dacl) = to_change(path)?;
    let all = dacl.aces()?;
    let ours = |a: &Ace| !a.inherited() && a.names(&[sid]);
    let mut list = Building::new(all.iter().filter(|a| !ours(a)).map(|a| usize::from(a.size)).sum::<usize>() + room(sid), &dacl)?;
    for ace in all.iter().filter(|a| !a.inherited() && !ours(a)) {
        list.copy(ace, false)?;
    }
    list.allow(sid, mask, object.dir)?;
    for ace in all.iter().filter(|a| a.inherited()) {
        list.copy(ace, false)?;
    }
    list.written(&object, None)
}

/// Remove from `path` its own entries for `sid`. Says whether there was one.
pub(crate) fn clear(path: &Path, sid: PSID) -> io::Result<bool> {
    let (object, dacl) = to_change(path)?;
    let all = dacl.aces()?;
    let ours = |a: &Ace| !a.inherited() && a.names(&[sid]);
    if !all.iter().any(ours) {
        return Ok(false);
    }
    let mut list = Building::new(all.iter().filter(|a| !ours(a)).map(|a| usize::from(a.size)).sum(), &dacl)?;
    for ace in all.iter().filter(|a| !ours(a)) {
        list.copy(ace, false)?;
    }
    list.written(&object, None).map(|()| true)
}

/// Whether `path` is cut as `cut` leaves it: it inherits nothing, and names containers only to allow each of `keep`
/// `mask` (or not at all, when `keep` is empty).
pub(crate) fn is_cut(path: &Path, keep: &[PSID], mask: u32) -> io::Result<bool> {
    let (_, dacl) = looked_at(path)?;
    let named: Vec<Ace> = dacl.aces()?.into_iter().filter(Ace::names_a_container).collect();
    let as_kept = named.len() == keep.len() && named.iter().all(|a| a.kind == ALLOWED && a.mask == mask && a.names(keep));
    Ok(dacl.is_cut()? && as_kept)
}

/// Cut `path` out of what its folder gives the containers: its list stops inheriting, keeps every entry it had (the
/// inherited ones copied as its own, in their order: the person's rights stay what they were) less those naming any
/// container, and allows each of `keep` this `mask` only (read and run, for `.git`).
pub(crate) fn cut(path: &Path, keep: &[PSID], mask: u32) -> io::Result<()> {
    let (object, dacl) = to_change(path)?;
    let all = dacl.aces()?;
    let mut list = Building::new(all.iter().filter(|a| !a.names_a_container()).map(|a| usize::from(a.size)).sum::<usize>()
                                 + keep.iter().map(|s| room(*s)).sum::<usize>(), &dacl)?;
    for ace in all.iter().filter(|a| !a.names_a_container()) {
        list.copy(ace, true)?;
    }
    for sid in keep {
        list.allow(*sid, mask, object.dir)?;
    }
    list.written(&object, Some(false))
}

/// The access list of `path` as text (SDDL): what is kept of it before it is cut, and what a test compares.
pub(crate) fn text(path: &Path) -> io::Result<String> {
    let (_, dacl) = looked_at(path)?;
    let mut sddl: *mut u16 = std::ptr::null_mut();
    // SAFETY: a valid descriptor, and a valid place for the string the system allocates
    done(unsafe { ConvertSecurityDescriptorToStringSecurityDescriptorW(dacl.descriptor, SDDL_REVISION_1, DACL_SECURITY_INFORMATION, &mut sddl, std::ptr::null_mut()) })?;
    // SAFETY: a NUL-ended string the call just allocated
    let length = (0..).take_while(|i| unsafe { *sddl.add(*i) } != 0).count();
    // SAFETY: `length` characters of that string
    let text = String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(sddl, length) });
    // SAFETY: allocated by the system with `LocalAlloc`, freed once
    unsafe { LocalFree(sddl.cast()) };
    Ok(text)
}

/// Give `path` back the access list `sddl` says (as `text` wrote it), inheriting again if it did then.
pub(crate) fn restore(path: &Path, sddl: &str) -> io::Result<()> {
    let wide: Vec<u16> = sddl.encode_utf16().chain([0]).collect();
    let mut was = Dacl { descriptor: std::ptr::null_mut(), acl: std::ptr::null_mut() };
    // SAFETY: a NUL-ended string, and a valid place for the descriptor the system allocates
    done(unsafe { ConvertStringSecurityDescriptorToSecurityDescriptorW(wide.as_ptr(), SDDL_REVISION_1, &mut was.descriptor, std::ptr::null_mut()) })?;
    let (mut present, mut defaulted) = (0, 0);
    // SAFETY: the descriptor just made, and valid places
    done(unsafe { GetSecurityDescriptorDacl(was.descriptor, &mut present, &mut was.acl, &mut defaulted) })?;
    if present == 0 || was.acl.is_null() {
        return Err(io::Error::other("the access list kept for it holds no list"));
    }
    let object = opened(path, READ_CONTROL | WRITE_DAC)?;
    let all = was.aces()?;
    // only its own entries are written back: the inherited ones come again from the folder above
    let own: Vec<&Ace> = all.iter().filter(|a| was.is_cut().unwrap_or(false) || !a.inherited()).collect();
    let mut list = Building::new(own.iter().map(|a| usize::from(a.size)).sum(), &was)?;
    for ace in own {
        list.copy(ace, false)?;
    }
    list.written(&object, Some(!was.is_cut()?))
}
