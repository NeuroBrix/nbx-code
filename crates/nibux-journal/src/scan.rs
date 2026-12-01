//! Reads a journal's bytes into whole events, telling a torn last line from corruption.
use crate::{Event, JournalError};

/// The events of `bytes` and the byte length they occupy. A last line without its newline is a tear; any other
/// broken line, or a sequence that does not count up from 0, is corruption.
pub(crate) fn whole_events(bytes: &[u8]) -> Result<(Vec<Event>, u64), JournalError> {
    let mut events: Vec<Event> = Vec::new();
    let mut start = 0usize;
    while start < bytes.len() {
        let Some(len) = bytes[start..].iter().position(|&b| b == b'\n') else {
            return Err(torn(&events, start));
        };
        let line = events.len() + 1;
        let event: Event = serde_json::from_slice(&bytes[start..start + len])
            .map_err(|e| JournalError::Corrupt { line, why: e.to_string() })?;
        if event.seq != events.len() as u64 {
            let why = format!("its sequence number is {}, the journal's next is {}", event.seq, events.len());
            return Err(JournalError::Corrupt { line, why });
        }
        events.push(event);
        start += len + 1;
    }
    Ok((events, start as u64))
}

fn torn(events: &[Event], whole_bytes: usize) -> JournalError {
    match events.last() {
        Some(last) => JournalError::Torn { last_whole_seq: last.seq, whole_bytes: whole_bytes as u64 },
        None => JournalError::Corrupt { line: 1, why: "the journal holds no whole event".to_string() },
    }
}
