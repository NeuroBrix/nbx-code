//! Ctrl-C counted (design page §21): the handler only adds one to an atomic — safe in a signal handler — and the
//! chat's watcher reads the count and acts.
//! - Unix: a SIGINT handler.
//! - Windows: a console control handler for CTRL_C_EVENT, kept for every press. (The C runtime's `signal` puts SIGINT
//!   back to its default before it calls a handler, so a second Ctrl-C would end the process unhandled: nothing said,
//!   no server stopped.)
use std::sync::atomic::{AtomicU32, Ordering};

static PRESSES: AtomicU32 = AtomicU32::new(0);

fn count() {
    PRESSES.fetch_add(1, Ordering::SeqCst);
}

#[cfg(unix)]
mod os {
    use std::os::raw::c_int;

    const SIGINT: c_int = 2;

    extern "C" {
        fn signal(signum: c_int, handler: extern "C" fn(c_int)) -> usize;
    }

    extern "C" fn pressed(_: c_int) {
        super::count();
    }

    pub(super) fn install() {
        // SAFETY: the handler touches one atomic and nothing else
        unsafe { signal(SIGINT, pressed) };
    }
}

#[cfg(windows)]
mod os {
    use windows_sys::core::BOOL;
    use windows_sys::Win32::System::Console::{SetConsoleCtrlHandler, CTRL_C_EVENT};

    /// Called on a thread of its own for each console control event: a Ctrl-C is counted and handled; any other event
    /// goes on to the next handler (the system's own ends the process).
    unsafe extern "system" fn pressed(event: u32) -> BOOL {
        if event == CTRL_C_EVENT {
            super::count();
            1
        } else {
            0
        }
    }

    pub(super) fn install() {
        // SAFETY: the handler touches one atomic and nothing else. The first call takes back an "ignore Ctrl-C" this
        // process may have been started with, as a Unix handler replaces an ignored SIGINT.
        unsafe {
            SetConsoleCtrlHandler(None, 0);
            SetConsoleCtrlHandler(Some(pressed), 1);
        }
    }
}

/// From now on Ctrl-C is counted instead of ending the process.
pub(crate) fn install() {
    os::install();
}

/// How many times Ctrl-C was pressed since `install`.
pub(crate) fn presses() -> u32 {
    PRESSES.load(Ordering::SeqCst)
}
