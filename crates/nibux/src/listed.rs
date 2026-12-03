//! What the server's `/v1/models` says of a model: its entry, read through `HttpTransport::model_entry`. The effort's
//! way (`effort.rs`, by `owned_by`) and the calls mode (`calls.rs`, by `tool_choice`) both read one entry.
//!
//! At a session's start the entry is read once, BEFORE the session's first program starts (its MCP servers, its
//! SessionStart hooks): until the chat counts Ctrl-C, a Ctrl-C ends the process, and during this read there is nothing
//! yet to stop. A read after the MCP servers had started left a time where a Ctrl-C ended the process with its
//! servers running (Unix) or was lost (Windows, where a refused connection takes about 2 s).
use crate::args::{Options, Resume};
use nibux_api::HttpTransport;
use serde_json::Value;

/// The model's entry (`None`: the list does not name it), or why the list could not be read.
pub(crate) type Entry = Result<Option<Value>, String>;

/// The model's entry in the server's list.
pub(crate) fn entry(transport: &HttpTransport, model: &str) -> Entry {
    transport.model_entry(model).map_err(|e| e.to_string())
}

/// The entry a session's start needs, read before its first program starts; `None` when nothing needs it: the calls
/// mode of a new session is set (a continued one takes its header's), and no effort is asked whose way is unset (a
/// continued session resolves its effort again only when one is given on its command line).
pub(crate) fn at_start(options: &Options, transport: &HttpTransport) -> Option<Entry> {
    let continued = matches!(options.resume, Some(Resume::Journal(_)));
    let calls = !continued && !options.origins.contains_key("calls");
    let effort_given = !continued || crate::resume::flagged(options, "effort");
    let effort = options.effort.is_some() && options.effort_param.is_none() && effort_given;
    (calls || effort).then(|| entry(transport, options.model.as_deref().unwrap_or("")))
}
