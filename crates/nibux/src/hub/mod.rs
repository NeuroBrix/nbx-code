//! The hub's commands: `nibux login`, `logout`, `whoami`, `models`, `models get <org/name>` (the device login of the
//! NeuroBrix hub, RFC 8628; the client is `nibux-hub`). The login is kept in `~/.nibux/hub.json`; its token is sent
//! only to the hub that gave it, and never shown (`nbxu_…` and its last 4 at most).
//!
//! Exit codes: 0 done; 1 not logged in (no login, the hub no longer accepts it, or the code was refused or ran out),
//! or a model's licence not accepted; 4 failed (the hub could not be reached, refused, or answered outside the
//! contract; the model's file could not be fetched, or is not the hub's); 5 the login or the model's fetch stopped by
//! Ctrl-C; 64 a refusal before anything started (usage, a setting, the token file's place, the download folder).
//! `models get`, once the file is fetched, exits with `neurobrix import`'s own code (0 when there is no `neurobrix` to run: the file is kept).
mod folder;
mod get;
mod login;

use crate::args::{Command, Options};
use nibux_hub::store::{self, Stored};
use nibux_hub::{plain, Hub, HubError};
use std::path::Path;

pub(crate) const DONE: u8 = 0;
pub(crate) const NOT_LOGGED_IN: u8 = 1;
pub(crate) const FAILED: u8 = 4;
pub(crate) const STOPPED: u8 = 5;

/// One of the hub's commands, as `options` say.
pub(crate) fn run(options: &Options) -> Result<u8, String> {
    let home = crate::home::from_user_database()?;
    let tls = crate::tls::tls_for(options)?;
    match options.command {
        Command::Login => login::login(options, &home, tls),
        Command::Logout => logout(options, &home, tls),
        Command::Whoami => whoami(options, &home, tls),
        _ if !options.subject.is_empty() => get::get(options, &home, tls),
        _ => models(options, &home, tls),
    }
}

/// Said once, when the hub is another machine reached over plain http.
fn warn(hub: &str) {
    if let Some(warning) = crate::in_clear::hub_warning(hub) {
        eprintln!("nibux: {warning}");
    }
}

/// A hub's answer that ends the command: said on standard error, its exit code.
fn failed(error: &HubError) -> u8 {
    eprintln!("nibux: {error}");
    match error {
        HubError::LoginAgain { .. } | HubError::Denied | HubError::CodeExpired => NOT_LOGGED_IN,
        HubError::Stopped => STOPPED,
        _ => FAILED,
    }
}

/// The person's login and its hub; `None` (said) when there is none. A `hub_url` given that names another hub than
/// the one that gave the token is refused by name: the token is never sent to another.
fn logged_in(options: &Options, home: &Path, tls: nibux_tls::Tls) -> Result<Option<(Hub, Stored)>, String> {
    let Some(stored) = store::read(home)? else {
        eprintln!("nibux: not logged in to a hub: log in with `nibux login`");
        return Ok(None);
    };
    if let Some(origin) = options.origins.get("hub_url").filter(|_| options.hub_url != stored.hub) {
        return Err(format!("you are logged in on {}, and hub_url ({origin}) names {}: nibux sends your token only to the hub \
                            that gave it; log in on {} with `nibux login`, or leave hub_url unset to use {}",
                           stored.hub, options.hub_url, options.hub_url, stored.hub));
    }
    warn(&stored.hub);
    let hub = Hub::new(&stored.hub, tls).map_err(|e| format!("{}: {e}", store::SHOWN))?;
    Ok(Some((hub, stored)))
}

/// The two reasons a hub gives for a token it will never take again: the login kept for it is removed (`store::remove`,
/// a link refused) and the person told why, then to log in again. Another `401` is said as it is, the file kept.
fn refused_login(home: &Path, error: &HubError) -> u8 {
    let HubError::LoginAgain { hub, why } = error else { return failed(error) };
    let reason = match why.as_str() {
        "token_expired" => format!("your login on {hub} expired"),
        "invalid_token" => format!("the hub {hub} no longer knows this token (revoked, or not one it gave)"),
        _ => return failed(error),
    };
    match store::remove(home) {
        Ok(_) => eprintln!("nibux: {reason}: {} removed; log in again with `nibux login`", store::SHOWN),
        Err(e) => eprintln!("nibux: {reason}; {} could not be removed ({e}); log in again with `nibux login`", store::SHOWN),
    }
    NOT_LOGGED_IN
}

/// `nibux whoami`: who the hub says is logged in, and until when.
fn whoami(options: &Options, home: &Path, tls: nibux_tls::Tls) -> Result<u8, String> {
    let Some((hub, stored)) = logged_in(options, home, tls)? else { return Ok(NOT_LOGGED_IN) };
    match hub.whoami(&stored.token) {
        Ok(me) => {
            println!("logged in as {} on {}, expires on {}", plain(&me.account.display_name), stored.hub,
                     store::day(me.expires_at.seconds));
            Ok(DONE)
        }
        Err(e @ HubError::Unreached { .. }) => {
            eprintln!("nibux: {e}\nnibux: {} holds a login as {} on {}, until {}", store::SHOWN, plain(&stored.account.display_name),
                      stored.hub, store::day(stored.expires_at));
            Ok(FAILED)
        }
        Err(e) => Ok(refused_login(home, &e)),
    }
}

/// `nibux models`: the models the hub lets the coding agent propose, one per line.
fn models(options: &Options, home: &Path, tls: nibux_tls::Tls) -> Result<u8, String> {
    let Some((hub, stored)) = logged_in(options, home, tls)? else { return Ok(NOT_LOGGED_IN) };
    match hub.agent_models(&stored.token) {
        Ok(list) if list.models.is_empty() => println!("{} lists no model for the coding agent", stored.hub),
        Ok(list) => list.models.iter().for_each(|model| println!("{}", nibux_hub::models::line(model))),
        Err(e) => return Ok(refused_login(home, &e)),
    }
    Ok(DONE)
}

/// `nibux logout`: the token revoked on its hub, then the file removed — removed even when the hub cannot be reached,
/// and then the token still valid is said, with where to revoke it.
fn logout(options: &Options, home: &Path, tls: nibux_tls::Tls) -> Result<u8, String> {
    let Some((hub, stored)) = logged_in(options, home, tls)? else { return Ok(NOT_LOGGED_IN) };
    let revoked = hub.revoke(&stored.token);
    store::remove(home)?;
    match revoked {
        Ok(()) => println!("logged out of {}: the token was revoked on the hub and {} removed", stored.hub, store::SHOWN),
        Err(HubError::LoginAgain { why, .. }) => {
            println!("logged out of {}: the hub no longer accepted the token ({why}); {} removed", stored.hub, store::SHOWN);
        }
        Err(e) => {
            eprintln!("nibux: {e}\nnibux: {} was removed, but the token was NOT revoked: it stays valid until {}, or until you \
                       revoke it on the hub's account page ({}/account)", store::SHOWN, store::day(stored.expires_at), stored.hub);
            return Ok(FAILED);
        }
    }
    Ok(DONE)
}
