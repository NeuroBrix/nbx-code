//! Code looks like code: a small tokenizer of ours — keywords, strings, comments, numbers — for the languages an
//! agent meets most (design page §19). It colours; it never changes a character.
use crate::theme::{Role, Theme, Weight};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lang {
    Python,
    Rust,
    Script,
    Shell,
    Json,
}

const PYTHON: &[&str] = &["def", "class", "return", "if", "elif", "else", "for", "while", "in", "import", "from", "as",
    "with", "try", "except", "finally", "raise", "pass", "break", "continue", "lambda", "yield", "not", "and", "or",
    "is", "None", "True", "False", "self", "async", "await", "global"];
const RUST: &[&str] = &["fn", "let", "mut", "pub", "struct", "enum", "impl", "trait", "use", "mod", "match", "if",
    "else", "for", "while", "loop", "return", "self", "Self", "crate", "const", "static", "as", "in", "where", "true",
    "false", "Some", "None", "Ok", "Err", "move", "ref", "dyn"];
const SCRIPT: &[&str] = &["function", "const", "let", "var", "return", "if", "else", "for", "while", "class", "new",
    "import", "export", "from", "default", "async", "await", "true", "false", "null", "undefined", "this", "type",
    "interface"];
const SHELL: &[&str] = &["if", "then", "else", "fi", "for", "do", "done", "while", "case", "esac", "function", "export",
    "cd", "echo", "return", "in"];
const JSON: &[&str] = &["true", "false", "null"];

/// The language of a file name's extension or a fence's tag.
pub fn language(name: &str) -> Option<Lang> {
    let tag = name.rsplit('.').next().unwrap_or(name).to_ascii_lowercase();
    match tag.as_str() {
        "py" | "python" => Some(Lang::Python),
        "rs" | "rust" => Some(Lang::Rust),
        "js" | "ts" | "jsx" | "tsx" | "mjs" | "javascript" | "typescript" => Some(Lang::Script),
        "sh" | "bash" | "zsh" | "shell" | "console" => Some(Lang::Shell),
        "json" => Some(Lang::Json),
        _ => None,
    }
}

fn spec(lang: Lang) -> (&'static [&'static str], &'static str) {
    match lang {
        Lang::Python => (PYTHON, "#"),
        Lang::Rust => (RUST, "//"),
        Lang::Script => (SCRIPT, "//"),
        Lang::Shell => (SHELL, "#"),
        Lang::Json => (JSON, "\u{0}"),
    }
}

/// One line of code, coloured. `None` for the language: the line in the code colour, unhighlighted.
pub fn line(text: &str, lang: Option<Lang>, theme: Theme) -> String {
    let Some(lang) = lang else { return theme.paint(Role::Code, Weight::default(), text) };
    let (keywords, comment) = spec(lang);
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        let rest: String = chars[i..].iter().collect();
        let c = chars[i];
        let (role, len) = if rest.starts_with(comment) {
            (Role::Comment, chars.len() - i)
        } else if c == '"' || c == '\'' || c == '`' {
            (Role::Str, quoted(&chars[i..], c))
        } else if c.is_ascii_digit() {
            (Role::Number, chars[i..].iter().take_while(|d| d.is_ascii_alphanumeric() || **d == '.' || **d == '_').count())
        } else if c.is_alphabetic() || c == '_' {
            let n = chars[i..].iter().take_while(|w| w.is_alphanumeric() || **w == '_').count();
            let word: String = chars[i..i + n].iter().collect();
            (if keywords.contains(&word.as_str()) { Role::Keyword } else { Role::Code }, n)
        } else {
            (Role::Code, 1)
        };
        let piece: String = chars[i..i + len].iter().collect();
        out.push_str(&theme.paint(role, Weight { bold: role == Role::Keyword, italic: role == Role::Comment }, &piece));
        i += len;
    }
    out
}

/// The length of a quoted string from its opening quote, the closing one included (to the line's end when open).
fn quoted(chars: &[char], quote: char) -> usize {
    let mut i = 1;
    while i < chars.len() {
        match chars[i] {
            '\\' => i += 2,
            c if c == quote => return i + 1,
            _ => i += 1,
        }
    }
    chars.len()
}
