//! Compaction: WHEN the conversation must be summarised, and what asks the model for the summary.
use crate::view::View;
use crate::{ContextError, Setup};

/// What asks the model for its summary (the last message of the compaction request): why, then what to write.
pub(crate) const ASK: &str = "The conversation is about to exceed the context.";
/// The same, when the person asked for it (`/compact`).
pub(crate) const ASKED: &str = "The person asked to compact the conversation now.";
pub(crate) const WRITE: &str = "Write the summary of the work so far, for yourself: what was asked, what you did and \
found (the files, commands and results that matter), and what remains to do. Plain text only: it will replace the \
conversation above.";

/// The token bound of the summary: what the budget leaves once the session's fixed start (what the server counted
/// for the first request) and one answer are set aside — so the compacted conversation leaves room for a turn.
pub(crate) fn summary_room(view: &View, setup: &Setup) -> Result<u64, ContextError> {
    let fixed = view.first_prompt.unwrap_or(0) + setup.reply_tokens;
    if fixed >= setup.budget_tokens {
        return Err(ContextError::OverBudget { used: fixed, budget: setup.budget_tokens });
    }
    Ok(setup.budget_tokens - fixed)
}

/// The tokens at which compaction is due: the budget's share `compact_at` (percent), the whole budget without it.
fn threshold(setup: &Setup) -> u64 {
    setup.compact_at.map_or(setup.budget_tokens, |percent| setup.budget_tokens * u64::from(percent.min(100)) / 100)
}

/// Whether the next request must be the compaction. Arithmetic on what the server counted; bytes stand for the
/// tokens nobody counted yet (a token is at least one byte: early at worst, never late). With `compact_at`, a
/// compacted start already above the share is not compacted again in vain: the overflow rule then holds.
pub(crate) fn due(view: &View, setup: &Setup) -> Result<bool, ContextError> {
    if view.answers == 0 {
        return Ok(false);                            // nothing counted yet for this shape: the server says
    }
    let used = view.counted + view.added + setup.reply_tokens;
    let at = threshold(setup);
    if used <= at {
        return Ok(false);
    }
    match view.base {
        Some(base) if view.compacted && base + setup.reply_tokens > setup.budget_tokens =>
            Err(ContextError::OverBudget { used: base + setup.reply_tokens, budget: setup.budget_tokens }),
        Some(base) if view.compacted && base + setup.reply_tokens > at && used <= setup.budget_tokens => Ok(false),
        _ => Ok(true),
    }
}
