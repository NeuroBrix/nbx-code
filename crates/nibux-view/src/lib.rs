//! The view: what a terminal shows a person of a session (design page §14, redrawn by §19).
//!
//! CONTRACT (brick 9 of NBX Code; it EXECUTES — events in, text out — and decides nothing).
//! - `Screen::event(event)` -> the text for one loop event, in LANES with a 2-column gutter: the person `›` (the
//!   request bold on a full-width band), the agent `●` (its Markdown rendered as it streams, whole lines only, words
//!   wrapped behind the gutter), a tool call `▸` (one line: the tool and its subject), tool output `│` (dimmed, folded
//!   after 8 lines; a file read as highlighted numbered code on a band; an edit as a diff on red and green bands), a
//!   question `?` (what would be done, WHOLE — a person approves all of it), a turn's end as a thin rule with its
//!   number, time, speed and `grammar ✓` when the server's grammar shaped the call.
//! - `Screen::banner`, `prompt`, `request`, `question`, `ended`: the session's start, the person's turn, a question,
//!   how a task ended (an answer already streamed is not said twice).
//! - Colours are ROLES in one file (`theme.rs`): dark, light, or plain — plain gives the same text and gutters with no
//!   escape sequence (NO_COLOR, an output that is not a terminal).
//! - It never shortens what the MODEL reads: it shows less to the person, the journal holds everything.

mod highlight;
mod markdown;
mod screen;
mod theme;

pub use highlight::{language, line as code_line, Lang};
pub use markdown::Narrative;
pub use screen::{cut, Screen, SPEED_SECONDS, SPEED_TOKENS};
pub use theme::{visible_width, Role, Theme, Weight};
