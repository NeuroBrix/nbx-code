//! Keeps what is handed back to the model within a bound, and says what was cut.

/// The most bytes of one result's output.
pub(crate) const MOST: usize = 30_000;

pub(crate) fn bounded(mut text: String) -> String {
    if text.len() <= MOST {
        return text;
    }
    let mut cut = MOST;
    while !text.is_char_boundary(cut) {
        cut -= 1;
    }
    let dropped = text.len() - cut;
    text.truncate(cut);
    text.push_str(&format!("\n[{dropped} bytes of output cut: ask for a narrower command]"));
    text
}
