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
//!   code); nothing is retried in silence.
//! - `HttpTransport::owned_by(model)`: who the server's `/v1/models` says serves the model (its `owned_by`).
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
        }
    }
}

impl std::error::Error for ApiError {}

/// Ends a completion from another thread. Cloned handles share one state.
#[derive(Debug, Clone, Default)]
pub struct Cancel {
    asked: Arc<AtomicBool>,
    connection: Arc<Mutex<Option<TcpStream>>>,
}

impl Cancel {
    pub fn new() -> Cancel {
        Cancel::default()
    }

    /// Stop the read now: the connection is closed under it.
    pub fn cancel(&self) {
        self.asked.store(true, Ordering::SeqCst);
        if let Some(stream) = self.connection.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
            let _ = stream.shutdown(Shutdown::Both);
        }
    }

    pub fn is_cancelled(&self) -> bool {
        self.asked.load(Ordering::SeqCst)
    }

    /// The transport hands over the connection a cancel must close; false when the cancel already came.
    pub(crate) fn watch(&self, stream: &TcpStream) -> bool {
        *self.connection.lock().unwrap_or_else(|e| e.into_inner()) = stream.try_clone().ok();
        if self.is_cancelled() {
            let _ = stream.shutdown(Shutdown::Both);
            return false;
        }
        true
    }

    pub(crate) fn forget(&self) {
        *self.connection.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }
}

/// The seam between the loop and whatever carries a request to a server.
pub trait Transport {
    fn complete(&self, request: &Request, on_delta: &mut dyn FnMut(&Delta), cancel: &Cancel) -> Result<Completion, ApiError>;
}
