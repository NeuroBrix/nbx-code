//! What the server's `/v1/models` says of a model: its entry, read through `HttpTransport::model_entry`. The effort's
//! way (`effort.rs`, by `owned_by`) and the calls mode (`calls.rs`, by `tool_choice`) both read one entry, and a model that takes no
//! tool call is refused by it.
//!
//! At a session's start the entry is read once, BEFORE the session's first program starts (its MCP servers, its
//! SessionStart hooks): until the chat counts Ctrl-C, a Ctrl-C ends the process, and during this read there is nothing
//! yet to stop. A read after the MCP servers had started left a time where a Ctrl-C ended the process with its
//! servers running (Unix) or was lost (Windows, where a refused connection takes about 2 s).
use crate::args::Options;
use nibux_api::HttpTransport;
use serde_json::Value;

/// The model's entry (`None`: the list does not name it), or why the list could not be read.
pub(crate) type Entry = Result<Option<Value>, String>;

/// The model's entry in the server's list.
pub(crate) fn entry(transport: &HttpTransport, model: &str) -> Entry {
    transport.model_entry(model).map_err(|e| e.to_string())
}

/// The entry of the session's model, read at every start, new or continued, before its first program starts: a model
/// the server says takes no tool call is refused then (`calls::refusal`), whatever the settings.
pub(crate) fn at_start(options: &Options, transport: &HttpTransport) -> Entry {
    entry(transport, options.model.as_deref().unwrap_or(""))
}
