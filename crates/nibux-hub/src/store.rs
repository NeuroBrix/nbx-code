//! The person's login, kept in `~/.nibux/hub.json`. (Not built yet.)
use crate::{Account, Grant, Token};
use serde_json::Value;
use std::path::{Path, PathBuf};

pub const SHOWN: &str = "~/.nibux/hub.json";

#[derive(Debug, Clone, PartialEq)]
pub struct Stored {
    pub hub: String,
    pub token: Token,
    pub expires_at: u64,
    pub scope: String,
    pub account: Account,
}

impl Stored {
    pub fn of(hub: &str, grant: Grant, now: u64) -> Stored {
        Stored { hub: hub.to_string(), token: grant.token, expires_at: now.saturating_add(grant.expires_in), scope: grant.scope,
                 account: grant.account }
    }
}

pub fn file(home: &Path) -> PathBuf {
    home.join(".nibux").join("hub.json")
}

pub fn writable(_home: &Path) -> Result<(), String> {
    Err("not built yet".to_string())
}

pub fn read(_home: &Path) -> Result<Option<Stored>, String> {
    Ok(None)
}

pub fn write(_home: &Path, _stored: &Stored) -> Result<(), String> {
    Err("not built yet".to_string())
}

pub fn remove(_home: &Path) -> Result<bool, String> {
    Err("not built yet".to_string())
}

pub fn now() -> u64 {
    0
}

pub fn day(_seconds: u64) -> String {
    String::new()
}

pub fn expiry_day(_said: &Value, _stored: u64) -> String {
    String::new()
}
