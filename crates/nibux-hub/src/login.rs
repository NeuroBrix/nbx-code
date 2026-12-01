//! The wait for the person to confirm the code (RFC 8628 §3.5). (Not built yet.)
use crate::{DeviceCode, Grant, Hub, HubError};
use std::time::Duration;

pub fn wait(_hub: &Hub, _code: &DeviceCode, _pause: &mut dyn FnMut(Duration) -> bool) -> Result<Grant, HubError> {
    Err(HubError::Protocol("not built yet".to_string()))
}
