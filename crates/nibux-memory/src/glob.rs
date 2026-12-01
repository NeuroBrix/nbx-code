//! Globs over a project-relative path (`/` separated): `*` any characters but `/`, `**` any characters (a `**/` also
//! matches no folder at all), `?` one character but `/`, `{a,b}` alternatives. A pattern without a `/` matches a file
//! name at any depth (`*.toml`), as a `.gitignore` line does.

/// Whether `path` matches `pattern`.
pub fn matches(pattern: &str, path: &str) -> bool {
    alternatives(pattern).iter().any(|p| {
        if p.contains('/') {
            here(p.as_bytes(), path.as_bytes())
        } else {
            here(p.as_bytes(), path.rsplit('/').next().unwrap_or(path).as_bytes())
        }
    })
}

/// The pattern with each `{a,b}` group expanded (groups may follow one another; they are not nested).
fn alternatives(pattern: &str) -> Vec<String> {
    let (Some(open), Some(close)) = (pattern.find('{'), pattern.find('}')) else { return vec![pattern.to_string()] };
    if close < open {
        return vec![pattern.to_string()];
    }
    let (head, choices, tail) = (&pattern[..open], &pattern[open + 1..close], &pattern[close + 1..]);
    choices.split(',').flat_map(|c| alternatives(&format!("{head}{c}{tail}"))).collect()
}

/// Whether the whole of `path` matches the whole of `pattern`.
fn here(pattern: &[u8], path: &[u8]) -> bool {
    match pattern {
        [] => path.is_empty(),
        [b'*', b'*', b'/', rest @ ..] => {
            here(rest, path) || (0..path.len()).any(|i| path[i] == b'/' && here(rest, &path[i + 1..]))
        }
        [b'*', b'*', rest @ ..] => (0..=path.len()).any(|i| here(rest, &path[i..])),
        [b'*', rest @ ..] => (0..=path.len()).take_while(|&i| i == 0 || path[i - 1] != b'/').any(|i| here(rest, &path[i..])),
        [b'?', rest @ ..] => !path.is_empty() && path[0] != b'/' && here(rest, &path[1..]),
        [c, rest @ ..] => path.first() == Some(c) && here(rest, &path[1..]),
    }
}
