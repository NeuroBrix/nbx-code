//! How the server samples, and what it is told of the model's thinking (design page §36): data the caller
//! fixes for a session; this module only writes it in the server's words.
use serde_json::{json, Map, Value};

/// How long the model may think, as the person asks it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Effort {
    Off,
    Low,
    Medium,
    High,
}

impl Effort {
    pub fn name(self) -> &'static str {
        match self {
            Effort::Off => "off",
            Effort::Low => "low",
            Effort::Medium => "medium",
            Effort::High => "high",
        }
    }

    /// `None` for `server` (nothing sent: the server decides); a refusal for any other word.
    pub fn from_name(name: &str) -> Result<Option<Effort>, String> {
        match name {
            "off" => Ok(Some(Effort::Off)),
            "low" => Ok(Some(Effort::Low)),
            "medium" => Ok(Some(Effort::Medium)),
            "high" => Ok(Some(Effort::High)),
            "server" => Ok(None),
            other => Err(format!("no effort {other:?}; it is off, low, medium, high or server")),
        }
    }
}

/// The way a server takes the thinking switch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EffortParam {
    /// `reasoning_effort: low|medium|high` (OpenAI-style; off is said `none`, the OpenAI word for no reasoning).
    ReasoningEffort,
    /// `chat_template_kwargs: {"enable_thinking": true}` (vLLM, SGLang, llama.cpp with Qwen3, DeepSeek, GLM templates).
    /// Off sends nothing: a server whose model's template does not declare the key refuses it by name (NeuroBrix
    /// serve), so off is never worth a refused turn; the template's own default then applies.
    ChatTemplateKwargs,
    /// Nothing is sent: the server has no switch it accepts, or one nibux cannot know the model takes (NeuroBrix
    /// serve refuses `chat_template_kwargs` for a model whose template lacks the key).
    None,
}

impl EffortParam {
    pub fn name(self) -> &'static str {
        match self {
            EffortParam::ReasoningEffort => "reasoning_effort",
            EffortParam::ChatTemplateKwargs => "chat_template_kwargs",
            EffortParam::None => "none",
        }
    }

    pub fn from_name(name: &str) -> Result<EffortParam, String> {
        match name {
            "reasoning_effort" => Ok(EffortParam::ReasoningEffort),
            "chat_template_kwargs" => Ok(EffortParam::ChatTemplateKwargs),
            "none" => Ok(EffortParam::None),
            other => Err(format!("no effort_param {other:?}; it is reasoning_effort, chat_template_kwargs or none")),
        }
    }
}

/// The effort asked and the way the server takes it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Thinking {
    pub effort: Effort,
    pub param: EffortParam,
}

impl Thinking {
    /// The request's fields that say it, in the words of its way (none for `EffortParam::None`).
    fn fields(self) -> Option<(&'static str, Value)> {
        match self.param {
            EffortParam::ReasoningEffort => Some(("reasoning_effort", json!(if self.effort == Effort::Off { "none" } else { self.effort.name() }))),
            EffortParam::ChatTemplateKwargs if self.effort == Effort::Off => None,
            EffortParam::ChatTemplateKwargs => Some(("chat_template_kwargs", json!({"enable_thinking": true}))),
            EffortParam::None => None,
        }
    }
}

/// How the server picks the tokens and how long the model thinks: the session's, the same for every request.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Sampling {
    pub temperature: f64,
    /// `None`: no `top_p` is sent (the server's own).
    pub top_p: Option<f64>,
    /// `None`: nothing is said of the thinking (`--effort server`: the server decides).
    pub thinking: Option<Thinking>,
}

impl Sampling {
    /// Temperature 0, the server's `top_p` and its own thinking: reproducible runs, the default.
    pub const REPRODUCIBLE: Sampling = Sampling { temperature: 0.0, top_p: None, thinking: None };

    /// The fields a request carries for it beyond the temperature: `top_p`, and the thinking in its way's words.
    pub(crate) fn extra_fields(&self) -> Map<String, Value> {
        let mut fields = Map::new();
        if let Some(p) = self.top_p {
            fields.insert("top_p".to_string(), json!(p));
        }
        if let Some((key, value)) = self.thinking.and_then(Thinking::fields) {
            fields.insert(key.to_string(), value);
        }
        fields
    }

    /// What a request's journal event records of it beyond today's: nothing when the request is the reproducible
    /// one (a journal from an older version replays unchanged), else each field sent that differs.
    pub fn recorded(&self) -> Option<Value> {
        let mut differs = self.extra_fields();
        if self.temperature != Self::REPRODUCIBLE.temperature {
            differs.insert("temperature".to_string(), json!(self.temperature));
        }
        (!differs.is_empty()).then_some(Value::Object(differs))
    }
}

impl Default for Sampling {
    fn default() -> Sampling {
        Sampling::REPRODUCIBLE
    }
}
