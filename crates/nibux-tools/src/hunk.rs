//! What an edit changed, as the lines around it with their numbers (design page §19): the model reads where its edit
//! landed, and a terminal draws it as a diff. One format, read by the view: `  N │ line` context, `- N │ line` removed,
//! `+ N │ line` added; the first line says what was done and where.

/// Lines of context kept on each side of the change.
const CONTEXT: usize = 2;

/// `before` and `after` are the whole file; the change starts at line `start` (0-based) and spans `removed` lines of
/// `before` and `added` lines of `after`.
pub(crate) fn hunk(said: &str, before: &str, after: &str, start: usize, removed: usize, added: usize) -> String {
    let old: Vec<&str> = before.lines().collect();
    let new: Vec<&str> = after.lines().collect();
    let mut out = vec![said.to_string()];
    let from = start.saturating_sub(CONTEXT);
    for (i, line) in old.iter().enumerate().take(start).skip(from) {
        out.push(format!("  {} │ {line}", i + 1));
    }
    for (i, line) in old.iter().enumerate().skip(start).take(removed) {
        out.push(format!("- {} │ {line}", i + 1));
    }
    for (i, line) in new.iter().enumerate().skip(start).take(added) {
        out.push(format!("+ {} │ {line}", i + 1));
    }
    for (i, line) in new.iter().enumerate().skip(start + added).take(CONTEXT) {
        out.push(format!("  {} │ {line}", i + 1));
    }
    out.join("\n")
}

/// The 0-based line where byte `at` of `text` is.
pub(crate) fn line_of(text: &str, at: usize) -> usize {
    text[..at].matches('\n').count()
}
