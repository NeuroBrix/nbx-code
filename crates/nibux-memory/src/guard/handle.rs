//! The two things the guard asks the operating system (review finding M8-2): open a path without following a link at its last
//! part, and name the file an open handle is. Flag values come from `libc` / `windows-sys`, never written here.
use std::fs::{File, OpenOptions};
use std::path::{Path, PathBuf};

/// Open `path` for reading; a link at its last part is not followed (the open fails), a FIFO never blocks.
#[cfg(unix)]
pub(super) fn open_no_follow(path: &Path) -> std::io::Result<File> {
    use std::os::unix::fs::OpenOptionsExt;
    OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_CLOEXEC).open(path)
}

/// Windows: a reparse point (link, junction) at the last part is opened itself, never its target.
#[cfg(windows)]
pub(super) fn open_no_follow(path: &Path) -> std::io::Result<File> {
    use std::os::windows::fs::OpenOptionsExt;
    use windows_sys::Win32::Storage::FileSystem::FILE_FLAG_OPEN_REPARSE_POINT;
    OpenOptions::new().read(true).custom_flags(FILE_FLAG_OPEN_REPARSE_POINT).open(path)
}

/// Any other system: nothing is opened.
#[cfg(not(any(unix, windows)))]
pub(super) fn open_no_follow(_path: &Path) -> std::io::Result<File> {
    Err(std::io::ErrorKind::Unsupported.into())
}

/// The file the handle is, as the kernel names it in `/proc/self/fd`.
#[cfg(any(target_os = "linux", target_os = "android"))]
pub(super) fn named(file: &File) -> Option<PathBuf> {
    use std::os::unix::io::AsRawFd;
    std::fs::read_link(format!("/proc/self/fd/{}", file.as_raw_fd())).ok()
}

/// The file the handle is, as `fcntl(F_GETPATH)` names it.
#[cfg(any(target_os = "macos", target_os = "ios"))]
pub(super) fn named(file: &File) -> Option<PathBuf> {
    use std::os::unix::ffi::OsStrExt;
    use std::os::unix::io::AsRawFd;
    let mut buf = vec![0u8; libc::PATH_MAX as usize];
    // SAFETY: `buf` holds PATH_MAX bytes, the size F_GETPATH writes at most; the descriptor is open.
    if unsafe { libc::fcntl(file.as_raw_fd(), libc::F_GETPATH, buf.as_mut_ptr()) } == -1 {
        return None;
    }
    let len = buf.iter().position(|&b| b == 0)?;
    Some(PathBuf::from(std::ffi::OsStr::from_bytes(&buf[..len])))
}

/// The file the handle is, as `GetFinalPathNameByHandleW` names it (`\\?\C:\...`, the form `canonicalize` gives).
#[cfg(windows)]
pub(super) fn named(file: &File) -> Option<PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{GetFinalPathNameByHandleW, FILE_NAME_NORMALIZED, VOLUME_NAME_DOS};
    let mut buf = vec![0u16; 32 * 1024];
    let size = u32::try_from(buf.len()).ok()?;
    // SAFETY: the handle is open for the call; `buf` holds `size` u16s and the call writes at most that many.
    let len = unsafe {
        GetFinalPathNameByHandleW(file.as_raw_handle(), buf.as_mut_ptr(), size, FILE_NAME_NORMALIZED | VOLUME_NAME_DOS)
    };
    let len = usize::try_from(len).ok().filter(|&n| n > 0 && n < buf.len())?;
    Some(PathBuf::from(std::ffi::OsString::from_wide(&buf[..len])))
}

/// Any other system: no way to name the handle is known here, so nothing is read (the guard fails closed).
#[cfg(not(any(target_os = "linux", target_os = "android", target_os = "macos", target_os = "ios", windows)))]
pub(super) fn named(_file: &File) -> Option<PathBuf> {
    None
}
