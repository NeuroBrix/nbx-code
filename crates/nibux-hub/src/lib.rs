//! The NeuroBrix hub, as nibux is its client: the device login (OAuth 2.0 Device Authorization Grant, RFC 8628), the
//! person's token kept in `~/.nibux/hub.json`, who is logged in, the agent-capable models, a licence accepted, a
//! model's file fetched.
//!
//! CONTRACT (a brick of NBX Code; it SPEAKS to the hub and keeps the token — what to do with the answers is the
//! caller's).
//! - Takes: the hub's address (`https://neurobrix.org` by default, the person's setting `hub_url`), a `Tls` (the
//!   anchors and proxies of nibux's own connections), the person's home.
//! - Gives: `Hub::device_code`, `login::wait` (the polling, `slow_down` raising the interval by 5 s), `Hub::whoami`,
//!   `Hub::revoke`, `Hub::agent_models`; `store::{read, write, remove}` for the token file; `licence::accept`;
//!   `Hub::download`, `Hub::licence`, `Hub::accept_licence` (`container`) and `fetch::fetch` (the file, over https,
//!   its sha256 checked, never sent the token).
//! - Every request is one connection (`Connection: close`), its body sent with a Content-Length, each read bounded in
//!   time and in size.
//! - The token is never said: `Token` shows `nbxu_…` and its last 4 characters, and whatever the hub says back is
//!   scrubbed of anything shaped as a token before it is shown.
//! - A `401` (`token_expired`, `invalid_token`) is `HubError::LoginAgain`: the person is told to run `nibux login`,
//!   never a silent fallback.
//! - The same client asks the package index for the latest `nbx-code` (`index`, the update check: one GET, nothing
//!   of the person sent), and `kept` reads and writes the person's small files under `~/.nibux` (no link followed,
//!   a new file renamed over the old).

mod client;
pub mod container;
pub mod fetch;
mod http;
pub mod index;
pub mod kept;
pub mod licence;
pub mod login;
pub mod models;
pub mod store;
mod token;

pub use client::{Account, AgentModel, AgentModels, DeviceCode, Expiry, Grant, Hub, Poll, WhoAmI};
pub use token::{scrub, Token};

use std::fmt;

/// The hub nibux logs in to when the person names none.
pub const DEFAULT_HUB: &str = "https://neurobrix.org";

/// The name the hub knows nibux by (shown on its `/device` page as NBX Code).
pub const CLIENT_ID: &str = "nibux";

/// What nibux asks to be allowed: the model list, and acting as the coding agent.
pub const SCOPE: &str = "models:read agent";

#[derive(Debug, Clone, PartialEq)]
pub enum HubError {
    /// The hub's address is not one nibux speaks to.
    Address(String),
    /// The hub could not be reached, or did not answer in time: what happened.
    Unreached { hub: String, why: String },
    /// The hub no longer accepts the token (`token_expired`, `invalid_token`): log in again.
    LoginAgain { hub: String, why: String },
    /// The person refused the code on the hub's page.
    Denied,
    /// The code ran out before it was confirmed.
    CodeExpired,
    /// The person stopped the login (Ctrl-C).
    Stopped,
    /// The hub refused the request: its status and what it said (scrubbed).
    Refused { status: u16, said: String },
    /// The hub's answer is not what the contract says.
    Protocol(String),
}

impl fmt::Display for HubError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            HubError::Address(why) | HubError::Protocol(why) => write!(f, "{why}"),
            HubError::Unreached { hub, why } => write!(f, "the hub {hub} could not be reached: {why}"),
            HubError::LoginAgain { hub, why } => {
                write!(f, "the hub {hub} no longer accepts your login ({why}): log in again with `nibux login`")
            }
            HubError::Denied => write!(f, "the code was refused on the hub's page: you are not logged in"),
            HubError::CodeExpired => write!(f, "the code expired before it was confirmed: run `nibux login` again"),
            HubError::Stopped => write!(f, "the login was stopped: you are not logged in"),
            HubError::Refused { status, said } => write!(f, "the hub refused the request ({status}): {said}"),
        }
    }
}

impl std::error::Error for HubError {}

/// `text` as a terminal may show it: whatever a hub sends, without control characters (no escape sequence reaches
/// the person's screen).
pub fn plain(text: &str) -> String {
    text.chars().filter(|c| !c.is_control()).collect()
}
