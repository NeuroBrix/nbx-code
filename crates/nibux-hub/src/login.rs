//! The wait for the person to confirm the code (RFC 8628 §3.5): a poll every `interval` seconds, 5 s more after each
//! `slow_down`, until the hub grants the login, refuses it, or the code runs out.
use crate::{DeviceCode, Grant, Hub, HubError, Poll};
use std::time::Duration;

/// The shortest and longest interval taken from the hub (a hub that says 0 is not polled in a loop; one that says an
/// hour is not waited on for an hour).
const SHORTEST: u64 = 1;
const LONGEST: u64 = 60;

/// What a `slow_down` adds to the interval (RFC 8628 §3.5).
const SLOWER: u64 = 5;

/// Polls `hub` for `code` until it is granted. `pause` waits the given time and says whether to go on (false: the
/// person stopped the login). The code's lifetime is counted in the pauses' time, never past it.
pub fn wait(hub: &Hub, code: &DeviceCode, pause: &mut dyn FnMut(Duration) -> bool) -> Result<Grant, HubError> {
    let mut interval = code.interval.clamp(SHORTEST, LONGEST);
    let mut waited = 0;
    loop {
        if waited >= code.expires_in {
            return Err(HubError::CodeExpired);
        }
        if !pause(Duration::from_secs(interval)) {
            return Err(HubError::Stopped);
        }
        waited += interval;
        match hub.poll(code)? {
            Poll::Granted(grant) => return Ok(grant),
            Poll::Pending => {}
            Poll::SlowDown => interval += SLOWER,
        }
    }
}
