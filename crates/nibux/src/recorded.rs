//! What a session's header fixes for its whole length, and a replay takes from it (design pages §23, §13, §36): where
//! the plan is shown, the repeat rule, the sampling and the thinking asked, when to compact. A new session takes them from its options
//! and writes them in its header; `verify` reads them back, a key absent meaning what nibux did before that key existed.
use crate::args::Options;
use nibux_api::{Effort, EffortParam, Thinking};
use nibux_context::{PlanShown, RepeatBy, RepeatRule, Sampling};
use serde_json::{json, Value};

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Fixed {
    pub(crate) plan_shown: PlanShown,
    pub(crate) repeat: RepeatRule,
    pub(crate) sampling: Sampling,
    /// Compact at this share of the window, in percent; `None`: on overflow.
    pub(crate) compact_at: Option<u8>,
}

impl Fixed {
    /// A new session's: the plan in its tool's result, today's repeat rule, the sampling asked.
    pub(crate) fn new(options: &Options) -> Fixed {
        Fixed { plan_shown: PlanShown::InResult, repeat: RepeatRule::NEW, sampling: options.sampling, compact_at: options.compact_at }
    }

    /// What the header records of it.
    pub(crate) fn header(&self) -> Value {
        let mut header = json!({"plan_shown": if self.plan_shown == PlanShown::InResult { "result" } else { "system" },
                                "repeat_by": if self.repeat.by == RepeatBy::Value { "value" } else { "as_written" },
                                "repeat_cycle": self.repeat.longest_cycle, "refusals_stop": self.repeat.refusals_stop,
                                "plan_held": self.repeat.plan_held, "temperature": self.sampling.temperature});
        if let Some(p) = self.sampling.top_p {
            header["top_p"] = json!(p);
        }
        header["compact_at"] = self.compact_at.map_or(json!("overflow"), |p| json!(p));
        header["effort"] = json!(self.sampling.thinking.map_or("server", |t| t.effort.name()));
        if let Some(thinking) = self.sampling.thinking {
            header["effort_param"] = json!(thinking.param.name());
        }
        header
    }

    /// A recorded session's. A header without `plan_shown` had the plan in the system message; without `repeat_by` it
    /// compared arguments as written (before 2026-11-30); without `repeat_cycle` it caught only the same call in a row
    /// (before 2026-12-01); without `refusals_stop` and `plan_held` refused calls went on to the turn limit and an unfinished
    /// plan ended as done (before 2026-12-30); without `temperature` / `top_p` it sampled at temperature 0, `top_p` unset, and without
    /// `effort` it said nothing of the thinking, and without `compact_at` it compacted on overflow (written before those settings).
    /// A `repeat_cycle` no build writes (0 turns the rule off; larger than today's; not a number) is refused by name
    ///: the journal is neither replayed nor continued.
    pub(crate) fn recorded(header: &Value) -> Result<Fixed, String> {
        let plan_shown = if header["plan_shown"] == "result" { PlanShown::InResult } else { PlanShown::InSystem };
        let by = if header["repeat_by"] == "value" { RepeatBy::Value } else { RepeatBy::AsWritten };
        let longest_cycle = recorded_cycle(&header["repeat_cycle"])?;
        let sampling = Sampling { temperature: header["temperature"].as_f64().unwrap_or(Sampling::REPRODUCIBLE.temperature),
                                  top_p: header["top_p"].as_f64(), thinking: thinking(header) };
        let compact_at = header["compact_at"].as_u64().and_then(|p| u8::try_from(p).ok());
        Ok(Fixed { plan_shown, repeat: RepeatRule { by, longest_cycle, refusals_stop: header["refusals_stop"] == true,
                                                     plan_held: header["plan_held"] == true }, sampling, compact_at })
    }
}

/// The longest cycle a header recorded: absent, 1 (a journal written before cycles were caught); else 1 to today's.
fn recorded_cycle(value: &Value) -> Result<usize, String> {
    let most = RepeatRule::NEW.longest_cycle;
    match value {
        Value::Null => Ok(1),
        _ => value.as_u64().and_then(|n| usize::try_from(n).ok()).filter(|n| (1..=most).contains(n)).ok_or_else(|| format!(
            "header: repeat_cycle {value} is not a value nibux writes (absent, or 1 to {most}): the journal is not replayed")),
    }
}

/// The thinking a header recorded: its effort in the way it names; none for `server`, an absent or unknown key.
fn thinking(header: &Value) -> Option<Thinking> {
    let effort = header["effort"].as_str().and_then(|e| Effort::from_name(e).ok()).flatten()?;
    let param = header["effort_param"].as_str().and_then(|p| EffortParam::from_name(p).ok())?;
    Some(Thinking { effort, param })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_header_gives_back_what_it_recorded_and_an_older_one_what_nibux_did_then() {
        let fixed = Fixed { plan_shown: PlanShown::InResult, repeat: RepeatRule::NEW, sampling: Sampling { temperature: 0.7, top_p: Some(0.9),
                           thinking: Some(Thinking { effort: Effort::Low, param: EffortParam::ChatTemplateKwargs }) },
                           compact_at: Some(80) };
        assert_eq!(Fixed::recorded(&fixed.header()).unwrap(), fixed);
        let old = Fixed::recorded(&json!({"level": "project"})).unwrap();
        assert_eq!((old.plan_shown, old.repeat.by, old.repeat.longest_cycle), (PlanShown::InSystem, RepeatBy::AsWritten, 1));
        assert_eq!((old.repeat.refusals_stop, old.repeat.plan_held), (false, false));
        assert_eq!(old.sampling, Sampling::REPRODUCIBLE, "an older header sampled at temperature 0, top_p unset");
        assert_eq!(old.compact_at, None, "and compacted on overflow");
    }
}
