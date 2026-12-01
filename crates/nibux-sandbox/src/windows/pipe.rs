//! A pipe between nibux and a long-lived program. The standard library reads and writes a child's pipes with
//! overlapped calls, which a pipe from `CreatePipe` does not take: so, as the library does for its own children, the
//! pipe is a named one under a name of its own, nibux's end overlapped and the program's end synchronous.
use std::io;
use std::os::windows::io::{FromRawHandle, OwnedHandle};
use std::sync::atomic::{AtomicU64, Ordering};
use windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE;
use windows_sys::Win32::Storage::FileSystem::{FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_FLAG_OVERLAPPED, PIPE_ACCESS_INBOUND, PIPE_ACCESS_OUTBOUND};
use windows_sys::Win32::System::Pipes::{CreateNamedPipeW, PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_WAIT};

static COUNTER: AtomicU64 = AtomicU64::new(0);

/// Which way the bytes go.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Way {
    /// nibux writes, the program reads (its standard input).
    ToProgram,
    /// The program writes, nibux reads (its outputs).
    FromProgram,
}

/// (nibux's end, the program's end).
pub(crate) fn pair(way: Way) -> io::Result<(OwnedHandle, OwnedHandle)> {
    let since = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.subsec_nanos());
    let name = format!(r"\\.\pipe\nibux-sandbox-{}-{}-{since}", std::process::id(), COUNTER.fetch_add(1, Ordering::Relaxed));
    let wide: Vec<u16> = name.encode_utf16().chain([0]).collect();
    let access = if way == Way::ToProgram { PIPE_ACCESS_OUTBOUND } else { PIPE_ACCESS_INBOUND };
    // SAFETY: a NUL-ended name that outlives the call. One instance, and the first of its name: nobody else serves
    // this name, and no second client joins it. The default security names no container: a confined program cannot
    // open another program's pipe by its name.
    let ours = unsafe {
        CreateNamedPipeW(wide.as_ptr(), access | FILE_FLAG_FIRST_PIPE_INSTANCE | FILE_FLAG_OVERLAPPED,
                         PIPE_TYPE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS, 1, 64 * 1024, 64 * 1024, 0, std::ptr::null())
    };
    if ours == INVALID_HANDLE_VALUE {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: a handle just made, owned by nothing else
    let ours = unsafe { OwnedHandle::from_raw_handle(ours) };
    let mut theirs = std::fs::OpenOptions::new();
    let theirs = if way == Way::ToProgram { theirs.read(true) } else { theirs.write(true) }.open(&name)?;
    Ok((ours, OwnedHandle::from(theirs)))
}
