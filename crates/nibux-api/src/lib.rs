//! One chat completion against an OpenAI-compatible server.
//!
//! CONTRACT (brick 2 of NBX Code; it EXECUTES one request, it knows no tool and no dialect).
//! - Takes: a `Request` (model, messages, tools, bounds, the sampling and the thinking asked, written in the words of
//!   the way the caller names: `reasoning_effort` or `chat_template_kwargs`) — JSON values it does not interpret — a callback for the
//!   deltas, and a `Cancel` handle.
//! - Gives: `Completion` — the whole text, the tool calls (each whole: name and its arguments as JSON text), why the
//!   turn ended (`stop`, `tool_calls`, `length`), the usage when the server states it. A tool call is announced to
//!   the callback ONCE, whole — whether the server sent it in one delta or in fragments.
//! - A refusal of the server comes back as the server said it (`ApiError::Refused`: its status, message, param,
//!   code); nothing is retried in silence. A NeuroBrix server's 409 `slow_plan_consent_required` comes back by name
//!   (`ApiError::SlowPlan`); a request that carries the consent (`accept_slow`) sends `X-NeuroBrix-Accept-Slow: 1`.
//! - `HttpTransport::model_entry(model)`: the model's entry in the server's `/v1/models` (who serves it, `owned_by`;
//!   the `tool_choice` it holds).
//! - `Cancel`: another thread ends the read NOW (the connection is closed, so the server sees it); timeouts are data.
//! - A stream that ends without its end marker and without a stop reason is not a completion: refused by name.
//! - `Transport` is the seam: this crate's transport speaks HTTP/1.1 to `http://` or `https://` over one connection
//!   of brick 16 (`nibux-tls`: TLS 1.2 at least, the certificate and the host always checked, a refusal said by
//!   name); any other address is refused by name.

mod http;
mod sampling;
mod stream;
mod wire;

pub use http::HttpTransport;
pub use sampling::{Effort, EffortParam, Sampling, Thinking};

use serde_json::Value;
use std::fmt;
use std::net::{Shutdown, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[derive(Debug, Clone)]
pub struct Request {
    pub model: String,
    /// OpenAI chat messages, as they are sent.
    pub messages: Vec<Value>,
    /// OpenAI tool declarations; empty = no `tools` field.
    pub tools: Vec<Value>,
    pub max_tokens: Option<u32>,
    pub sampling: Sampling,
    /// `required`: the server forces the turn to be a tool call (its grammar engine); None = the model chooses.
    pub tool_choice: Option<String>,
    /// Ask the server for at most one call in the turn.
    pub one_call_a_turn: bool,
    /// The person consents to a very slow plan (CPU offload or the CPU alone on a machine with an accelerator, or an
    /// estimate of an hour or more): sent as the header `X-NeuroBrix-Accept-Slow: 1`, the body untouched. Without it a
    /// NeuroBrix server answers `ApiError::SlowPlan`.
    pub accept_slow: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ToolCall {
    pub id: String,
    pub name: String,
    /// The arguments as the model wrote them: JSON text, not yet parsed.
    pub arguments: String,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Delta {
    Text(String),
    ToolCall(ToolCall),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Finish {
    Stop,
    ToolCalls,
    /// The turn was cut by the token bound: whatever it holds is not a whole answer, and never a whole call.
    Length,
    Other(String),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Usage {
    pub prompt_tokens: u64,
    pub completion_tokens: u64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Completion {
    pub content: String,
    pub tool_calls: Vec<ToolCall>,
    pub finish: Finish,
    pub usage: Option<Usage>,
}

/// How long each wait may last.
#[derive(Debug, Clone, Copy)]
pub struct Timeouts {
    pub connect: Duration,
    /// From the request sent to the first byte of the answer (a model may load or prefill for a long time).
    pub first_byte: Duration,
    pub between_bytes: Duration,
}

#[derive(Debug)]
pub enum ApiError {
    /// The address is not one this transport speaks to.
    Address(String),
    Connect(String),
    /// Which wait ran out.
    Timeout(String),
    Cancelled,
    /// The server answered with an error: as it said it.
    Refused { status: u16, message: String, param: Option<String>, code: Option<String> },
    /// The answer is not what the protocol says.
    Protocol(String),
    /// A failure carried in its own words (a recorded failure fed back by a replay): displayed as it is.
    Said(String),
    /// The server will run only a very slow plan and waits for the person's consent (409 `slow_plan_consent_required`).
    SlowPlan(Box<SlowPlan>),
}

/// What a NeuroBrix server says of a very slow plan before it runs it: the model, the plan in plain words, the
/// estimate (`"unknown"` when the server cannot measure one: it never makes a number up) and its own warning.
#[derive(Debug, Clone, PartialEq)]
pub struct SlowPlan {
    pub model: String,
    pub strategy_label: String,
    pub estimate_display: String,
    pub message: String,
    /// The whole body as the server sent it, for the record.
    pub body: Value,
}

impl SlowPlan {
    /// The server's body (`"error": "slow_plan_consent_required"`), the fields it lacks said as unknown; `None` for
    /// any other body. A replay rebuilds the plan from the body its journal kept.
    pub fn from_body(body: Value) -> Option<SlowPlan> {
        if body["error"] != "slow_plan_consent_required" {
            return None;
        }
        let field = |name: &str| body[name].as_str().filter(|s| !s.trim().is_empty()).map(str::to_string);
        let model = field("model").unwrap_or_else(|| "the model".to_string());
        let strategy_label = field("strategy_label").or_else(|| field("strategy")).unwrap_or_else(|| "a very slow plan".to_string());
        let estimate_display = field("estimate_display").unwrap_or_else(|| "unknown".to_string());
        let message = field("message");
        let mut plan = SlowPlan { model, strategy_label, estimate_display, message: String::new(), body };
        plan.message = message.unwrap_or_else(|| format!("{} would run with {} ({}).", plan.model, plan.plan_words(), plan.estimate_words()));
        Some(plan)
    }

    /// The plan in words: the server's label, then the engine's strategy when the label does not name it (two
    /// offloads share one label: "engine strategy zero3" says which one runs).
    pub fn plan_words(&self) -> String {
        let named = |strategy: &str| self.strategy_label.to_lowercase().contains(&strategy.replace('_', " ").to_lowercase())
            || self.strategy_label.contains(strategy);
        match self.body["strategy"].as_str().map(str::trim) {
            Some(strategy) if !strategy.is_empty() && strategy != "unknown" && !named(strategy) =>
                format!("{}, engine strategy {strategy}", self.strategy_label),
            _ => self.strategy_label.clone(),
        }
    }

    /// The estimate in words: "estimated …" as the server gives it, or that the server gave none (never "estimated
    /// unknown").
    pub fn estimate_words(&self) -> String {
        if self.estimate_display.eq_ignore_ascii_case("unknown") {
            "no estimate from the server".to_string()
        } else {
            format!("estimated {}", self.estimate_display)
        }
    }
}

impl fmt::Display for ApiError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ApiError::Address(why) => write!(f, "{why}"),
            ApiError::Connect(why) => write!(f, "the server could not be reached: {why}"),
            ApiError::Timeout(which) => write!(f, "the server did not answer in time ({which})"),
            ApiError::Cancelled => write!(f, "cancelled"),
            ApiError::Refused { status, message, .. } => write!(f, "the server refused the request ({status}): {message}"),
            ApiError::Protocol(why) => write!(f, "the server's answer is not a chat completion stream: {why}"),
            ApiError::Said(words) => write!(f, "{words}"),
            ApiError::SlowPlan(plan) => write!(f, "the server asks consent for a very slow plan: {}", plan.message),
        }
    }
}

impl std::error::Error for ApiError {}

/// Ends a completion from another thread. Cloned handles share one state.
#[derive(Debug, Clone, Default)]
pub struct Cancel {
    asked: Arc<AtomicBool>,
    connection: Arc<Mutex<Option<Watched>>>,
}

/// The connection of a completion under way, as a cancel closes it: a second handle on its socket, shut down (the
/// server sees the connection close; on Linux and macOS the read waiting on it ends), and on Windows the socket's own
/// handle, whose pending read is cancelled: Windows does not end a read when the socket is shut down from another
/// handle, so a server still working on its answer would hold the cancel until it wrote or closed.
#[derive(Debug)]
struct Watched {
    other: Option<TcpStream>,
    #[cfg(windows)]
    own: std::os::windows::io::RawSocket,
}

impl Watched {
    fn of(stream: &TcpStream) -> Watched {
        Watched {
            other: stream.try_clone().ok(),
            #[cfg(windows)]
            own: std::os::windows::io::AsRawSocket::as_raw_socket(stream),
        }
    }

    /// Called with the lock held, while the slot holds it: the slot is emptied (`Watching`'s drop, same lock) before
    /// the transport drops the connection, so the socket is still open here.
    fn close(&self) {
        if let Some(other) = &self.other {
            let _ = other.shutdown(Shutdown::Both);
        }
        #[cfg(windows)]
        // SAFETY: `own` is the socket of a connection the transport still holds (see above); a null OVERLAPPED
        // cancels every read and write pending on it, whichever thread waits.
        unsafe {
            windows_sys::Win32::System::IO::CancelIoEx(self.own as usize as windows_sys::Win32::Foundation::HANDLE, std::ptr::null());
        }
    }
}

impl Cancel {
    pub fn new() -> Cancel {
        Cancel::default()
    }

    /// Stop the read now: the connection is closed under it.
    pub fn cancel(&self) {
        self.asked.store(true, Ordering::SeqCst);
        if let Some(watched) = self.connection.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
            watched.close();
        }
    }

    pub fn is_cancelled(&self) -> bool {
        self.asked.load(Ordering::SeqCst)
    }

    /// The transport hands over the connection a cancel must close, for as long as the returned `Watching` lives:
    /// the transport keeps it in a variable declared after the connection's, so it is dropped first, on every way
    /// out. `None` when the cancel already came: the stream is shut down and nothing of it is kept. The check and the
    /// keeping are under one lock, so a cancel lands either before (`None`) or on a connection still held.
    pub(crate) fn watch(&self, stream: &TcpStream) -> Option<Watching<'_>> {
        let mut slot = self.connection.lock().unwrap_or_else(|e| e.into_inner());
        if self.is_cancelled() {
            let _ = stream.shutdown(Shutdown::Both);
            return None;
        }
        *slot = Some(Watched::of(stream));
        Some(Watching(self))
    }
}

/// A connection a cancel may close, while this lives: its drop empties the slot, under the lock `cancel` takes.
pub(crate) struct Watching<'a>(&'a Cancel);

impl Drop for Watching<'_> {
    fn drop(&mut self) {
        *self.0.connection.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }
}

/// The seam between the loop and whatever carries a request to a server.
pub trait Transport {
    fn complete(&self, request: &Request, on_delta: &mut dyn FnMut(&Delta), cancel: &Cancel) -> Result<Completion, ApiError>;
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    fn connected() -> (TcpStream, TcpStream) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        (client, listener.accept().unwrap().0)
    }

    fn kept(cancel: &Cancel) -> bool {
        cancel.connection.lock().unwrap().is_some()
    }

    /// A cancel that came before the connection was watched keeps nothing of it: the transport drops the connection
    /// at once, and a later cancel (a second Ctrl-C) must not reach its socket, closed by then and its handle free
    /// for another.
    #[test]
    fn a_cancel_before_the_watch_keeps_nothing_of_the_connection() {
        let cancel = Cancel::new();
        cancel.cancel();
        let (client, _server) = connected();
        assert!(cancel.watch(&client).is_none(), "the cancel already came: the completion stops");
        assert!(!kept(&cancel), "nothing of the connection is kept for a later cancel");
        cancel.cancel();
        assert!(!kept(&cancel));
    }

    /// While watched, the connection is there for a cancel; once the transport lets it go, nothing of it is kept.
    #[test]
    fn a_watched_connection_is_kept_only_while_the_transport_holds_it() {
        let cancel = Cancel::new();
        let (client, _server) = connected();
        let watching = cancel.watch(&client).expect("no cancel yet");
        assert!(kept(&cancel));
        drop(watching);
        assert!(!kept(&cancel), "let go: a later cancel reaches nothing");
    }
}
