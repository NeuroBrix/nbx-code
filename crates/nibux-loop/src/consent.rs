//! A very slow plan (the server's 409 `slow_plan_consent_required`): the person is asked once, and the answer is a
//! journal event, so the consent holds for the rest of the session and a replay reads it back.
use crate::{Outcome, Parts};
use nibux_api::SlowPlan;
use nibux_journal::{Event, Journal, JournalError, Kind};
use serde_json::{json, Value};

/// Whether the requests carry the consent: given before the session ran, or a yes this journal records.
pub(crate) fn given(parts: &Parts) -> Result<bool, JournalError> {
    if parts.accept_slow {
        return Ok(true);
    }
    Ok(consented(&Journal::read(parts.journal.path())?))
}

/// Whether the person said yes to a very slow plan in this journal (a subagent's child takes its parent's consent).
pub fn consented(events: &[Event]) -> bool {
    events.iter().any(|e| e.kind == Kind::Consent && e.data["answer"] == true)
}

/// A request's event says it carried the consent; a request without it records nothing new (older journals replay).
pub(crate) fn recorded(mut event: Value, accept_slow: bool) -> Value {
    if accept_slow {
        event["accept_slow"] = json!(true);
    }
    event
}

/// The server's words and the person's answer, recorded; `Some` ends the task (no consent), `None`: resend.
pub(crate) fn asked(parts: &mut Parts, plan: &SlowPlan) -> Result<Option<Outcome>, JournalError> {
    let said = nibux_api::ApiError::SlowPlan(Box::new(plan.clone())).to_string();
    parts.journal.append(Kind::Error, json!({"what": said, "from": "server", "slow_plan": plan.body}))?;
    let answer = parts.asker.slow_plan(plan);
    parts.journal.append(Kind::Consent, json!({"answer": answer, "model": plan.model, "estimate": plan.estimate_display}))?;
    Ok((!answer).then(|| Outcome::NeedsConsent(refused(plan))))
}

/// What a task without the consent ends with: the plan, the estimate, and how to consent.
pub fn refused(plan: &SlowPlan) -> String {
    format!("not started: {} would run with {} (estimated: {}). This may take a very long time. Re-run with --accept-slow to proceed.",
            plan.model, plan.strategy_label, plan.estimate_display)
}
