//! The bound on one message from a server (review finding M9-2): a line, a body or an event is read up to it, never whole past
//! it. Going over is the I/O error of kind `FileTooLarge`, which the transports turn into `McpError::TooLarge`.
use std::io::{self, BufRead, ErrorKind};

/// The most bytes of one message from a server: a stdio line, an HTTP body, an event's data, a head's line.
pub(crate) const MOST_MESSAGE: usize = 4 << 20;

/// The error a bounded read gives past `MOST_MESSAGE`.
pub(crate) fn over() -> io::Error {
    io::Error::new(ErrorKind::FileTooLarge, format!("a message over {MOST_MESSAGE} bytes"))
}

/// The next line, its newline kept; None at the end. Past `MOST_MESSAGE` bytes: `over()`, the rest of the line left
/// unread (`skip_line` passes over it without keeping it).
pub(crate) fn line(reader: &mut (impl BufRead + ?Sized)) -> io::Result<Option<String>> {
    let mut bytes = Vec::new();
    loop {
        let buffer = reader.fill_buf()?;
        if buffer.is_empty() {
            break;
        }
        let (take, ended) = match buffer.iter().position(|b| *b == b'\n') {
            Some(at) => (at + 1, true),
            None => (buffer.len(), false),
        };
        if bytes.len() + take > MOST_MESSAGE {
            return Err(over());
        }
        bytes.extend_from_slice(&buffer[..take]);
        reader.consume(take);
        if ended {
            break;
        }
    }
    if bytes.is_empty() {
        return Ok(None);
    }
    String::from_utf8(bytes).map(Some).map_err(|e| io::Error::new(ErrorKind::InvalidData, e))
}

/// Pass over the rest of a line, keeping nothing of it.
pub(crate) fn skip_line(reader: &mut (impl BufRead + ?Sized)) -> io::Result<()> {
    loop {
        let buffer = reader.fill_buf()?;
        if buffer.is_empty() {
            return Ok(());
        }
        match buffer.iter().position(|b| *b == b'\n') {
            Some(at) => {
                reader.consume(at + 1);
                return Ok(());
            }
            None => {
                let n = buffer.len();
                reader.consume(n);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_at_the_bound_is_read_and_one_byte_more_is_over_and_passed_over() {
        let at = format!("{}\n", "a".repeat(MOST_MESSAGE - 1));
        let past = format!("{}\nnext\n", "b".repeat(MOST_MESSAGE));
        let mut reader = io::Cursor::new(format!("{at}{past}").into_bytes());
        assert_eq!(line(&mut reader).unwrap().map(|l| l.len()), Some(MOST_MESSAGE));
        assert_eq!(line(&mut reader).unwrap_err().kind(), ErrorKind::FileTooLarge);
        skip_line(&mut reader).unwrap();
        assert_eq!(line(&mut reader).unwrap().as_deref(), Some("next\n"));
        assert_eq!(line(&mut reader).unwrap(), None);
    }
}
