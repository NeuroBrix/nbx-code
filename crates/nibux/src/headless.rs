//! `nibux exec`: one task, nobody to ask, shown in the format asked (design page §36): `stream-json` (one
//! JSON object per step, the last the end: the default), `text` (the screen of `chat`), `json` (ONE object at the
//! end: the outcome, the answer or why, the session, the usage the server counted, the exit code).
//! A call that asks is refused, nobody being there; the model goes on and may well answer. That end is not `done`: the
//! outcome is `refused`, with the answer, the calls refused and what would allow them, and an exit code of its own.
use crate::args::{Format, Options};
use crate::builtins::{self, Act, Builtin, Here};
use crate::session::{overridden_line, remote_line, Session};
use nibux_api::Cancel;
use nibux_loop::{Asker, LoopEvent, Outcome};
use nibux_permissions::{Mode, WRITE_ASKS};
use serde_json::{json, Value};

/// The exit code of a task the server would run only with a very slow plan, and no consent was given (`--accept-slow`):
/// the NeuroBrix engine's own (`EXIT_SLOW_PLAN_CONSENT_REQUIRED`), so a script reads one code for both.
const SLOW_PLAN_NOT_CONSENTED: u8 = 75;

/// The exit code of a task that ended with an answer, a call that needed a person's yes having been refused on the way.
const REFUSED: u8 = 7;

/// The exit code of a task that did not advance: repeated or refused calls, a plan left unfinished.
const STUCK: u8 = 6;

/// Nobody is there: a call that asks is answered no, and so is a very slow plan (`--accept-slow` consents before).
#[derive(Default)]
struct NoHuman {
    /// The calls answered no, a subagent's among them: the tool, and the rule that asked.
    refused: Vec<(String, String)>,
}

impl NoHuman {
    /// What was refused and what would allow it, each said once; `None` when nothing was.
    fn why(&self) -> Option<String> {
        let mut said: Vec<String> = Vec::new();
        for (tool, rule) in &self.refused {
            let one = format!("{tool} was refused, no human is here to answer: {}", would_allow(rule));
            if !said.contains(&one) {
                said.push(one);
            }
        }
        (!said.is_empty()).then(|| said.join("; "))
    }
}

/// What lets a call run that `rule` asks about: the mode that allows it, or the person's own rule, which no mode lifts.
fn would_allow(rule: &str) -> String {
    match rule.strip_prefix("mode ") {
        Some(mode) if mode.ends_with(WRITE_ASKS) => "--approve edits would allow it".to_string(),
        Some(_) => "--approve free would allow it".to_string(),
        None => format!("{rule} asks, whatever the mode"),
    }
}

impl Asker for NoHuman {
    fn ask(&mut self, tool: &str, _arguments: &str, rule: &str) -> bool {
        self.refused.push((tool.to_string(), rule.to_string()));
        false
    }
    fn slow_plan(&mut self, _plan: &nibux_api::SlowPlan) -> bool {
        false
    }
}

pub(crate) fn exec(options: &Options) -> Result<u8, String> {
    let builtin = builtins::find(&options.subject);
    if let Some((builtin, _)) = builtin {
        builtin.in_exec()?;                                     // a chat-only built-in: refused before any session
    }
    let mut session = Session::open(options, &mut |_| false)?;          // nobody to ask: --trust-project or a refusal
    let mut shown = Shown { format: options.format, level: session.level, mode: options.mode,
                            screen: nibux_view::Screen::new(crate::chat::theme(options), crate::chat::width()) };
    shown.start(options, &session);
    let mut nobody = NoHuman::default();
    let mut on_event = |event: &LoopEvent| shown.event(event);
    let outcome = match builtin {
        None => session.run(&options.subject, options, Cancel::new(), &mut nobody, &mut on_event),
        Some((builtin, argument)) => run_builtin(builtin, argument, &mut session, options, &mut nobody, &mut on_event),
    };
    let code = shown.end(&session, &outcome, nobody.why());
    Ok(code)
}

/// A built-in as exec's one task: what it says is the answer; a compaction or `/init`'s task runs as a task does.
fn run_builtin(builtin: &Builtin, argument: &str, session: &mut Session, options: &Options, nobody: &mut NoHuman,
               on_event: &mut dyn FnMut(&LoopEvent)) -> Outcome {
    match builtin.run(&mut Here { session, options }, argument) {
        Ok(Act::Say(text)) => Outcome::Done(text),
        Ok(Act::Compact) => session.compact(options, Cancel::new(), on_event),
        Ok(Act::Init) => builtins::init::run(session, options, Cancel::new(), nobody, on_event),
        Ok(Act::Resume(_) | Act::Quit) => Outcome::Failed(format!("/{} is a command of `nibux chat`", builtin.name)),
        Err(why) => Outcome::Failed(why),
    }
}

/// What the person or the script reads, in one format.
struct Shown {
    format: Format,
    level: &'static str,
    mode: Mode,
    screen: nibux_view::Screen,
}

impl Shown {
    /// The banner and the task (text), and what the MCP servers' start said: a line each (text, JSON lines), on
    /// standard error for `json` (its standard output is the one object).
    fn start(&mut self, options: &Options, session: &Session) {
        let server = crate::args::server_place(options.base_url.as_deref().unwrap_or(""));
        if self.format == Format::Text {
            println!("{}", self.screen.banner(options.model.as_deref().unwrap_or(""), server, self.level));
        }
        for warning in &session.in_clear {                      // a secret over plain http to another machine: said
            self.note(warning, json!({"event": "warning", "text": warning, "level": self.level}));
        }
        for o in &session.mcp_overridden {                       // a trusted project's server in place of the person's: said
            let text = overridden_line(o);
            self.note(&text, json!({"event": "mcp", "server": o.name, "from": o.by, "in_place_of": o.over, "text": text,
                                    "level": self.level}));
        }
        for (server, why) in &session.mcp_refused {             // a server that failed at start: said, the session goes on
            self.note(why, json!({"event": "mcp", "server": server, "refused": why, "level": self.level}));
        }
        for contact in &session.mcp_remote {                    // a host not on this machine, reached: said
            self.note(&remote_line(contact), json!({"event": "mcp", "server": contact.server, "allowed": true, "level": self.level,
                                                    "remote": format!("{}:{}", contact.host, contact.port)}));
        }
        if self.format == Format::Text {
            print!("{}", self.screen.request(&options.subject));
        }
    }

    fn note(&self, text: &str, line: Value) {
        match self.format {
            Format::Text => println!("{text}"),
            Format::StreamJson => println!("{line}"),
            Format::Json => eprintln!("nibux: {text}"),
        }
    }

    fn event(&mut self, event: &LoopEvent) {
        match self.format {
            Format::Text => {
                print!("{}", self.screen.event(event));
                let _ = std::io::Write::flush(&mut std::io::stdout());
            }
            Format::StreamJson if !matches!(event, LoopEvent::Turn { .. }) => println!("{}", line(event, self.level, self.mode)),
            _ => {}                                             // the JSON lines have no turn line; `json` waits for the end
        }
    }

    /// The end, as the format says it (`refused`: the calls nobody was there to allow); the exit code.
    fn end(&mut self, session: &Session, outcome: &Outcome, refused: Option<String>) -> u8 {
        let refused = refused.filter(|_| matches!(outcome, Outcome::Done(_) | Outcome::Stuck(_)));      // another end says its own why
        let (code, mut end) = match (outcome, &refused) {
            (Outcome::Done(answer), Some(why)) => (REFUSED, json!({"outcome": "refused", "answer": answer, "why": why})),
            (Outcome::Stuck(stuck), Some(why)) => (STUCK, json!({"outcome": "stuck", "why": format!("{stuck}; {why}")})),
            _ => ending(outcome),
        };
        if let Outcome::NeedsConsent(why) = outcome {
            eprintln!("nibux: {why}");                          // the warning on standard error, whatever the format
        }
        let journal = session.journal.path();
        if self.format == Format::Text {
            print!("{}{}", self.screen.ended(outcome), refused.map_or_else(String::new, |why| self.screen.refused(&why)));
            eprintln!("session: {}", journal.display());
            return code;
        }
        end["level"] = json!(self.level);
        end["session"] = json!(journal.display().to_string());
        if self.format == Format::Json {
            end["usage"] = crate::usage::Usage::of(journal).json();
            end["exit_code"] = json!(code);
        } else {
            end["event"] = json!("end");
        }
        println!("{end}");
        code
    }
}

/// One event of the loop as a JSON line. A refusal for lack of a human says which option would allow the call.
fn line(event: &LoopEvent, level: &str, mode: Mode) -> Value {
    let mut line = match event {
        LoopEvent::Text(text) => json!({"event": "text", "text": text}),
        LoopEvent::Calling { tool, arguments } => json!({"event": "call", "tool": tool, "arguments": arguments}),
        LoopEvent::Decided { tool, verdict, rule } => {
            let mut decided = json!({"event": "decision", "tool": tool, "verdict": verdict, "rule": rule});
            if *verdict == "ask" {
                decided["note"] = json!(format!("no human is here to answer (mode {}): {}", mode.name(), would_allow(rule)));
            }
            decided
        }
        LoopEvent::Result { tool, is_error, output } => json!({"event": "result", "tool": tool, "is_error": is_error, "output": output}),
        LoopEvent::Compacted { summary_tokens } => json!({"event": "compacted", "summary_tokens": summary_tokens}),
        LoopEvent::Turn { number, .. } => json!({"event": "turn", "number": number}),    // never printed (exec skips it)
    };
    line["level"] = json!(level);
    line
}

fn ending(outcome: &Outcome) -> (u8, Value) {
    match outcome {
        Outcome::Done(answer) => (0, json!({"outcome": "done", "answer": answer})),
        Outcome::Cut(why) => (2, json!({"outcome": "cut", "why": why})),
        Outcome::TurnLimit(n) => (3, json!({"outcome": "turn_limit", "why": format!("the task did not end in {n} turns")})),
        Outcome::Failed(why) => (4, json!({"outcome": "failed", "why": why})),
        Outcome::Stuck(why) => (STUCK, json!({"outcome": "stuck", "why": why})),
        Outcome::Cancelled => (5, json!({"outcome": "cancelled"})),
        Outcome::NeedsConsent(why) => (SLOW_PLAN_NOT_CONSENTED, json!({"outcome": "needs_consent", "why": why})),
    }
}
