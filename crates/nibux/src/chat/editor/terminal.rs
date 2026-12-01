//! The terminal under the editor: its standard input put out of line mode while a line is typed (no echo, each key
//! as it comes), and put back after, or by `restore` from the quitting Ctrl-C (an exit runs no drop). Signals stay
//! on: Ctrl-C still reaches the chat's handler (design page §21), Ctrl-Z still suspends.
//! The same interface on each system: `Raw` (while it lives) and `restore`.
#[cfg(unix)]
#[path = "terminal_unix.rs"]
mod os;
#[cfg(windows)]
#[path = "terminal_windows.rs"]
mod os;

pub(crate) use os::{restore, Raw};
