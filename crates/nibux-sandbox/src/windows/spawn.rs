//! The Windows spawner: the ONE place a process is started on Windows (design page §9.3 (d)). The standard
//! library's `Command` cannot start a process in an AppContainer, so the call is made here: the process is created
//! suspended, in the container, inheriting only its three pipe handles; it is put in a Job Object, and only then
//! let run. If any of these steps fails the process is ended before it ran one instruction: never an unconfined run.
use super::job::Job;
use super::pipe::{self, Way};
use super::{shell, Confinement};
use crate::process::{kept, Kept, Started};
use std::ffi::c_void;
use std::io::{self, Write};
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::{AsHandle, AsRawHandle, BorrowedHandle, FromRawHandle, OwnedHandle};
use std::path::Path;
use std::time::Duration;
use windows_sys::Win32::Foundation::{SetHandleInformation, HANDLE, HANDLE_FLAG_INHERIT, WAIT_OBJECT_0};
use windows_sys::Win32::Security::SECURITY_CAPABILITIES;
use windows_sys::Win32::System::Threading::{
    CreateProcessW, DeleteProcThreadAttributeList, GetExitCodeProcess, InitializeProcThreadAttributeList, ResumeThread, TerminateProcess,
    UpdateProcThreadAttribute, WaitForSingleObject, CREATE_NO_WINDOW, CREATE_SUSPENDED, CREATE_UNICODE_ENVIRONMENT,
    EXTENDED_STARTUPINFO_PRESENT, INFINITE, LPPROC_THREAD_ATTRIBUTE_LIST, PROCESS_INFORMATION, PROC_THREAD_ATTRIBUTE_HANDLE_LIST,
    PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES, STARTF_USESTDHANDLES, STARTUPINFOEXW,
};

/// On Windows, what confines a process is not a hook run in the child but the container it is created in.
pub(crate) type Hook = Confinement;

const NO_CONTAINER: &str = "no container was given for it: nibux starts nothing unconfined";

/// How long a stopped process is waited for, in milliseconds: its job ends it at once, and nothing waits on it for ever.
const STOP_WAIT: u32 = 10_000;

/// A started process: its handle, the job that holds it and everything it starts, and its hold on the project's
/// access (given back when it is stopped).
pub(crate) struct Leader {
    process: OwnedHandle,
    job: Job,
    hook: Option<Hook>,
}

impl Leader {
    /// The exit code when the process has ended; None while it runs.
    pub(crate) fn exited(&mut self) -> Option<i32> {
        ended(&self.process, 0)
    }

    /// End the process and everything it started, and wait for its end.
    pub(crate) fn stop(&mut self) {
        self.job.stop();
        let _ = ended(&self.process, STOP_WAIT);
        self.hook = None;
    }
}

/// The exit code of `process` if it ends within `wait` milliseconds.
fn ended(process: &OwnedHandle, wait: u32) -> Option<i32> {
    // SAFETY: a valid process handle
    if unsafe { WaitForSingleObject(process.as_raw_handle(), wait) } != WAIT_OBJECT_0 {
        return None;
    }
    let mut code = 0u32;
    // SAFETY: a valid process handle and a valid place for its code
    if unsafe { GetExitCodeProcess(process.as_raw_handle(), &mut code) } == 0 {
        return Some(-1);
    }
    Some(code as i32)
}

/// The attributes a process is created with, freed when dropped.
struct Attributes(Vec<usize>);

impl Attributes {
    fn new(count: u32) -> io::Result<Attributes> {
        let mut size = 0usize;
        // SAFETY: the documented first call: no list, it gives the size one of `count` attributes needs
        unsafe { InitializeProcThreadAttributeList(std::ptr::null_mut(), count, 0, &mut size) };
        let mut list = Attributes(vec![0usize; size.div_ceil(std::mem::size_of::<usize>())]);
        // SAFETY: a buffer of at least `size` bytes, aligned for pointers
        if unsafe { InitializeProcThreadAttributeList(list.pointer(), count, 0, &mut size) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(list)
    }

    fn pointer(&mut self) -> LPPROC_THREAD_ATTRIBUTE_LIST {
        self.0.as_mut_ptr().cast()
    }

    /// `value` (of `size` bytes) must stay alive and unmoved until the process is created: the list keeps its address.
    unsafe fn set(&mut self, attribute: u32, value: *const c_void, size: usize) -> io::Result<()> {
        // SAFETY: an initialized list, and a value the caller keeps alive
        if unsafe { UpdateProcThreadAttribute(self.pointer(), 0, attribute as usize, value, size, std::ptr::null_mut(), std::ptr::null()) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }
}

impl Drop for Attributes {
    fn drop(&mut self) {
        // SAFETY: a list `new` initialized
        unsafe { DeleteProcThreadAttributeList(self.pointer()) };
    }
}

/// A copy of `handle` the child may inherit.
fn inheritable(handle: BorrowedHandle<'_>) -> io::Result<OwnedHandle> {
    let copy = handle.try_clone_to_owned()?;
    // SAFETY: a handle this function owns
    if unsafe { SetHandleInformation(copy.as_raw_handle(), HANDLE_FLAG_INHERIT, HANDLE_FLAG_INHERIT) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(copy)
}

/// The ONE builder of a process on Windows: `argv` (its program by its full path) in the container of `hook`, with
/// the project as its directory, only the environment given, `stdio` as its standard input, output and error and no
/// other handle of nibux, its own hidden console (not nibux's: it could type into it), in a job of its own.
fn spawned(argv: &[String], cwd: &Path, env: &[(String, String)], hook: &Hook, stdio: [BorrowedHandle<'_>; 3]) -> Result<(OwnedHandle, Job), String> {
    let said = |what: &str, e: io::Error| format!("{}: {what}: {e}", argv[0]);
    let application: Vec<u16> = argv[0].encode_utf16().chain([0]).collect();
    let mut line: Vec<u16> = shell::command_line(argv)?.encode_utf16().chain([0]).collect();
    let block = shell::environment_block(env)?;
    let directory: Vec<u16> = crate::named::windows_named(cwd).as_os_str().encode_wide().chain([0]).collect();
    // one inheritable copy of each distinct handle (the output and the error may be one pipe: listed once)
    let mut copies: Vec<OwnedHandle> = Vec::new();
    let mut standard = [std::ptr::null_mut::<c_void>(); 3];
    for (i, handle) in stdio.iter().enumerate() {
        standard[i] = match (0..i).find(|j| stdio[*j].as_raw_handle() == handle.as_raw_handle()) {
            Some(same) => standard[same],
            None => {
                copies.push(inheritable(*handle).map_err(|e| said("its pipes", e))?);
                copies[copies.len() - 1].as_raw_handle()
            }
        };
    }
    let inherited: Vec<HANDLE> = copies.iter().map(AsRawHandle::as_raw_handle).collect();
    // the container, with no capability: no network, and no file but those whose access list names the container
    let container = SECURITY_CAPABILITIES { AppContainerSid: hook.container.sid(), Capabilities: std::ptr::null_mut(), CapabilityCount: 0, Reserved: 0 };
    let mut attributes = Attributes::new(2).map_err(|e| said("its attributes", e))?;
    // SAFETY: `container` and `inherited` live, unmoved, until after `CreateProcessW` below
    unsafe {
        attributes.set(PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES, std::ptr::from_ref(&container).cast(), std::mem::size_of::<SECURITY_CAPABILITIES>())
            .map_err(|e| said("its container", e))?;
        attributes.set(PROC_THREAD_ATTRIBUTE_HANDLE_LIST, inherited.as_ptr().cast(), std::mem::size_of_val(inherited.as_slice()))
            .map_err(|e| said("its handles", e))?;
    }
    let mut startup = STARTUPINFOEXW::default();
    startup.StartupInfo.cb = std::mem::size_of::<STARTUPINFOEXW>() as u32;
    startup.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
    (startup.StartupInfo.hStdInput, startup.StartupInfo.hStdOutput, startup.StartupInfo.hStdError) = (standard[0], standard[1], standard[2]);
    startup.lpAttributeList = attributes.pointer();
    let mut made = PROCESS_INFORMATION::default();
    let flags = CREATE_SUSPENDED | CREATE_UNICODE_ENVIRONMENT | EXTENDED_STARTUPINFO_PRESENT | CREATE_NO_WINDOW;
    // SAFETY: every pointer is to a NUL-ended buffer or a structure alive across the call; the command line is
    // writable, as the call may write in it; handles are inherited (`1`), and only those of the list above
    let created = unsafe {
        CreateProcessW(application.as_ptr(), line.as_mut_ptr(), std::ptr::null(), std::ptr::null(), 1, flags, block.as_ptr().cast(),
                       directory.as_ptr(), &startup.StartupInfo, &mut made)
    };
    if created == 0 {
        return Err(said("not started in its container", io::Error::last_os_error()));
    }
    drop(copies);                                    // the child holds its own copies now
    // SAFETY: the two handles `CreateProcessW` just gave, owned by nothing else
    let (process, thread) = unsafe { (OwnedHandle::from_raw_handle(made.hProcess), OwnedHandle::from_raw_handle(made.hThread)) };
    // still suspended: in its job first, then let run; ended at once if either step fails
    let jailed = Job::new().and_then(|job| job.assign(process.as_raw_handle()).map(|()| job)).and_then(|job| {
        // SAFETY: the valid handle of the process's first thread
        if unsafe { ResumeThread(thread.as_raw_handle()) } == u32::MAX { Err(io::Error::last_os_error()) } else { Ok(job) }
    });
    match jailed {
        Ok(job) => Ok((process, job)),
        Err(e) => {
            // SAFETY: a valid process handle
            unsafe { TerminateProcess(process.as_raw_handle(), 1) };
            Err(said("not put in its job, so not run", e))
        }
    }
}

/// (exit code, combined output, stopped by the time limit).
pub(crate) fn run(argv: &[String], input: &[u8], cwd: &Path, env: &[(String, String)], limit: Duration, hook: Option<Hook>)
                  -> Result<(i32, Kept, bool), String> {
    let hook = hook.ok_or_else(|| NO_CONTAINER.to_string())?;
    let text = |e: io::Error| e.to_string();
    let (mut reader, writer) = io::pipe().map_err(text)?;
    let (stdin, feeder) = if input.is_empty() {
        (OwnedHandle::from(std::fs::File::open("NUL").map_err(text)?), None)
    } else {
        let (theirs, ours) = io::pipe().map_err(text)?;
        (OwnedHandle::from(theirs), Some(ours))
    };
    let (process, job) = spawned(argv, cwd, env, &hook, [stdin.as_handle(), writer.as_handle(), writer.as_handle()])?;
    drop((stdin, writer));                           // this process's ends of the child's pipes
    let feeder = feeder.map(|mut pipe| {
        let bytes = input.to_vec();
        std::thread::spawn(move || {
            let _ = pipe.write_all(&bytes);          // a command that does not read its input closes the pipe: not ours to fail
        })
    });
    let collector = std::thread::spawn(move || kept(&mut reader));
    let within = u32::try_from(limit.as_millis()).unwrap_or(INFINITE - 1).min(INFINITE - 1);
    let (exit, timed_out) = match ended(&process, within) {
        Some(exit) => (exit, false),
        None => {
            job.stop();
            (ended(&process, STOP_WAIT).unwrap_or(-1), true)
        }
    };
    job.stop();                                      // what the command left running holds the pipe: ended with it
    if let Some(feeder) = feeder {
        let _ = feeder.join();
    }
    let output = collector.join().map_err(|_| "the output reader failed".to_string())?;
    Ok((exit, output, timed_out))
}

/// A long-lived program, its three outputs piped to the caller (design page §26).
pub(crate) fn start(argv: &[String], cwd: &Path, env: &[(String, String)], hook: Option<Hook>) -> Result<Started, String> {
    let hook = hook.ok_or_else(|| NO_CONTAINER.to_string())?;
    let pipes = |e: io::Error| format!("{}: its pipes: {e}", argv[0]);
    let (stdin, their_stdin) = pipe::pair(Way::ToProgram).map_err(pipes)?;
    let (stdout, their_stdout) = pipe::pair(Way::FromProgram).map_err(pipes)?;
    let (stderr, their_stderr) = pipe::pair(Way::FromProgram).map_err(pipes)?;
    let (process, job) = spawned(argv, cwd, env, &hook, [their_stdin.as_handle(), their_stdout.as_handle(), their_stderr.as_handle()])?;
    Ok(Started { stdin: Some(stdin.into()), stdout: Some(stdout.into()), stderr: Some(stderr.into()),
                 leader: Leader { process, job, hook: Some(hook) } })
}
