//! The chat's output: every write goes through the board, which keeps the one status line at the bottom while a
//! task runs (design page §19).
use nibux_view::{Role, Theme, Weight};
use std::io::{self, Write};
use std::sync::{Arc, Mutex};
use std::time::Instant;

/// The one status line at the bottom while a task runs (model · elapsed · last speed · sandbox · grammar ✓); every
/// other write clears it first and draws it again after a whole line. Never drawn when the output is not a terminal.
#[derive(Clone)]
pub(super) struct Board(Arc<Mutex<Status>>);

struct Status {
    live: bool,
    active: bool,
    shown: bool,
    started: Instant,
    rate: Option<f64>,
    label: (String, String),
    theme: Theme,
    /// The terminal's width: the line is cut to one column less, so the cursor never wraps.
    width: usize,
}

impl Board {
    pub(super) fn new(live: bool, theme: Theme, width: usize, model: &str, level: &str, shaped: bool) -> Board {
        let grammar = if shaped { " · grammar ✓" } else { "" };
        Board(Arc::new(Mutex::new(Status { live, active: false, shown: false, started: Instant::now(), rate: None, theme, width,
                                           label: (model.to_string(), format!("sandbox {level}{grammar}")) })))
    }

    pub(super) fn write(&self, text: &str) {
        let Ok(mut s) = self.0.lock() else { return };
        let mut out = io::stdout().lock();
        if s.shown {
            let _ = write!(out, "\r\x1b[2K");
            s.shown = false;
        }
        let _ = write!(out, "{text}");
        if s.live && s.active && text.ends_with('\n') {
            s.draw(&mut out);
        }
        let _ = out.flush();
    }

    pub(super) fn tick(&self) {
        let Ok(mut s) = self.0.lock() else { return };
        if s.live && s.active {
            let mut out = io::stdout().lock();
            let _ = write!(out, "\r\x1b[2K");
            s.draw(&mut out);
            let _ = out.flush();
        }
    }

    pub(super) fn set(&self, active: bool) {
        if let Ok(mut s) = self.0.lock() {
            if active && !s.active {
                s.started = Instant::now();
            }
            s.active = active;
        }
        if !active {
            self.write("");
        }
    }

    /// The model the line names, after a switch (`/model`, `/resume`).
    pub(super) fn relabel(&self, model: &str) {
        if let Ok(mut s) = self.0.lock() {
            s.label.0 = model.to_string();
        }
    }

    pub(super) fn rate(&self, rate: f64) {
        if let Ok(mut s) = self.0.lock() {
            s.rate = Some(rate);
        }
    }
}

impl Status {
    fn draw(&mut self, out: &mut impl Write) {
        let secs = self.started.elapsed().as_secs();
        let rate = self.rate.map(|r| format!(" · {r:.1} tok/s")).unwrap_or_default();
        let line = format!("{} · {}:{:02}{rate} · {}", self.label.0, secs / 60, secs % 60, self.label.1);
        let line = nibux_view::cut(&line, self.width.saturating_sub(1));
        let _ = write!(out, "{}", self.theme.paint(Role::Dim, Weight { bold: false, italic: true }, &line));
        self.shown = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn status(width: usize) -> Status {
        Status { live: true, active: true, shown: false, started: Instant::now(), rate: Some(54.2), theme: Theme::plain(),
                 width, label: ("Qwen/Qwen3-Coder-30B-A3B-Instruct".into(), "sandbox project · grammar ✓".into()) }
    }

    /// The status line is redrawn in place (carriage return, erase line): a line wider than the terminal wraps, the
    /// erase clears only its last row, and every tick leaves one more row behind (seen on a 60-column take,
    /// 2026-11-12). It is cut to the width less one column, so the cursor never wraps.
    #[test]
    fn the_status_line_never_wraps_the_terminal() {
        for width in [40, 60, 72, 100] {
            let mut out = Vec::new();
            status(width).draw(&mut out);
            let shown = String::from_utf8(out).unwrap();
            assert!(nibux_view::visible_width(&shown) < width, "{width}: {shown:?}");
        }
        let mut out = Vec::new();
        status(200).draw(&mut out);
        assert!(String::from_utf8(out).unwrap().ends_with("grammar ✓"), "a wide terminal shows it whole");
    }
}
