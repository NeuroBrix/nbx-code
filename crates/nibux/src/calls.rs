//! The calls mode of a new session (design page §32): what the person set (`--calls`, a settings file, `NIBUX_CALLS`)
//! always wins; without it, the server's `/v1/models` decides by what it says it holds for the model. A server that
//! lists `tool_choice` "required" shapes a forced call with a grammar, so every turn is a well-formed call and a model
//! that writes its call outside its template's format under `auto` still acts; any other server gets `auto`.
use crate::args::Options;
use crate::listed::Entry;
use nibux_loop::Calls;
use serde_json::Value;

/// The calls mode a session runs with, and where it came from (for the header and the screen).
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Resolved {
    pub(crate) calls: Calls,
    /// `setting`, `server` (its `/v1/models` holds tool_choice required), or why `auto` was taken.
    pub(crate) from: String,
}

/// The calls mode of a new session: the setting, else what the server says it holds for the model (`entry`: its
/// `/v1/models` entry, `listed`, read when the mode is not set).
pub(crate) fn resolve(options: &Options, entry: Option<&Entry>) -> Resolved {
    if options.origins.contains_key("calls") {
        return Resolved { calls: options.calls, from: "setting".to_string() };
    }
    match entry {
        Some(Ok(entry)) => from_entry(entry.as_ref()),
        Some(Err(why)) => Resolved { calls: Calls::Auto, from: format!("default (the server's /v1/models could not be read: {why})") },
        None => Resolved { calls: Calls::Auto, from: "default (the server's /v1/models was not read)".to_string() },
    }
}

/// The mode a model's `/v1/models` entry asks for: `required` when its `tool_choice` lists it, `auto` otherwise.
pub(crate) fn from_entry(entry: Option<&Value>) -> Resolved {
    let held = entry.and_then(|e| e["tool_choice"].as_array()).is_some_and(|l| l.iter().any(|v| v == "required"));
    if held {
        Resolved { calls: Calls::Required, from: "server".to_string() }
    } else {
        Resolved { calls: Calls::Auto, from: "default (the server's /v1/models does not hold tool_choice required)".to_string() }
    }
}

/// The calls mode a header records (`calls`), `auto` for a header that predates it.
pub(crate) fn recorded(header: &Value) -> Calls {
    if header["calls"] == "required" { Calls::Required } else { Calls::Auto }
}

/// The header's word for a calls mode.
pub(crate) fn name(calls: Calls) -> &'static str {
    if calls == Calls::Required { "required" } else { "auto" }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_server_that_holds_a_forced_call_gets_required() {
        let entry = json!({"id": "m", "owned_by": "x", "tool_choice": ["auto", "none", "required"]});
        assert_eq!(from_entry(Some(&entry)), Resolved { calls: Calls::Required, from: "server".to_string() });
    }

    #[test]
    fn any_other_server_gets_auto() {
        for entry in [json!({"id": "m", "tool_choice": ["auto", "none"]}), json!({"id": "m", "tool_choice": []}),
                      json!({"id": "m", "tool_choice": null}), json!({"id": "m", "owned_by": "neurobrix"}),
                      json!({"id": "m", "tool_choice": "required"})] {
            assert_eq!(from_entry(Some(&entry)).calls, Calls::Auto, "{entry}");
        }
        assert_eq!(from_entry(None).calls, Calls::Auto);
    }

    #[test]
    fn a_header_reads_back_its_word() {
        for calls in [Calls::Auto, Calls::Required] {
            assert_eq!(recorded(&json!({"calls": name(calls)})), calls);
        }
        assert_eq!(recorded(&json!({})), Calls::Auto, "a header from before the key: auto, what nibux did then");
    }
}
