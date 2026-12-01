//! The hub's endpoints as nibux calls them (RFC 8628 for the login): the device code, the token's poll, who is
//! logged in, the token revoked, the agent-capable models. (Not built yet: each call refuses.)
use crate::{HubError, Token};
use nibux_tls::{Address, Tls};
use serde_json::Value;

/// The hub at one address, reached with the session's anchors and proxies.
#[derive(Debug, Clone)]
pub struct Hub {
    address: Address,
    #[allow(dead_code)]
    tls: Tls,
}

/// What the hub gives to start a login: the code the person types, where, and how often to ask.
#[derive(Debug, Clone, PartialEq)]
pub struct DeviceCode {
    pub device_code: String,
    pub user_code: String,
    pub verification_uri: String,
    pub verification_uri_complete: Option<String>,
    pub expires_in: u64,
    pub interval: u64,
}

/// The person's account on the hub.
#[derive(Debug, Clone, PartialEq)]
pub struct Account {
    pub id: String,
    pub display_name: String,
}

/// A login granted.
#[derive(Debug, Clone, PartialEq)]
pub struct Grant {
    pub token: Token,
    pub expires_in: u64,
    pub scope: String,
    pub account: Account,
}

/// One poll's answer.
#[derive(Debug, Clone, PartialEq)]
pub enum Poll {
    Pending,
    SlowDown,
    Granted(Grant),
}

/// Who the hub says the token belongs to, and until when.
#[derive(Debug, Clone, PartialEq)]
pub struct WhoAmI {
    pub account: Account,
    pub expires_at: Value,
    pub scope: String,
}

fn not_built() -> HubError {
    HubError::Protocol("not built yet".to_string())
}

impl Hub {
    pub fn new(url: &str, tls: Tls) -> Result<Hub, HubError> {
        let address = Address::parse(url).map_err(|e| HubError::Address(format!("hub_url: {e}")))?;
        Ok(Hub { address, tls })
    }

    pub fn name(&self) -> String {
        self.address.origin()
    }

    pub fn device_code(&self) -> Result<DeviceCode, HubError> {
        Err(not_built())
    }

    pub fn poll(&self, _code: &DeviceCode) -> Result<Poll, HubError> {
        Err(not_built())
    }

    pub fn whoami(&self, _token: &Token) -> Result<WhoAmI, HubError> {
        Err(not_built())
    }

    pub fn revoke(&self, _token: &Token) -> Result<(), HubError> {
        Err(not_built())
    }

    pub fn agent_models(&self, _token: &Token) -> Result<Vec<Value>, HubError> {
        Err(not_built())
    }
}
