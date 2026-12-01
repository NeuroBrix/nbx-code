//! `nibux login`: a code asked of the hub, shown with the page to type it on (opened in the browser when nibux runs
//! at a terminal — never required), then the hub polled until the person confirms it; Ctrl-C stops the wait.
use crate::args::Options;
use nibux_hub::store::{self, Stored};
use nibux_hub::{plain, DeviceCode, Hub};
use std::io::IsTerminal;
use std::path::Path;
use std::time::{Duration, Instant};

/// How often a pause looks for a Ctrl-C.
const GLANCE: Duration = Duration::from_millis(100);

pub(super) fn login(options: &Options, home: &Path, tls: nibux_tls::Tls) -> Result<u8, String> {
    store::writable(home)?;
    let hub = Hub::new(&options.hub_url, tls).map_err(|e| e.to_string())?;
    super::warn(&options.hub_url);
    let code = match hub.device_code() {
        Ok(code) => code,
        Err(e) => return Ok(super::failed(&e)),
    };
    show(&options.hub_url, &code);
    crate::interrupt::install();
    let grant = match nibux_hub::login::wait(&hub, &code, &mut paused) {
        Ok(grant) => grant,
        Err(e) => return Ok(super::failed(&e)),
    };
    let stored = Stored::of(&options.hub_url, grant, store::now());
    store::write(home, &stored)?;
    println!("logged in as {} on {}, expires on {}", plain(&stored.account.display_name), stored.hub, store::day(stored.expires_at));
    Ok(super::DONE)
}

/// The code and where to type it; the page opened when nibux runs at a terminal.
fn show(hub: &str, code: &DeviceCode) {
    let page = plain(&code.verification_uri);
    let complete = code.verification_uri_complete.as_deref().map(plain);
    println!("Logging in to {hub}.\nYour one-time code: {}", plain(&code.user_code));
    match &complete {
        Some(complete) => println!("Open {page} and type the code there, or open {complete}"),
        None => println!("Open {page} and type the code there"),
    }
    if browsed(complete.as_deref().unwrap_or(&page)) {
        println!("(the page was opened in your browser)");
    }
    println!("Waiting for the code to be confirmed on the hub (Ctrl-C stops)...");
}

/// Waits `wait`, glancing for a Ctrl-C: false when one was pressed.
fn paused(wait: Duration) -> bool {
    let end = Instant::now() + wait;
    loop {
        if crate::interrupt::presses() > 0 {
            return false;
        }
        let now = Instant::now();
        if now >= end {
            return true;
        }
        std::thread::sleep(GLANCE.min(end - now));
    }
}

/// The page opened in the person's browser, best-effort: only an `http(s)://` address, only at a terminal (a script's
/// run opens nothing). `xdg-open`, `open`, or on Windows the URL handler itself (no shell parses the address).
fn browsed(url: &str) -> bool {
    let address = url.starts_with("https://") || url.starts_with("http://");
    if !address || url.contains(char::is_whitespace) || !std::io::stdin().is_terminal() || !std::io::stdout().is_terminal() {
        return false;
    }
    let mut command = if cfg!(target_os = "macos") {
        std::process::Command::new("open")
    } else if cfg!(windows) {
        let mut handler = std::process::Command::new("rundll32");
        handler.arg("url.dll,FileProtocolHandler");
        handler
    } else {
        std::process::Command::new("xdg-open")
    };
    let null = std::process::Stdio::null;
    match command.arg(url).stdin(null()).stdout(null()).stderr(null()).spawn() {
        Ok(mut child) => {
            std::thread::spawn(move || child.wait());              // reaped when it ends, never waited on
            true
        }
        Err(_) => false,
    }
}
