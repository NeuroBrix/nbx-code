//! The reasoning effort (design page §36): what the person asked (`--effort`, `effort_param`) resolved once,
//! at the session's start, into the way this server takes it. The setting always wins; without it, the server's
//! `/v1/models` `owned_by` chooses; a server that names nobody gets `reasoning_effort`, the OpenAI way.
use crate::args::Options;
use nibux_api::{EffortParam, HttpTransport, Thinking};

/// The thinking a session sends, where its way came from (for the header), and what to say on screen.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Resolved {
    pub(crate) thinking: Option<Thinking>,
    /// `setting`, `owned_by <server>`, or why the default was taken; `None` when nothing is asked (`server`).
    pub(crate) from: Option<String>,
    pub(crate) note: Option<String>,
}

/// The effort asked, in this server's way. `--effort server` (the default) asks nothing and reads nothing.
pub(crate) fn resolve(options: &Options, transport: &HttpTransport) -> Resolved {
    let Some(effort) = options.effort else {
        return Resolved { thinking: None, from: None, note: None };
    };
    let (param, from) = match options.effort_param {
        Some(param) => (param, "setting".to_string()),
        None => match transport.owned_by(options.model.as_deref().unwrap_or("")) {
            Ok(Some(owner)) => (for_owner(&owner), format!("owned_by {owner}")),
            Ok(None) => (EffortParam::ReasoningEffort, "default (the server's /v1/models names no owner)".to_string()),
            Err(why) => (EffortParam::ReasoningEffort, format!("default (the server's /v1/models could not be read: {why})")),
        },
    };
    let note = (param == EffortParam::None).then(|| format!(
        "effort {} is not sent: effort_param none ({from}); the server decides how long the model thinks", effort.name()));
    Resolved { thinking: Some(Thinking { effort, param }), from: Some(from), note }
}

/// The way a server takes the switch, by who it says it is (design page §36, the table of the plan's §2).
pub(crate) fn for_owner(owner: &str) -> EffortParam {
    match owner.to_ascii_lowercase().as_str() {
        "vllm" | "sglang" | "llamacpp" | "llama.cpp" | "llama-cpp" => EffortParam::ChatTemplateKwargs,
        // NeuroBrix serve takes `chat_template_kwargs` since 0.7.4 (nibux asks >=0.7.6); a model whose template has no
        // `enable_thinking` is refused by name, before anything runs
        "neurobrix" => EffortParam::ChatTemplateKwargs,
        _ => EffortParam::ReasoningEffort,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_way_follows_the_owner_the_plan_names() {
        for (owner, way) in [("vllm", EffortParam::ChatTemplateKwargs), ("llamacpp", EffortParam::ChatTemplateKwargs),
                             ("SGLang", EffortParam::ChatTemplateKwargs), ("neurobrix", EffortParam::ChatTemplateKwargs),
                             ("openai", EffortParam::ReasoningEffort), ("system", EffortParam::ReasoningEffort)] {
            assert_eq!(for_owner(owner), way, "{owner}");
        }
    }
}
