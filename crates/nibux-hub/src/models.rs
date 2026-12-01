//! The agent-capable models as the person reads them: one line per record, with what the record gives (its fields
//! read under the names a hub may use; one absent is left out, an unknown one passed over).
use serde_json::Value;

/// Each column: what it is called on the line, and the record's keys it may come from (the first present wins).
const COLUMNS: [(&str, &[&str]); 8] = [
    ("family", &["family"]),
    ("parameters", &["parameters", "parameter_count", "params"]),
    ("size", &["container_size", "size", "size_bytes"]),
    ("context", &["declared_context", "context", "context_length"]),
    ("tools", &["tool_dialect", "dialect"]),
    ("vision", &["vision"]),
    ("licence", &["licence", "license"]),
    ("version", &["container_version", "version"]),
];

/// The record's name: its hub slug, else its id or name.
fn name(record: &Value) -> String {
    ["slug", "hub_slug", "id", "name"].iter().find_map(|k| text(&record[k])).unwrap_or_else(|| "(unnamed)".to_string())
}

/// A field as words: a text as it is, a number of bytes as GB or a count as B (billions) when the column says so, a
/// yes/no as yes or no.
fn text(v: &Value) -> Option<String> {
    match v {
        Value::String(s) if !s.is_empty() => Some(crate::plain(s)),
        Value::Number(n) => Some(n.to_string()),
        Value::Bool(b) => Some(if *b { "yes" } else { "no" }.to_string()),
        _ => None,
    }
}

fn shown(column: &str, v: &Value) -> Option<String> {
    match (column, v.as_f64()) {
        ("size", Some(bytes)) if bytes >= 1e9 => Some(format!("{:.1} GB", bytes / 1e9)),
        ("parameters", Some(count)) if count >= 1e9 => Some(format!("{:.1}B", count / 1e9)),
        _ => text(v),
    }
}

/// One line: the name, then `column value` for each field present.
pub fn line(record: &Value) -> String {
    let fields: Vec<String> = COLUMNS.iter().filter_map(|(column, keys)| {
        keys.iter().find_map(|k| shown(column, &record[k])).map(|value| format!("{column} {value}"))
    }).collect();
    if fields.is_empty() { name(record) } else { format!("{}  {}", name(record), fields.join(", ")) }
}
