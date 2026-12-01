//! Test support for the binary's tests on Windows (`tests/common`): a Ctrl-C pressed on the console of the process
//! whose id is given. A console control event reaches every process attached to a console, so it is raised from this
//! helper, attached to that console alone (it ignores the event itself), never from the test, whose console is the
//! CI job's. Elsewhere a signal is sent instead, and this helper says so.
#[cfg(windows)]
fn main() {
    use windows_sys::Win32::System::Console::{AttachConsole, FreeConsole, GenerateConsoleCtrlEvent, SetConsoleCtrlHandler, CTRL_C_EVENT};
    let Some(pid) = std::env::args().nth(1).and_then(|a| a.parse::<u32>().ok()) else {
        eprintln!("usage: console_ctrl_c <process id>");
        std::process::exit(64);
    };
    // SAFETY: plain calls on this process's own console attachment; no pointer is passed
    let said = unsafe {
        FreeConsole();
        if AttachConsole(pid) == 0 {
            Err(format!("the console of process {pid} could not be attached: {}", std::io::Error::last_os_error()))
        } else if SetConsoleCtrlHandler(None, 1) == 0 {
            Err(format!("this helper could not ignore Ctrl-C itself: {}", std::io::Error::last_os_error()))
        } else if GenerateConsoleCtrlEvent(CTRL_C_EVENT, 0) == 0 {
            Err(format!("Ctrl-C could not be raised on the console of process {pid}: {}", std::io::Error::last_os_error()))
        } else {
            Ok(())
        }
    };
    if let Err(why) = said {
        eprintln!("{why}");
        std::process::exit(1);
    }
}

#[cfg(not(windows))]
fn main() {
    eprintln!("console_ctrl_c raises a console's Ctrl-C on Windows; elsewhere the tests send SIGINT");
    std::process::exit(2);
}
