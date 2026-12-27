//! A command as the person reads it before nibux runs it outside the sandbox (`engine setup`, `models get`'s import):
//! the program and each argument exactly, one quoted only when it has to be, so the line says unambiguously what runs
//! and can be typed again. Unix: the POSIX shell's quoting (`'two words'`; `$'…'` with escapes for a control or an
//! invisible character, never printed raw). Windows: the C runtime's (`"two words"`, backslashes before a quote
//! doubled), a control or an invisible character written as an escape.
use std::path::Path;

/// `program` then `args`, each quoted when needed, separated by one space.
pub(crate) fn shown(program: &Path, args: &[String]) -> String {
    std::iter::once(program.to_string_lossy().into_owned()).chain(args.iter().cloned()).map(|arg| quoted(&arg))
        .collect::<Vec<_>>().join(" ")
}

/// A character never printed as it is: a control character, or one that changes how text reads without being seen.
fn hidden(c: char) -> bool {
    c != '\\' && nibux_trust::safe(c.encode_utf8(&mut [0; 4])) != c.to_string()
}

/// `c` as an escape: `\xNN` below 256, `\uNNNN` above (bash's `$'…'` reads both).
fn escape(c: char) -> String {
    match u32::from(c) {
        n if n < 0x100 => format!("\\x{n:02x}"),
        n => format!("\\u{n:04x}"),
    }
}

#[cfg(not(windows))]
fn quoted(arg: &str) -> String {
    let plain = |c: char| c.is_ascii_alphanumeric() || "_@%+=:,./-".contains(c);
    if !arg.is_empty() && arg.chars().all(plain) {
        return arg.to_string();
    }
    if arg.chars().any(hidden) {
        let inner: String = arg.chars().map(|c| match c {
            '\\' => "\\\\".to_string(),
            '\'' => "\\'".to_string(),
            c if hidden(c) => escape(c),
            c => c.to_string(),
        }).collect();
        return format!("$'{inner}'");
    }
    format!("'{}'", arg.replace('\'', r"'\''"))
}

#[cfg(windows)]
fn quoted(arg: &str) -> String {
    let arg: String = arg.chars().map(|c| if hidden(c) { escape(c) } else { c.to_string() }).collect();
    if !arg.is_empty() && !arg.contains([' ', '\t', '"']) {
        return arg;
    }
    let (mut out, mut slashes) = (String::from("\""), 0);
    for c in arg.chars() {
        if c == '\\' {
            slashes += 1;
            continue;
        }
        out.push_str(&"\\".repeat(if c == '"' { slashes * 2 + 1 } else { slashes }));
        out.push(c);
        slashes = 0;
    }
    out.push_str(&"\\".repeat(slashes * 2));
    out.push('"');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(not(windows))]
    fn line(args: &[&str]) -> String {
        shown(Path::new("/opt/env/bin/neurobrix"), &args.iter().map(|a| a.to_string()).collect::<Vec<_>>())
    }

    #[cfg(not(windows))]
    #[test]
    fn an_argument_is_quoted_only_when_the_shell_would_read_it_otherwise() {
        assert_eq!(line(&["setup", "--branch=pytorch", "-v"]), "/opt/env/bin/neurobrix setup --branch=pytorch -v");
        assert_eq!(line(&["two words", "", "it's", "$HOME", "a*"]), r#"/opt/env/bin/neurobrix 'two words' '' 'it'\''s' '$HOME' 'a*'"#);
        assert_eq!(line(&["x\u{1b}[2J", "a\u{202e}b", "c\\d"]), r"/opt/env/bin/neurobrix $'x\x1b[2J' $'a\u202eb' 'c\d'");
        assert_eq!(shown(Path::new("/my env/neurobrix"), &[]), "'/my env/neurobrix'");
    }

    #[cfg(windows)]
    #[test]
    fn an_argument_is_quoted_only_when_the_c_runtime_would_split_it_otherwise() {
        assert_eq!(shown(Path::new(r"C:\env\neurobrix.exe"), &["setup".into(), "two words".into(), r#"a"b"#.into(), r"d\ e".into(), r"f g\".into()]),
                   r#"C:\env\neurobrix.exe setup "two words" "a\"b" "d\ e" "f g\\""#, "a backslash doubled before the closing quote only");
        assert_eq!(shown(Path::new(r"C:\my env\neurobrix.exe"), &["x\u{1b}".into()]), r#""C:\my env\neurobrix.exe" x\x1b"#);
    }
}
