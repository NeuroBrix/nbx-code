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
    let stored = Stored::of(&options.hub_url, grant);
    store::write(home, &stored)?;
    println!("logged in as {} on {}, expires on {}", plain(&stored.account.display_name), stored.hub, store::day(stored.expires_at));
    Ok(super::DONE)
}

/// The code and where to type it; the page opened when nibux runs at a terminal.
fn show(hub: &str, code: &DeviceCode) {
    print!("{}", shown(hub, code));
    if to_open(hub, code).is_some_and(|page| browsed(&page)) {
        println!("(the page was opened in your browser)");
    }
    println!("Waiting for the code to be confirmed on the hub (Ctrl-C stops)...");
}

/// What the person reads: the hub's code and pages, each escaped (`nibux_trust::safe`: no control character repaints
/// the terminal, no invisible one reorders the address); a page not on the hub is said to be elsewhere.
fn shown(hub: &str, code: &DeviceCode) -> String {
    let safe = nibux_trust::safe;
    let page = safe(&code.verification_uri);
    let mut out = format!("Logging in to {hub}.\nYour one-time code: {}\n", safe(&code.user_code));
    match code.verification_uri_complete.as_deref().map(safe) {
        Some(complete) => out.push_str(&format!("Open {page} and type the code there, or open {complete}\n")),
        None => out.push_str(&format!("Open {page} and type the code there\n")),
    }
    if to_open(hub, code).is_none() {
        out.push_str(&format!("(that page is not on {hub}: nibux does not open it; check where it leads before typing the code)\n"));
    }
    out
}

/// The page nibux may open in the browser: the hub's page with the code in it (else the plain one), only when it is
/// on the hub nibux was told to use — the same scheme, host and port. A hub's answer naming another site is shown,
/// never opened.
fn to_open(hub: &str, code: &DeviceCode) -> Option<String> {
    let page = code.verification_uri_complete.as_deref().unwrap_or(&code.verification_uri);
    let origin = |url: &str| nibux_tls::Address::parse(url).ok().map(|address| address.origin());
    match (origin(hub), origin(page)) {
        (Some(hub), Some(at)) if hub == at => Some(page.to_string()),
        _ => None,
    }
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

#[cfg(test)]
mod tests {
    use super::{shown, to_open};
    use nibux_hub::DeviceCode;

    fn code(page: &str, complete: &str) -> DeviceCode {
        DeviceCode { device_code: "d".to_string(), user_code: "CLVP-MJXH".to_string(), verification_uri: page.to_string(),
                     verification_uri_complete: Some(complete.to_string()), expires_in: 900, interval: 5 }
    }

    /// The page is opened only when it is on the hub nibux was told to use: the same scheme, host and port. A hub's
    /// answer naming another site is shown (escaped), never opened.
    #[test]
    fn only_a_page_on_the_configured_hub_is_opened() {
        let hub = "https://hub.example";
        let ours = code("https://hub.example/device", "https://hub.example/device?code=CLVP-MJXH");
        assert_eq!(to_open(hub, &ours).as_deref(), Some("https://hub.example/device?code=CLVP-MJXH"));
        for elsewhere in ["https://evil.example/device?code=CLVP-MJXH", "http://hub.example/device", "https://hub.example:8443/device",
                          "https://hub.example@evil.example/device", "https://hub.example.evil.example/device", "javascript:alert(1)"] {
            assert_eq!(to_open(hub, &code(elsewhere, elsewhere)), None, "{elsewhere}");
        }
    }

    /// What the hub sends is printed escaped: no control character repaints the terminal, no invisible character
    /// reorders the address the person reads.
    #[test]
    fn the_hubs_code_and_pages_are_shown_escaped() {
        let tricky = code("https://hub.example/device\u{1b}[2J", "https://hub.example/\u{202e}lmth.device");
        let text = shown("https://hub.example", &tricky);
        assert!(!text.contains('\u{1b}') && !text.contains('\u{202e}'), "{text:?}");
        assert!(text.contains("\\x1b") && text.contains("\\u{202e}"), "{text:?}");
    }
}
