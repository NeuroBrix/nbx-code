//! `nibux chat`: one session a person watches and continues, message after message, on the screen of design §19.
//! A typed line is a built-in command (`builtins.rs`, before the project's commands and skills) or a task.
mod board;
mod editor;

use crate::args::{Options, Resume};
use crate::builtins::{self, Act, Here};
use crate::session::Session;
use board::Board;
use editor::{Editor, Typed};
use nibux_api::Cancel;
use nibux_loop::{Asker, LoopEvent, Outcome};
use nibux_view::{Screen, Theme};
use std::cell::RefCell;
use std::io::{self, BufRead, IsTerminal, Write};
use std::process::{Command, Stdio};
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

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

    /// The server will run only a very slow plan: `y` or `yes` consents (for the rest of the session); anything
    /// else, or the end of the input, is no.
    fn slow_plan(&mut self, plan: &nibux_api::SlowPlan) -> bool {
        self.board.set(false);
        let question = self.screen.borrow_mut().slow_plan_question(&plan.model, &plan.strategy_label, &plan.estimate_display);
        self.board.write(&question);
        let mut answer = String::new();
        let read = io::stdin().lock().read_line(&mut answer).is_ok_and(|n| n > 0);
        self.board.set(true);
        read && ["y", "yes"].iter().any(|w| answer.trim().eq_ignore_ascii_case(w))
    }
}

pub(crate) fn chat(options: &Options) -> Result<u8, String> {
    let session = Session::open(options, &mut ask_trust)?;
    let mut chat = Chat::start(session, options.clone());
    loop {
        let next = next_message(&chat.screen.borrow(), &chat.board, chat.editor.as_mut());    // the borrow ends here
        match next {
            Some(line) if chat.line(&line) => {}
            _ => break,
        }
    }
    chat.board.write(&format!("\nsession: {}\n", chat.session.journal.path().display()));
    Ok(0)
}

/// The chat: its session (another after `/resume`), the options it runs with, its screen, its Ctrl-C, and its line
/// editor when it runs on a terminal.
struct Chat {
    session: Session,
    options: Options,
    screen: Rc<RefCell<Screen>>,
    board: Board,
    watch: Watch,
    person: Person,
    editor: Option<Editor>,
}

impl Chat {
    fn start(session: Session, options: Options) -> Chat {
        let theme = theme(&options);
        let columns = width();
        let screen = Rc::new(RefCell::new(Screen::new(theme, columns)));
        let board = Board::new(theme.colour(), theme, columns, &session.current.model, session.level,
                               options.calls == nibux_loop::Calls::Required);
        let ticker = board.clone();
        std::thread::spawn(move || loop {
            std::thread::sleep(Duration::from_secs(1));
            ticker.tick();
        });
        let watch = watch_interrupts(board.clone(), &session);
        let person = Person { screen: Rc::clone(&screen), board: board.clone() };
        let on_terminal = io::stdin().is_terminal() && io::stdout().is_terminal();
        let editor = on_terminal.then(|| Editor::new(session.project(), columns));
        let chat = Chat { session, options, screen, board, watch, person, editor };
        chat.opened();
        chat
    }

    /// The banner, and what the MCP servers' start said: a server that failed (the chat goes on), a host not on this
    /// machine reached.
    fn opened(&self) {
        let server = crate::args::server_place(self.options.base_url.as_deref().unwrap_or(""));
        self.board.write(&format!("{}\n", self.screen.borrow().banner(&self.session.current.model, server, self.session.level)));
        for warning in &self.session.in_clear {
            self.board.write(&format!("{warning}\n"));
        }
        for o in &self.session.mcp_overridden {
            self.board.write(&format!("{}\n", crate::session::overridden_line(o)));
        }
        for (_, why) in &self.session.mcp_refused {
            self.board.write(&format!("{why}\n"));
        }
        for contact in &self.session.mcp_remote {
            self.board.write(&format!("{}\n", crate::session::remote_line(contact)));
        }
        if let Some(why) = self.editor.as_ref().and_then(Editor::refused) {
            self.board.write(&format!("{why}\n"));
        }
    }

    /// One typed line: a built-in, or a task. `false` at `/quit`.
    fn line(&mut self, line: &str) -> bool {
        let Some((builtin, argument)) = builtins::find(line) else {
            self.running(|session, options, cancel, asker, on_event| session.run(line, options, cancel, asker, on_event));
            return true;
        };
        let mut here = Here { session: &mut self.session, options: &self.options };
        match builtin.run(&mut here, argument) {
            Ok(Act::Say(text)) | Err(text) => self.board.write(&format!("{text}\n")),
            Ok(Act::Compact) => self.running(|session, options, cancel, _, on_event| session.compact(options, cancel, on_event)),
            Ok(Act::Init) => self.running(builtins::init::run),
            Ok(Act::Resume(journal)) => self.resume(journal),
            Ok(Act::Quit) => return false,
        }
        self.board.relabel(&self.session.current.model);
        self.watch.follow(&self.session);
        true
    }

    /// One step that asks the model (a task, a compaction, `/init`'s task) shown as it runs, Ctrl-C cancelling it.
    fn running(&mut self, step: impl FnOnce(&mut Session, &Options, Cancel, &mut dyn Asker, &mut dyn FnMut(&LoopEvent)) -> Outcome) {
        let Chat { session, options, screen, board, watch, person, .. } = self;
        board.set(true);
        let cancel = Cancel::new();
        watch.task(Some(cancel.clone()));
        let outcome = step(session, options, cancel, person, &mut |event| {
            if let LoopEvent::Turn { writing, generated, .. } = event {
                if *writing >= nibux_view::SPEED_SECONDS && *generated >= nibux_view::SPEED_TOKENS {
                    board.rate(*generated as f64 / writing);
                }
            }
            board.write(&screen.borrow_mut().event(event));
        });
        watch.task(None);
        board.set(false);
        board.write(&screen.borrow_mut().ended(&outcome));
    }

    /// `/resume <n|journal>`: that session continued in this one's place, with its header's settings (the flags this
    /// chat was started with are not a switch there); this one's journal is named, as at its end.
    fn resume(&mut self, journal: std::path::PathBuf) {
        let mut asked = self.options.clone();
        asked.origins.retain(|_, origin| !origin.starts_with("flag "));
        asked.resume = Some(Resume::Journal(journal));
        let opened = crate::resume::resumed(&asked).and_then(|options| Session::open(&options, &mut ask_trust).map(|s| (s, options)));
        match opened {
            Ok((session, options)) => {
                self.board.write(&format!("session: {}\n", self.session.journal.path().display()));
                (self.session, self.options) = (session, options);
                self.opened();
                self.board.write(&format!("continued: {}\n", self.session.journal.path().display()));
            }
            Err(why) => self.board.write(&format!("{why}\n")),
        }
    }
}

/// The question of trust (design page §29) asked on the terminal: only `y` or `yes` is a yes.
fn ask_trust(question: &str) -> bool {
    print!("{question} ");
    let _ = io::stdout().flush();
    let mut answer = String::new();
    io::stdin().lock().read_line(&mut answer).is_ok() && matches!(answer.trim().to_lowercase().as_str(), "y" | "yes")
}

/// What a Ctrl-C acts on: the task running now (cancelled), else the session's journal and MCP servers (a quit).
struct Watched {
    task: Option<Cancel>,
    journal: String,
    servers: nibux_mcp::Stopper,
}

#[derive(Clone)]
struct Watch(Arc<Mutex<Watched>>);

impl Watch {
    fn task(&self, cancel: Option<Cancel>) {
        if let Ok(mut w) = self.0.lock() {
            w.task = cancel;
        }
    }

    /// The session's journal and servers now (another after `/clear` or `/resume`).
    fn follow(&self, session: &Session) {
        if let Ok(mut w) = self.0.lock() {
            w.journal = session.journal.path().display().to_string();
            w.servers = session.mcp_stopper();
        }
    }
}

/// The longest a quitting Ctrl-C waits for the MCP servers to be stopped.
const SERVERS_STOP: Duration = Duration::from_secs(2);

/// Ctrl-C (design page §21): during a task, the first cancels it and the session goes on; a second in the same
/// task, or one at the prompt, quits — the journal's path said, every event already on disk.
fn watch_interrupts(board: Board, session: &Session) -> Watch {
    crate::interrupt::install();
    let watch = Watch(Arc::new(Mutex::new(Watched { task: None, journal: String::new(), servers: session.mcp_stopper() })));
    watch.follow(session);
    let shared = watch.clone();
    std::thread::spawn(move || {
        let mut seen = 0;
        loop {
            std::thread::sleep(Duration::from_millis(50));
            let now = crate::interrupt::presses();
            if now == seen {
                continue;
            }
            seen = now;
            let task = shared.0.lock().ok().and_then(|w| w.task.clone());
            match task {
                Some(cancel) if !cancel.is_cancelled() => {
                    cancel.cancel();
                    board.write("\n  (interrupted: the task stops; Ctrl-C again quits)\n");
                }
                _ => quit(&board, &shared),
            }
        }
    });
    watch
}

/// Quit on Ctrl-C: an exit runs no drop, so the MCP servers are stopped first (their process groups, what was made
/// for them), bounded by `SERVERS_STOP`.
fn quit(board: &Board, watch: &Watch) -> ! {
    editor::restore();                                                  // the terminal as it was, if the editor had it
    if let Ok(w) = watch.0.lock() {
        board.write(&format!("\n\nsession: {}\n", w.journal));
        w.servers.stop_within(SERVERS_STOP);
    }
    std::process::exit(130);
}

/// The next message the person types; `None` at the end of input (or Ctrl-D on an empty line). Empty lines are passed
/// over. On a terminal the line editor reads it and the typed line is drawn again as the request's band; elsewhere a
/// plain line is read and the band is written after it.
fn next_message(screen: &Screen, board: &Board, mut editor: Option<&mut Editor>) -> Option<String> {
    loop {
        let typed = match editor.as_deref_mut() {
            Some(editor) => {
                board.write("\n");
                editor.read(&screen.prompt()).ok()?
            }
            None => {
                board.write(&format!("\n{}", screen.prompt()));
                plain_line()?
            }
        };
        let Typed::Line(line) = typed else { return None };
        match line.trim() {
            "" => {}
            task => {
                let redraw = if io::stdout().is_terminal() && io::stdin().is_terminal() { "\x1b[1A\r\x1b[2K" } else { "\n" };
                board.write(&format!("{redraw}{}\n", screen.request(task)));
                return Some(task.to_string());
            }
        }
    }
}

/// A line read as it comes, with no editing (a pipe, a file); `None` when it cannot be read.
fn plain_line() -> Option<Typed> {
    let mut line = String::new();
    match io::stdin().lock().read_line(&mut line).ok()? {
        0 => Some(Typed::End),
        _ => Some(Typed::Line(line)),
    }
}
