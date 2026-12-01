//! Bytes typed, as keys: a UTF-8 character whole (never half a code point), the control keys, and the escape
//! sequences terminals send for the arrows, Home, End and Delete. Pure: no terminal here.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Key {
    Char(char),
    Enter,
    Left,
    Right,
    /// Home or Ctrl-A.
    Home,
    /// End or Ctrl-E.
    End,
    Backspace,
    Delete,
    /// Ctrl-U: delete to the start of the line.
    ToStart,
    /// Ctrl-K: delete to the end of the line.
    ToEnd,
    /// Ctrl-W: delete the word before the cursor.
    WordBack,
    Up,
    Down,
    /// Ctrl-D: the end on an empty line, else Delete.
    CtrlD,
    /// Anything else (another control key, an unknown sequence, a byte that is not UTF-8): passed over.
    Other,
}

/// One key read off the start of `bytes`, and how many bytes it took; `None` while it is not whole yet.
pub(crate) fn decode(bytes: &[u8]) -> Option<(Key, usize)> {
    let first = *bytes.first()?;
    match first {
        0x1b => escape(bytes),
        0x00..=0x1f | 0x7f => Some((control(first), 1)),
        0x20..=0x7e => Some((Key::Char(char::from(first)), 1)),
        _ => character(bytes),
    }
}

fn control(byte: u8) -> Key {
    match byte {
        b'\r' | b'\n' => Key::Enter,
        0x01 => Key::Home,
        0x05 => Key::End,
        0x04 => Key::CtrlD,
        0x08 | 0x7f => Key::Backspace,
        0x0b => Key::ToEnd,
        0x15 => Key::ToStart,
        0x17 => Key::WordBack,
        _ => Key::Other,
    }
}

/// `ESC [ … final` or `ESC O final` (the parameters, digits and `;`, read and mostly passed over: a modifier such as
/// Ctrl-Right's `1;5` keeps the key). An ESC followed by anything else is passed over alone, so the next key is kept.
fn escape(bytes: &[u8]) -> Option<(Key, usize)> {
    let introducer = *bytes.get(1)?;
    if introducer != b'[' && introducer != b'O' {
        return Some((Key::Other, 1));
    }
    let end = bytes[2..].iter().position(|b| (0x40..=0x7e).contains(b))? + 2;
    let parameters = std::str::from_utf8(&bytes[2..end]).unwrap_or("");
    let first = parameters.split(';').next().unwrap_or("");
    let key = match (bytes[end], first) {
        (b'A', _) => Key::Up,
        (b'B', _) => Key::Down,
        (b'C', _) => Key::Right,
        (b'D', _) => Key::Left,
        (b'H', _) | (b'~', "1" | "7") => Key::Home,
        (b'F', _) | (b'~', "4" | "8") => Key::End,
        (b'~', "3") => Key::Delete,
        _ => Key::Other,
    };
    Some((key, end + 1))
}

/// A character of two to four bytes, once all its bytes are there; a byte that cannot start one is passed over.
fn character(bytes: &[u8]) -> Option<(Key, usize)> {
    let length = match bytes[0] {
        0xc2..=0xdf => 2,
        0xe0..=0xef => 3,
        0xf0..=0xf4 => 4,
        _ => return Some((Key::Other, 1)),
    };
    let whole = bytes.get(..length)?;
    match std::str::from_utf8(whole).ok().and_then(|s| s.chars().next()) {
        Some(c) => Some((Key::Char(c), length)),
        None => Some((Key::Other, 1)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(mut bytes: &[u8]) -> Vec<Key> {
        let mut keys = Vec::new();
        while let Some((key, n)) = decode(bytes) {
            keys.push(key);
            bytes = &bytes[n..];
        }
        assert!(bytes.is_empty(), "left undecoded: {bytes:?}");
        keys
    }

    #[test]
    fn the_control_keys_and_the_sequences_of_the_arrows_home_end_and_delete() {
        assert_eq!(all(b"\x01\x05\x04\x08\x7f\x0b\x15\x17\r\n\x07"), [Key::Home, Key::End, Key::CtrlD, Key::Backspace, Key::Backspace,
                   Key::ToEnd, Key::ToStart, Key::WordBack, Key::Enter, Key::Enter, Key::Other]);
        assert_eq!(all(b"\x1b[A\x1b[B\x1b[C\x1b[D\x1bOA\x1bOD"), [Key::Up, Key::Down, Key::Right, Key::Left, Key::Up, Key::Left]);
        assert_eq!(all(b"\x1b[H\x1b[F\x1bOH\x1bOF\x1b[1~\x1b[7~\x1b[4~\x1b[8~\x1b[3~"),
                   [Key::Home, Key::End, Key::Home, Key::End, Key::Home, Key::Home, Key::End, Key::End, Key::Delete]);
        assert_eq!(all(b"\x1b[1;5C\x1b[5~"), [Key::Right, Key::Other], "a modifier keeps the key; Page Up is passed over");
        assert_eq!(all(b"\x1bx"), [Key::Other, Key::Char('x')], "an ESC alone is passed over, the next key kept");
    }

    #[test]
    fn a_character_is_whole_or_waited_for_never_half_a_code_point() {
        assert_eq!(all("aé中🦀".as_bytes()), [Key::Char('a'), Key::Char('é'), Key::Char('中'), Key::Char('🦀')]);
        let crab = "🦀".as_bytes();
        for cut in 1..crab.len() {
            assert_eq!(decode(&crab[..cut]), None, "{cut} bytes of 4: wait");
        }
        assert_eq!(decode(b"\x1b"), None, "an ESC alone waits for the next byte");
        assert_eq!(decode(b"\x1b[1;"), None, "a sequence waits for its final byte");
        assert_eq!(all(b"\xff\xc3\x28"), [Key::Other, Key::Other, Key::Char('(')], "bytes that are not UTF-8 passed over");
    }
}
