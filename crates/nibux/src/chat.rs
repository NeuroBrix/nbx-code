//! `nibux chat`: one session a person watches and continues, message after message, on the screen of design §19.
use crate::args::Options;
use crate::session::Session;
use nibux_loop::{Asker, LoopEvent};
use nibux_view::{Role, Screen, Theme, Weight};
use std::cell::RefCell;
use std::io::{self, BufRead, IsTerminal, Write};
use std::process::{Command, Stdio};
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use nibux_api::Cancel;
use std::time::{Duration, Instant};

/// The theme of this output: plain when NO_COLOR is set or the output is not a terminal; else the one asked.
pub(crate) fn theme(options: &Options) -> Theme {
    let off = std::env::var_os("NO_COLOR").is_some_and(|v| !v.is_empty()) || !io::stdout().is_terminal();
    if off { Theme::plain() } else { Theme::named(&options.theme).unwrap_or_else(Theme::dark) }
}

/// The terminal's width in columns (`stty size` on the controlling terminal); 100 when it cannot be read.
pub(crate) fn width() -> usize {
    let tty = std::fs::File::open("/dev/tty").ok().filter(|_| io::stdout().is_terminal());
    let read = tty.and_then(|t| Command::new("/bin/stty").arg("size").stdin(Stdio::from(t)).output().ok());
    read.and_then(|o| String::from_utf8_lossy(&o.stdout).split_whitespace().nth(1).and_then(|c| c.parse().ok()))
        .filter(|c: &usize| *c >= 40).unwrap_or(100)
}

/// The one status line at the bottom while a task runs (model · elapsed · last speed · sandbox · grammar ✓); every
/// other write clears it first and draws it again after a whole line. Never drawn when the output is not a terminal.
#[derive(Clone)]
struct Board(Arc<Mutex<Status>>);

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
    fn new(live: bool, theme: Theme, width: usize, model: &str, level: &str, shaped: bool) -> Board {
        let grammar = if shaped { " · grammar ✓" } else { "" };
        Board(Arc::new(Mutex::new(Status { live, active: false, shown: false, started: Instant::now(), rate: None, theme, width,
                                           label: (model.to_string(), format!("sandbox {level}{grammar}")) })))
    }

    fn write(&self, text: &str) {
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

    fn tick(&self) {
        let Ok(mut s) = self.0.lock() else { return };
        if s.live && s.active {
            let mut out = io::stdout().lock();
            let _ = write!(out, "\r\x1b[2K");
            s.draw(&mut out);
            let _ = out.flush();
        }
    }

    fn set(&self, active: bool) {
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

    fn rate(&self, rate: f64) {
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

/// The person at the terminal: a call that asks is allowed on `y`, refused on anything else (the end of input too).
/// The question shows what would be done, whole; the status line pauses while it waits.
struct Person {
    screen: Rc<RefCell<Screen>>,
    board: Board,
}

impl Asker for Person {
    fn ask(&mut self, tool: &str, arguments: &str, rule: &str) -> bool {
        self.board.set(false);
        let question = self.screen.borrow_mut().question(tool, arguments, rule);
        self.board.write(&question);
        let mut answer = String::new();
        let yes = io::stdin().lock().read_line(&mut answer).is_ok() && answer.trim().eq_ignore_ascii_case("y");
        self.board.set(true);
        yes
    }
}

pub(crate) fn chat(options: &Options) -> Result<u8, String> {
    let mut session = Session::open(options, &mut ask_trust)?;
    let theme = theme(options);
    let columns = width();
    let screen = Rc::new(RefCell::new(Screen::new(theme, columns)));
    let model = options.model.clone().unwrap_or_default();
    let board = Board::new(theme.colour(), theme, columns, &model, session.level, options.calls == nibux_loop::Calls::Required);
    let ticker = board.clone();
    std::thread::spawn(move || loop {
        std::thread::sleep(Duration::from_secs(1));
        ticker.tick();
    });
    board.write(&format!("{}\n", screen.borrow().banner(&model, crate::args::server_place(options.base_url.as_deref().unwrap_or("")), session.level)));
    for (_, why) in &session.mcp_refused {                      // an MCP server that failed at start: said, the chat goes on
        board.write(&format!("{why}\n"));
    }
    for contact in &session.mcp_remote {                        // a host not on this machine, reached: said (review finding M9-1)
        board.write(&format!("{}\n", crate::session::remote_line(contact)));
    }
    let running = watch_interrupts(board.clone(), session.journal.path().display().to_string(), session.mcp_stopper());
    let mut person = Person { screen: Rc::clone(&screen), board: board.clone() };
    loop {
        let next = next_message(&screen.borrow(), &board);      // the borrow ends here, before the task runs
        let Some(task) = next else { break };
        board.set(true);
        let cancel = Cancel::new();
        set_running(&running, Some(cancel.clone()));
        let outcome = session.run(&task, options, cancel, &mut person, &mut |event| {
            if let LoopEvent::Turn { writing, generated, .. } = event {
                if *writing >= nibux_view::SPEED_SECONDS && *generated >= nibux_view::SPEED_TOKENS {
                    board.rate(*generated as f64 / writing);
                }
            }
            board.write(&screen.borrow_mut().event(event));
        });
        set_running(&running, None);
        board.set(false);
        board.write(&screen.borrow_mut().ended(&outcome));
    }
    board.write(&format!("\nsession: {}\n", session.journal.path().display()));
    Ok(0)
}

/// The question of trust (design page §29) asked on the terminal: only `y` or `yes` is a yes.
fn ask_trust(question: &str) -> bool {
    print!("{question} ");
    let _ = io::stdout().flush();
    let mut answer = String::new();
    io::stdin().lock().read_line(&mut answer).is_ok() && matches!(answer.trim().to_lowercase().as_str(), "y" | "yes")
}

/// The task running now, if any: what a Ctrl-C cancels.
type Running = Arc<Mutex<Option<Cancel>>>;

fn set_running(running: &Running, cancel: Option<Cancel>) {
    if let Ok(mut r) = running.lock() {
        *r = cancel;
    }
}

/// The longest a quitting Ctrl-C waits for the MCP servers to be stopped.
const SERVERS_STOP: Duration = Duration::from_secs(2);

/// Ctrl-C (design page §21): during a task, the first cancels it and the session goes on; a second in the same
/// task, or one at the prompt, quits — the journal's path said, every event already on disk.
fn watch_interrupts(board: Board, journal: String, servers: nibux_mcp::Stopper) -> Running {
    crate::interrupt::install();
    let running: Running = Arc::new(Mutex::new(None));
    let shared = Arc::clone(&running);
    std::thread::spawn(move || {
        let mut seen = 0;
        loop {
            std::thread::sleep(Duration::from_millis(50));
            let now = crate::interrupt::presses();
            if now == seen {
                continue;
            }
            seen = now;
            let task = shared.lock().ok().and_then(|r| r.clone());
            match task {
                Some(cancel) if !cancel.is_cancelled() => {
                    cancel.cancel();
                    board.write("\n  (interrupted: the task stops; Ctrl-C again quits)\n");
                }
                _ => quit(&board, &journal, &servers),
            }
        }
    });
    running
}

/// Quit on Ctrl-C: an exit runs no drop, so the MCP servers are stopped first (their process groups, what was made
/// for them), bounded by `SERVERS_STOP` (review finding M9-4).
fn quit(board: &Board, journal: &str, servers: &nibux_mcp::Stopper) -> ! {
    board.write(&format!("\n\nsession: {journal}\n"));
    servers.stop_within(SERVERS_STOP);
    std::process::exit(130);
}

/// The next message the person types; `None` at /quit or at the end of input. Empty lines are passed over. On a
/// terminal the typed line is drawn again as the request's band; elsewhere the band is written after it.
fn next_message(screen: &Screen, board: &Board) -> Option<String> {
    loop {
        board.write(&format!("\n{}", screen.prompt()));
        let mut line = String::new();
        if io::stdin().lock().read_line(&mut line).ok()? == 0 {
            return None;
        }
        match line.trim() {
            "" => {}
            "/quit" => return None,
            task => {
                let redraw = if io::stdout().is_terminal() && io::stdin().is_terminal() { "\x1b[1A\r\x1b[2K" } else { "\n" };
                board.write(&format!("{redraw}{}\n", screen.request(task)));
                return Some(task.to_string());
            }
        }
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
