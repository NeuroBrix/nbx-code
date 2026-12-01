//! Subagents: a child run ordered by the model, on its own journal, with the tools and model of its definition.
//!
//! CONTRACT (brick 12 of NBX Code, design page §30; it ORDERS a child run and decides nothing the other bricks decide:
//! the permissions brick decides each call of the child, the sandbox confines it, the loop runs it; std, serde_json).
//! - Takes: the session's subagents (brick 16's `Subagent`: name, description, tools, model, isolation, prompt), the
//!   parent's tools as the loop sees them, and for a run the parent's pieces (`Child`): transport, asker, setup, mode,
//!   rules, limits, calls, cancel, header, project.
//! - Gives:
//!   - `spec(agents)` -> the `agent` tool (`{"name", "task"}`), its description listing each subagent; `None` when
//!     the session has none. Effect `RunsProcess`; subject the subagent's name (`SubjectKind::Name`).
//!   - `order(arguments, agents, parent tools, parent model)` -> the `Order`: the definition, the task, the child's
//!     tools (the parent's filtered to the definition's list; an empty list: all of them; never `agent`; `plan` is
//!     the loop's own and is skipped), its model (the definition's, or the parent's for none or `inherit`).
//!   - `Filtered`: a runner seen through a list of names: its specs are the list's, any other call an error result.
//!   - `Place::make(isolation, project, label)`: the child's sandbox project root — the parent's, or a git worktree
//!     of the project's `HEAD` made by nibux in a private folder of the temporary directory
//!     (`nibux-worktree-<label>-<random>`, mode 0700, made only if absent), every git nibux runs hardened (no hook,
//!     fsmonitor, transport, submodule entered, inherited `GIT_*`); `close()` removes an unchanged worktree and keeps
//!     a changed one, saying which.
//!   - `dispatch(order, place, child, tools)` -> ONE tool result: a `nibux_loop::run` on a NEW journal
//!     (`<project>/.nibux/sessions/<child.name>.jsonl`) whose header is the parent's with `model`, `rules` and
//!     `subagent` (name, file, prompt, tools, model, parent, call, isolation, worktree) — what `verify` needs to replay
//!     it alone; instructions = the definition's prompt. `Done(answer)` -> the answer and a line naming the subagent,
//!     `done` and the journal; any other outcome -> an error result with the outcome by name and the journal.
//! - Refuses by name (an error result the model reads; nothing runs): arguments not `{"name", "task"}`; an unknown
//!   subagent (the list given); a tool of the definition the session does not have (each named); `agent` in a
//!   definition (no nesting); a call of the child outside its list; `isolation: worktree` outside a git repository.

mod bound;
mod child;
mod order;
mod worktree;

pub use child::{dispatch, journal_name, result_of, Child};
pub use order::{order, spec, Filtered, Order, TOOL};
pub use worktree::Place;
