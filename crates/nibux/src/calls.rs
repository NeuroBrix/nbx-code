//! The calls mode of a new session (design page §32): what the person set (`--calls`, a settings file, `NIBUX_CALLS`)
//! always wins; without it, the server's `/v1/models` decides by what it says it holds for the model. A server that
//! lists `tool_choice` "required" shapes a forced call with a grammar, so every turn is a well-formed call and a model
//! that writes its call outside its template's format under `auto` still acts; any other server gets `auto`.
//!
//! A server that lists NO `tool_choice` for the model (`[]`) says the model takes no tool call: nothing NBX Code does can
//! work with it, so the model is refused (`refusal`), whatever the setting. A server that does not speak of it (no key,
//! `null`, not a list: Ollama, vLLM, llama.cpp, OpenAI) refuses nothing.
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
/// `/v1/models` entry, `listed`).
pub(crate) fn resolve(options: &Options, entry: &Entry) -> Resolved {
    if options.origins.contains_key("calls") {
        return Resolved { calls: options.calls, from: "setting".to_string() };
    }
    match entry {
        Ok(entry) => from_entry(entry.as_ref()),
        Err(why) => Resolved { calls: Calls::Auto, from: format!("default (the server's /v1/models could not be read: {why})") },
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

/// Why `model` cannot be used, when its `/v1/models` entry says it takes no tool call (`tool_choice: []`): with the
/// server's own explanation (`tool_choice_withheld`) when it gives one. `None`: nothing to refuse.
pub(crate) fn refusal(model: &str, entry: Option<&Value>) -> Option<String> {
    let entry = entry?;
    if !entry["tool_choice"].as_array()?.is_empty() {
        return None;
    }
    let why = withheld(&entry["tool_choice_withheld"]).map(|why| format!(": {}", nibux_hub::plain(&why))).unwrap_or_default();
    Some(format!("model '{model}' does not support tool calling (the server's /v1/models declares tool_choice: []{why}); \
                  NBX Code requires a tool-capable language or multimodal model"))
}

/// What the server says of the choices it withholds: a text, or a text for each choice (NeuroBrix serve), each said once.
fn withheld(said: &Value) -> Option<String> {
    let mut texts: Vec<&str> = match said {
        Value::String(text) => vec![text.trim()],
        Value::Object(each) => each.values().filter_map(Value::as_str).map(str::trim).collect(),
        _ => Vec::new(),
    };
    texts.retain(|text| !text.is_empty());
    let mut once: Vec<&str> = Vec::new();
    texts.into_iter().for_each(|text| if !once.contains(&text) { once.push(text) });
    (!once.is_empty()).then(|| once.join("; "))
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
        for entry in [json!({"id": "m", "tool_choice": ["auto", "none"]}), json!({"id": "m", "tool_choice": ["auto"]}),
                      json!({"id": "m", "tool_choice": null}), json!({"id": "m", "owned_by": "neurobrix"}),
                      json!({"id": "m", "tool_choice": "required"})] {
            assert_eq!(from_entry(Some(&entry)).calls, Calls::Auto, "{entry}");
            assert_eq!(refusal("m", Some(&entry)), None, "{entry}");
        }
        assert_eq!(from_entry(None).calls, Calls::Auto);
        assert_eq!(refusal("m", None), None, "a model the list does not name");
        assert_eq!(refusal("m", Some(&json!({"id": "m", "tool_choice": ["required"]}))), None);
    }

    #[test]
    fn a_model_the_server_lists_no_tool_choice_for_is_refused_with_what_the_server_says() {
        let plain = "model 'm' does not support tool calling (the server's /v1/models declares tool_choice: []); \
                     NBX Code requires a tool-capable language or multimodal model";
        for said in [json!(null), json!({}), json!(""), json!({"auto": " "}), json!([])] {
            let entry = json!({"id": "m", "tool_choice": [], "tool_choice_withheld": said});
            assert_eq!(refusal("m", Some(&entry)).as_deref(), Some(plain), "{entry}");
        }
        assert_eq!(refusal("m", Some(&json!({"id": "m", "tool_choice": []}))).as_deref(), Some(plain));
        for said in [json!("no grammar engine"), json!({"auto": "no grammar engine", "required": "no grammar engine"})] {
            let why = refusal("m", Some(&json!({"id": "m", "tool_choice": [], "tool_choice_withheld": said}))).unwrap();
            assert!(why.contains("tool_choice: []: no grammar engine); NBX Code requires"), "{why}");
        }
    }

    #[test]
    fn a_header_reads_back_its_word() {
        for calls in [Calls::Auto, Calls::Required] {
            assert_eq!(recorded(&json!({"calls": name(calls)})), calls);
        }
        assert_eq!(recorded(&json!({})), Calls::Auto, "a header from before the key: auto, what nibux did then");
    }
}
