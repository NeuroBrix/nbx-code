//! What a child hands back stays within the tools' bound (30 000 bytes, `nibux-tools`), and says what was cut.

/// The most bytes of one text handed back.
const MOST: usize = 30_000;

pub(crate) fn cut(mut text: String) -> String {
    if text.len() <= MOST {
        return text;
    }
    let mut at = MOST;
    while !text.is_char_boundary(at) {
        at -= 1;
    }
    let dropped = text.len() - at;
    text.truncate(at);
    text.push_str(&format!("\n[… {dropped} bytes cut]"));
    text
}
