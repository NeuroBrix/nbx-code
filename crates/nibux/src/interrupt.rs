//! Ctrl-C counted (design page §21): the handler only adds one to an atomic — safe in a signal handler — and the
//! chat's watcher reads the count and acts.
use std::os::raw::c_int;
use std::sync::atomic::{AtomicU32, Ordering};

static PRESSES: AtomicU32 = AtomicU32::new(0);
const SIGINT: c_int = 2;

extern "C" {
    fn signal(signum: c_int, handler: extern "C" fn(c_int)) -> usize;
}

extern "C" fn pressed(_: c_int) {
    PRESSES.fetch_add(1, Ordering::SeqCst);
}

/// From now on Ctrl-C is counted instead of ending the process.
pub(crate) fn install() {
    // SAFETY: the handler touches one atomic and nothing else
    unsafe { signal(SIGINT, pressed) };
}

/// How many times Ctrl-C was pressed since `install`.
pub(crate) fn presses() -> u32 {
    PRESSES.load(Ordering::SeqCst)
}
