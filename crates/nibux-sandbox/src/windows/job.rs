//! The Job Object a command runs in: the one handle by which the command and everything it started are stopped.
//! No process leaves it (breakaway is not allowed), and closing its last handle ends them all — so they end with
//! nibux too, however nibux ends.
use std::io;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use windows_sys::Win32::Foundation::HANDLE;
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation, SetInformationJobObject, TerminateJobObject,
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
};

/// The exit code of a process the job stopped: -1, as a command a signal ended has on Unix.
const STOPPED: u32 = u32::MAX;

pub(crate) struct Job(OwnedHandle);

impl Job {
    pub(crate) fn new() -> io::Result<Job> {
        // SAFETY: no name and the default security: a new job only this process holds
        let handle = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
        if handle.is_null() {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: a handle just made, owned by nothing else
        let job = Job(unsafe { OwnedHandle::from_raw_handle(handle) });
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        // SAFETY: a valid job, and the structure of that information class with its size
        let set = unsafe {
            SetInformationJobObject(job.0.as_raw_handle(), JobObjectExtendedLimitInformation, std::ptr::from_ref(&limits).cast(),
                                    std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32)
        };
        if set == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(job)
    }

    /// Put `process` in the job: what it starts from then on is in it too.
    pub(crate) fn assign(&self, process: HANDLE) -> io::Result<()> {
        // SAFETY: a valid job and a valid process handle
        if unsafe { AssignProcessToJobObject(self.0.as_raw_handle(), process) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }

    /// End every process of the job, now.
    pub(crate) fn stop(&self) {
        // SAFETY: a valid job
        unsafe { TerminateJobObject(self.0.as_raw_handle(), STOPPED) };
    }
}
