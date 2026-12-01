//! `nibux models get <org/name>`: one model's file fetched from the hub and handed to the engine.
//! 0. The size of the model's file is read from the hub's list of the agent's models (`containerBytes`): a model not
//!    listed there, or listed with no size, is refused by name before its link is asked; the fetch never takes more.
//! 1. The hub is asked for the file's link with the person's token (`Hub::download`).
//! 2. A licence the account has not accepted (`403 license_not_accepted`): the hub's licence is read, shown (the model,
//!    the licence, its page, each escaped) and asked at the terminal (`licence::accept`: `yes` typed, nothing else;
//!    without a terminal, refused by name). Accepted, it is recorded on the hub (`{"accept": true}`), and the link is
//!    asked again ONCE: a second refusal is said, never asked again. Refused: nothing is posted, exit 1.
//! 3. A file already at the hub's file name in the folder is never replaced: refused by name, with the command that
//!    installs it, nothing fetched (the fetch's last step never replaces one either: `fetch`).
//!    The file is fetched over https from the host the link names, which is never sent the token (`fetch`), into the
//!    person's folder or the engine's store (`folder.rs`), under the hub's file name checked to be a plain `.nbx`
//!    name, its sha256 always checked against the hub's (an answer without one is refused, nothing fetched), never
//!    more bytes than the size read in 0, within a deadline for the whole transfer (`fetch::deadline_for`). A
//!    deprecated model is said so. A Ctrl-C stops the fetch (`crate::interrupt`): the partial file is removed, exit 5.
//! 4. `neurobrix import --container <file> -- <org/name>` installs it (`engine::run`: outside the sandbox, the exact
//!    command said first; nibux never installs a model itself), and nibux exits with its code. Without `neurobrix`,
//!    where the file is and the command to run are said.
use super::{logged_in, refused_login, DONE, FAILED, STOPPED};
use crate::args::Options;
use nibux_hub::container::{Container, Download};
use nibux_hub::fetch::{Expected, Unfetched};
use nibux_hub::store::Stored;
use nibux_hub::Hub;
use std::io::{IsTerminal, Write};
use std::path::Path;
use std::time::{Duration, Instant};

/// The licence was not accepted (not typed `yes`, or no terminal to ask at).
const NOT_ACCEPTED: u8 = 1;

/// How often the progress line is drawn again, at a terminal.
const EVERY: Duration = Duration::from_millis(500);

pub(super) fn get(options: &Options, home: &Path, tls: nibux_tls::Tls) -> Result<u8, String> {
    let slug = options.subject.as_str();
    let folder = super::folder::folder(options, home)?;
    let Some((hub, stored)) = logged_in(options, home, tls.clone())? else { return Ok(super::NOT_LOGGED_IN) };
    let bytes = match published_size(&hub, &stored, slug, home) {
        Ok(bytes) => bytes,
        Err(code) => return Ok(code),
    };
    let (container, accepted_now) = match container(&hub, &stored, slug, home) {
        Ok(found) => found,
        Err(code) => return Ok(code),
    };
    let existing = folder.join(&container.file_name);
    if std::fs::symlink_metadata(&existing).is_ok() {
        let command = crate::command_line::shown(Path::new("neurobrix"), &import_args(&stored.hub, slug, &existing, false));
        eprintln!("nibux: {} already exists: nibux never replaces a container, and fetched nothing; to install that file, run \
                   {command}; to fetch the hub's again, move it away first", existing.display());
        return Ok(FAILED);
    }
    if let Some(deprecation) = &container.deprecation {
        let why = deprecation.reason.as_deref().map_or_else(String::new, |reason| format!(": {}", nibux_trust::safe(reason)));
        eprintln!("nibux: {slug} is deprecated since {}{why}", nibux_hub::store::day(deprecation.since.seconds));
    }
    println!("fetching {} for {slug} into {}", container.file_name, folder.display());
    let mut progress = Progress::new();
    let expected = Expected { sha256: &container.sha256, bytes };
    crate::interrupt::install();
    let stop = || crate::interrupt::presses() > 0;
    let fetched = nibux_hub::fetch::fetch(&container.url, &tls, &folder, &container.file_name, expected, &stop,
                                          &mut |done, total| progress.show(done, total));
    progress.end();
    let fetched = match fetched {
        Ok(fetched) => fetched,
        Err(Unfetched::Stopped) => {
            eprintln!("nibux: the fetch of {slug} was stopped (Ctrl-C): the partial file was removed, nothing is installed");
            return Ok(STOPPED);
        }
        Err(Unfetched::Failed(why)) => {
            eprintln!("nibux: {why}");
            return Ok(FAILED);
        }
    };
    println!("{slug}: {} ({}), sha256 {} (verified against the hub's)", fetched.path.display(), size(fetched.bytes), fetched.sha256);
    Ok(imported(&stored.hub, slug, &fetched.path, accepted_now))
}

/// The size of `slug`'s file as the hub publishes it in its list of the agent's models (read strictly: a record
/// without `containerBytes` fails the list); else the exit code, said: not listed, or listed with a size of 0.
fn published_size(hub: &Hub, stored: &Stored, slug: &str, home: &Path) -> Result<u64, u8> {
    let list = hub.agent_models(&stored.token).map_err(|e| refused_login(home, &e))?;
    match list.models.iter().find(|model| model.slug == slug) {
        Some(model) if model.container_bytes > 0 => Ok(model.container_bytes),
        Some(_) => {
            eprintln!("nibux: {} publishes no size for {slug}'s file (containerBytes 0): nibux fetches a model only within the \
                       size the hub publishes for it; nothing is fetched", stored.hub);
            Err(FAILED)
        }
        None => {
            eprintln!("nibux: {slug} is not listed among {}'s models for the coding agent (nibux models): nibux fetches a model \
                       only within the size the hub publishes there for its file; nothing is fetched", stored.hub);
            Err(FAILED)
        }
    }
}

/// The link to `slug`'s file, the licence asked and recorded first when the hub asks for it, and whether the person
/// typed `yes` to it in this run; else the exit code, said.
fn container(hub: &Hub, stored: &Stored, slug: &str, home: &Path) -> Result<(Container, bool), u8> {
    let token = &stored.token;
    match hub.download(token, slug) {
        Ok(Download::Ready(container)) => return Ok((container, false)),
        Ok(Download::LicenceNotAccepted) => {}
        Err(e) => return Err(refused_login(home, &e)),
    }
    let licence = hub.licence(token, slug).map_err(|e| refused_login(home, &e))?;
    let mut typed_yes = false;
    if !licence.accepted {
        let named = match (&licence.name, &licence.id) {
            (Some(name), Some(id)) if name != id => format!("{name} ({id})"),
            (Some(name), _) => name.clone(),
            (None, Some(id)) => id.clone(),
            (None, None) => {
                eprintln!("nibux: the hub asks for {slug}'s licence to be accepted, and names none: nothing to accept, nothing fetched");
                return Err(FAILED);
            }
        };
        let terminal = std::io::stdin().is_terminal() && std::io::stderr().is_terminal();
        let asked = nibux_hub::licence::accept(slug, &named, licence.url.as_deref(), terminal, &mut std::io::stdin().lock(),
                                               &mut std::io::stderr());
        if let Err(why) = asked {
            eprintln!("nibux: {why}");
            return Err(NOT_ACCEPTED);
        }
        hub.accept_licence(token, slug).map_err(|e| refused_login(home, &e))?;
        typed_yes = true;
        println!("the licence {} of {slug} is accepted: recorded on {} for your account", nibux_trust::safe(&named), stored.hub);
    }
    match hub.download(token, slug) {
        Ok(Download::Ready(container)) => Ok((container, typed_yes)),
        Ok(Download::LicenceNotAccepted) => {
            eprintln!("nibux: the hub still refuses {slug} for its licence, after recording your acceptance: nibux asks once and \
                       stops here; run nibux models get {slug} again later, or accept the licence on the model's page on {}", stored.hub);
            Err(FAILED)
        }
        Err(e) => Err(refused_login(home, &e)),
    }
}

/// The file handed to the engine (`import_args`); its exit code. Without `neurobrix`, the file is kept and the command
/// to run is said: 0, the file is there.
fn imported(hub: &str, slug: &str, file: &Path, accepted_now: bool) -> u8 {
    let args = import_args(hub, slug, file, accepted_now);
    let command = crate::command_line::shown(Path::new("neurobrix"), &args);
    match crate::engine::neurobrix(&format!("run {command} to install it")) {
        Ok(neurobrix) => crate::engine::run(&neurobrix, &args, "nibux models get", "it installs the model into the engine's cache"),
        Err(why) => {
            eprintln!("nibux: {slug} is fetched and verified, not installed: the file is {}\nnibux: {why}", file.display());
            DONE
        }
    }
}

/// `neurobrix import --container <file>`, with `--registry <hub>` when the hub is not the engine's default (so the
/// engine checks the file against the hub it came from), and `--accept-license` only when the person typed `yes` to
/// this licence in this same run (their consent, already recorded by the hub: the engine does not ask a second time;
/// never otherwise); then `--` and the model, which no option of the engine can then be read from (the engine's
/// argparse takes `--` so).
fn import_args(hub: &str, slug: &str, file: &Path, accepted_now: bool) -> Vec<String> {
    let mut args = vec!["import".to_string(), "--container".to_string(), file.display().to_string()];
    if hub != nibux_hub::DEFAULT_HUB {
        args.extend(["--registry".to_string(), hub.to_string()]);
    }
    if accepted_now {
        args.push("--accept-license".to_string());
    }
    args.extend(["--".to_string(), slug.to_string()]);
    args
}

/// `bytes` as a person reads a size: GB, MB or bytes.
fn size(bytes: u64) -> String {
    match bytes {
        n if n >= 1_000_000_000 => format!("{:.1} GB", n as f64 / 1e9),
        n if n >= 1_000_000 => format!("{:.1} MB", n as f64 / 1e6),
        n => format!("{n} bytes"),
    }
}

/// The fetch's progress, one line drawn again in place at most every `EVERY` (and once at the end), only when standard
/// error is a terminal.
struct Progress {
    terminal: bool,
    drawn: Option<Instant>,
    latest: (u64, Option<u64>),
}

impl Progress {
    fn new() -> Progress {
        Progress { terminal: std::io::stderr().is_terminal(), drawn: None, latest: (0, None) }
    }

    fn show(&mut self, done: u64, total: Option<u64>) {
        self.latest = (done, total);
        if self.terminal && self.drawn.is_none_or(|drawn| drawn.elapsed() >= EVERY) {
            self.draw();
        }
    }

    fn draw(&mut self) {
        self.drawn = Some(Instant::now());
        let (done, total) = self.latest;
        let of = total.map_or_else(String::new, |total| format!(" of {}", size(total)));
        let _ = write!(std::io::stderr(), "\r\x1b[Kfetched {}{of}", size(done));
    }

    fn end(&mut self) {
        if self.drawn.is_some() {
            self.draw();
            let _ = writeln!(std::io::stderr());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::size;

    #[test]
    fn a_size_is_said_in_gb_mb_or_bytes() {
        assert_eq!((size(15_231_233_024), size(2_500_000), size(36)), ("15.2 GB".to_string(), "2.5 MB".to_string(), "36 bytes".to_string()));
    }
}
