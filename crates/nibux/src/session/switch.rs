//! A switch of model or effort within a session (design page §36): `/model`, `/effort`, or a flag given
//! when a session is continued. The header is never rewritten: each task's `user` event records what it ran with
//! (`invoked`, as a command's `model:` already is), so `verify` replays each task with its own model and effort.
use super::Session;
use nibux_api::Thinking;
use serde_json::{json, Value};

/// The model and the thinking a task runs with, and whether the consent to a very slow plan was given before
/// (`--accept-slow`: in the header of a new session, in each task's event when given on a continued one).
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Current {
    pub(crate) model: String,
    pub(crate) thinking: Option<Thinking>,
    pub(crate) accept_slow: bool,
}

impl Current {
    /// The effort as a header or an event names it (`server`: nothing asked).
    pub(crate) fn effort_name(&self) -> &'static str {
        self.thinking.map_or("server", |t| t.effort.name())
    }
}

impl Session {
    /// Switch the model of the next tasks (`/model`): refused when the server says it takes no tool call
    /// (`calls::refusal`), the model in force kept. A list that cannot be read refuses nothing, as at a start.
    pub(crate) fn switch_model(&mut self, model: &str) -> Result<(), String> {
        let entry = crate::listed::entry(&self.transport, model).ok().flatten();
        if let Some(why) = crate::calls::refusal(model, entry.as_ref()) {
            return Err(format!("{why}; the next tasks still run with {}", self.current.model));
        }
        self.current.model = model.to_string();
        Ok(())
    }
}

/// A task's `invoked` with the switch in force: unchanged when nothing is switched; else the model the task runs with
/// and, when the effort differs from the header's, the effort and its way (`effort_param`).
pub(crate) fn invoked(invoked: Value, recorded: &Current, current: &Current) -> Value {
    if recorded == current {
        return invoked;
    }
    let mut invoked = if invoked.is_null() { json!({"rules": [], "model": current.model}) } else { invoked };
    if recorded.thinking != current.thinking {
        record_effort(&mut invoked, current);
    }
    if current.accept_slow && !recorded.accept_slow {
        invoked["accept_slow"] = json!(true);
    }
    invoked
}

/// The effort of `current` written as a header writes it.
fn record_effort(into: &mut Value, current: &Current) {
    into["effort"] = json!(current.effort_name());
    match current.thinking {
        Some(thinking) => into["effort_param"] = json!(thinking.param.name()),
        None => if let Some(object) = into.as_object_mut() {
            object.remove("effort_param");
        },
    }
}

/// The header with the model and effort in force: what a subagent's child records (design page §30), so its own
/// journal replays alone with what it ran with, and what the journal `/clear` starts records.
pub(crate) fn in_force(header: &Value, recorded: &Current, current: &Current) -> Value {
    let mut header = header.clone();
    if recorded != current {
        header["model"] = json!(current.model);
        record_effort(&mut header, current);
    }
    if current.accept_slow {
        header["accept_slow"] = json!(true);
    }
    header
}

#[cfg(test)]
mod tests {
    use super::*;
    use nibux_api::{Effort, EffortParam};

    fn current(model: &str, thinking: Option<Thinking>) -> Current {
        Current { model: model.to_string(), thinking, accept_slow: false }
    }

    #[test]
    fn a_consent_given_on_a_continued_session_is_recorded_in_each_task_and_in_a_childs_header() {
        let header = current("m", None);
        let given = Current { accept_slow: true, ..header.clone() };
        assert_eq!(invoked(Value::Null, &header, &given), json!({"rules": [], "model": "m", "accept_slow": true}));
        assert_eq!(invoked(Value::Null, &given, &given), Value::Null, "given at the start: the header holds it");
        assert_eq!(in_force(&json!({"model": "m"}), &given, &given)["accept_slow"], true);
        assert!(in_force(&json!({"model": "m"}), &header, &header).get("accept_slow").is_none());
    }

    #[test]
    fn a_switch_is_recorded_in_the_tasks_event_and_nothing_when_nothing_is_switched() {
        let header = current("m", None);
        assert_eq!(invoked(Value::Null, &header, &header), Value::Null, "an old session's task is recorded as before");
        assert_eq!(invoked(Value::Null, &header, &current("big", None)), json!({"rules": [], "model": "big"}));
        let low = Some(Thinking { effort: Effort::Low, param: EffortParam::ReasoningEffort });
        assert_eq!(invoked(Value::Null, &header, &current("m", low)),
                   json!({"rules": [], "model": "m", "effort": "low", "effort_param": "reasoning_effort"}));
        let command = json!({"name": "review", "rules": [], "model": "c"});
        assert_eq!(invoked(command, &current("m", low), &header)["effort"], "server", "back to the server's own: said");
    }
}
