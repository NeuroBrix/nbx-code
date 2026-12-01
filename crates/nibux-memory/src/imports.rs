//! `@path` imports in a memory file (design page §25). An import is a word that starts with `@` at the start of a line
//! or after a space, outside a fenced code block. It is read by nibux, not by a sandboxed command, so through the guard
//! (`guard.rs`: inside the root of the memory file the chain started from — a project's imports never reach `~/.nibux/`,
//! review finding NB-1 —, links resolved, never a secret's, a regular file of at most 256 KiB),
//! at most 5 levels deep, never a cycle, each file once per memory file (read again it says it is already included),
//! at most `MOST_IMPORTS` reads in all. Where it points: relative to the importing
//! file, `~/` for the home, or absolute. A word shaped as a path (a `/` or a `.` in it) that is not read is refused in
//! the text, the same text whether its target is missing or a secret's; a bare word not read is text (`@alice`).
use crate::guard::{self, Refused};
use crate::Catalogue;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

/// The deepest an import may lie below the file the session read.
const DEPTH: usize = 5;
/// The most imports read for one memory file, every level together (review finding M8-3: N imports a level, 5 levels deep).
const MOST_IMPORTS: usize = 64;

/// The files being read, from the memory file down; every file read in this memory file's expansion (review finding M8-3: the
/// cycle check alone sees only the current chain, so siblings importing one file read it again at every level); and
/// how many imports were read.
struct Chain {
    stack: Vec<PathBuf>,
    seen: BTreeSet<PathBuf>,
    reads: usize,
}

/// `text` (the content of `file`, as the file system names it) with its imports expanded.
pub(crate) fn expand(c: &Catalogue, text: &str, file: &Path) -> String {
    let chain = &mut Chain { stack: vec![file.to_path_buf()], seen: BTreeSet::from([file.to_path_buf()]), reads: 0 };
    expand_at(c, text, file, chain)
}

fn expand_at(c: &Catalogue, text: &str, file: &Path, chain: &mut Chain) -> String {
    let mut out = String::new();
    let mut fenced = false;
    for line in text.split_inclusive('\n') {
        if line.trim_start().starts_with("```") {
            fenced = !fenced;
        }
        if fenced {
            out.push_str(line);
            continue;
        }
        out.push_str(&expand_line(c, line, file, chain));
    }
    out
}

/// One line: each `@word` read replaced by `@word:` and the file's (expanded) text, or by its refusal.
fn expand_line(c: &Catalogue, line: &str, file: &Path, chain: &mut Chain) -> String {
    let mut out = String::new();
    for word in line.split_inclusive(char::is_whitespace) {
        let bare = word.trim_end();
        let Some(target) = bare.strip_prefix('@').map(|t| t.trim_end_matches([',', ';', ':', ')', '!', '?', '.'])) else {
            out.push_str(word);
            continue;
        };
        let Some(text) = Some(target).filter(|t| !t.is_empty()).and_then(|t| imported(c, t, &resolve(c, t, file), chain)) else {
            out.push_str(word);                                      // not an import: text (an @name)
            continue;
        };
        out.push_str(&format!("@{target}:\n{text}"));
        out.push_str(&bare[1 + target.len()..]);                    // the punctuation after it, kept
        out.push_str(&word[bare.len()..]);
    }
    out
}

/// Where an import's word points.
fn resolve(c: &Catalogue, target: &str, file: &Path) -> PathBuf {
    if let Some(rest) = target.strip_prefix("~/") {
        return c.home_dir().join(rest);
    }
    let candidate = Path::new(target);
    if candidate.is_absolute() {
        return candidate.to_path_buf();
    }
    file.parent().unwrap_or(Path::new("/")).join(candidate)
}

/// The text an import stands for: its file's expanded text, or its refusal; `None` for a bare word not read.
fn imported(c: &Catalogue, target: &str, path: &Path, chain: &mut Chain) -> Option<String> {
    let refused = |why: Refused| (target.contains('/') || target.contains('.')).then(|| format!("{}\n", why.text(target)));
    let Some(real) = guard::allowed_from(c, &chain.stack[0], path) else { return refused(Refused::NotRead) };
    if let Some(why) = refusal(c, &real, chain) {
        return Some(format!("[refused: {why}]\n"));
    }
    let text = match guard::read(c, &real) {
        Ok((_, text)) => text,
        Err(why) => return refused(why),
    };
    chain.reads += 1;
    chain.seen.insert(real.clone());
    chain.stack.push(real.clone());
    let expanded = expand_at(c, &text, &real, chain);
    chain.stack.pop();
    Some(if expanded.ends_with('\n') { expanded } else { format!("{expanded}\n") })
}

/// Why an allowed import may not be read, if it may not.
fn refusal(c: &Catalogue, real: &Path, chain: &Chain) -> Option<String> {
    let shown = c.shown(real);
    if chain.stack.iter().any(|p| p == real) {
        return Some(format!("{shown} is a cycle back to a file already being read"));
    }
    if chain.seen.contains(real) {
        return Some(format!("{shown} is already included above"));
    }
    if chain.stack.len() > DEPTH {
        return Some(format!("{shown} lies deeper than {DEPTH} levels of imports"));
    }
    if chain.reads >= MOST_IMPORTS {
        return Some(format!("{shown} is past the {MOST_IMPORTS} imports one memory file may read"));
    }
    None
}
