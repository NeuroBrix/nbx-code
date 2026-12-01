//! The frontmatter: our own reader of the small YAML subset these files use (rule 4: no YAML crate).
//! A `---` line, then `key: value` lines (a plain or quoted string, an inline list `[a, b]`, or `key:` followed by
//! `- item` lines), then a `---` line. Anything else is refused with its file and line: never half-read.
use serde_json::Value;
use std::collections::BTreeMap;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Front {
    /// Each key's value: a JSON string, or a JSON array of strings.
    pub fields: BTreeMap<String, Value>,
    pub body: String,
}

impl Front {
    /// A field as one string (a list is joined with `, `).
    pub fn text(&self, key: &str) -> Option<String> {
        match self.fields.get(key)? {
            Value::String(s) => Some(s.clone()),
            Value::Array(items) => Some(items.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(", ")),
            _ => None,
        }
    }

    /// A field as a list: a list as it is, a string split at its commas (`tools: read, search`).
    pub fn list(&self, key: &str) -> Vec<String> {
        match self.fields.get(key) {
            Some(Value::Array(items)) => items.iter().filter_map(Value::as_str).map(str::to_string).collect(),
            Some(Value::String(s)) => split_top(s).into_iter().map(|t| unquote(&t)).collect(),
            _ => Vec::new(),
        }
    }
}

/// Read `text`'s frontmatter; `source` names the file in a refusal.
pub fn parse(text: &str, source: &str) -> Result<Front, String> {
    let Some(rest) = text.strip_prefix("---\n").or_else(|| text.strip_prefix("---\r\n")) else {
        return Ok(Front { fields: BTreeMap::new(), body: text.to_string() });
    };
    let mut fields = BTreeMap::new();
    let mut open_list: Option<String> = None;
    let mut offset = 0;
    for (i, line) in rest.split_inclusive('\n').enumerate() {
        offset += line.len();
        let at = format!("{source}:{}", i + 2);
        let line = line.trim_end_matches(['\n', '\r']);
        if line == "---" {
            return Ok(Front { fields, body: rest[offset..].to_string() });
        }
        read_line(line, &at, &mut fields, &mut open_list)?;
    }
    Err(format!("{source}: the frontmatter is not closed (no `---` line after it)"))
}

/// One line of the frontmatter, into `fields`; `open_list` is the key whose `- item` lines are being read.
fn read_line(line: &str, at: &str, fields: &mut BTreeMap<String, Value>, open_list: &mut Option<String>) -> Result<(), String> {
    let trimmed = line.trim();
    if trimmed.is_empty() || trimmed.starts_with('#') {
        return Ok(());
    }
    if let Some(item) = trimmed.strip_prefix("- ") {
        let key = open_list.as_ref().ok_or_else(|| format!("{at}: a list item without its key"))?;
        if let Some(Value::Array(items)) = fields.get_mut(key) {
            items.push(Value::String(unquote(item.trim())));
        }
        return Ok(());
    }
    if line.starts_with([' ', '\t']) {
        return Err(format!("{at}: an indented line that is not a `- item` (nested maps are not read): {trimmed:?}"));
    }
    let (key, value) = line.split_once(':').ok_or_else(|| format!("{at}: not a `key: value` line: {trimmed:?}"))?;
    let key = key.trim();
    if key.is_empty() || !key.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
        return Err(format!("{at}: {key:?} is not a key"));
    }
    *open_list = None;
    let value = value.trim();
    if value == "|" || value == ">" || value.starts_with("|-") || value.starts_with(">-") {
        return Err(format!("{at}: block scalars (`|`, `>`) are not read: write {key} on one line"));
    }
    let parsed = if value.is_empty() {
        *open_list = Some(key.to_string());
        Value::Array(Vec::new())
    } else if let Some(inner) = value.strip_prefix('[').and_then(|v| v.strip_suffix(']')) {
        Value::Array(split_top(inner).into_iter().map(|t| Value::String(unquote(&t))).collect())
    } else {
        Value::String(unquote(value))
    };
    fields.insert(key.to_string(), parsed);
    Ok(())
}

/// The parts of a list's text between its commas — not a comma inside `{...}` (a glob's alternatives) or quotes.
fn split_top(text: &str) -> Vec<String> {
    let (mut parts, mut part, mut depth, mut quote) = (Vec::new(), String::new(), 0usize, None);
    for ch in text.chars() {
        match (quote, ch) {
            (Some(q), _) if ch == q => quote = None,
            (None, '"' | '\'') => quote = Some(ch),
            (None, '{') => depth += 1,
            (None, '}') => depth = depth.saturating_sub(1),
            (None, ',') if depth == 0 => {
                parts.push(std::mem::take(&mut part));
                continue;
            }
            _ => {}
        }
        part.push(ch);
    }
    parts.push(part);
    parts.into_iter().map(|p| p.trim().to_string()).filter(|p| !p.is_empty()).collect()
}

/// A value without its quotes (`"..."` or `'...'`).
fn unquote(value: &str) -> String {
    for q in ['"', '\''] {
        if value.len() >= 2 && value.starts_with(q) && value.ends_with(q) {
            return value[1..value.len() - 1].to_string();
        }
    }
    value.to_string()
}
