//! Keeps the values of stripped variables out of everything the journal writes.
use serde_json::Value;

/// A value shorter than this is not hunted through the text: it would match ordinary words.
const SHORTEST_SECRET: usize = 8;

/// The names and values of the variables the sandbox strips from a child's environment.
#[derive(Debug, Clone, Default)]
pub struct Redactor {
    secrets: Vec<(String, String)>,
}

impl Redactor {
    pub fn none() -> Redactor {
        Redactor::default()
    }

    /// `secrets`: (variable name, its value). Longest values first, so a value containing another is replaced whole.
    pub fn new(secrets: Vec<(String, String)>) -> Redactor {
        let mut secrets: Vec<_> = secrets.into_iter().filter(|(_, v)| v.len() >= SHORTEST_SECRET).collect();
        secrets.sort_by_key(|(_, value)| std::cmp::Reverse(value.len()));
        Redactor { secrets }
    }

    /// `data` with every occurrence of a secret's value, in any string or key at any depth, replaced by its name.
    pub fn clean(&self, data: Value) -> Value {
        if self.secrets.is_empty() {
            return data;
        }
        match data {
            Value::String(s) => Value::String(self.clean_text(s)),
            Value::Array(items) => Value::Array(items.into_iter().map(|v| self.clean(v)).collect()),
            Value::Object(map) => Value::Object(map.into_iter().map(|(k, v)| (self.clean_text(k), self.clean(v))).collect()),
            other => other,
        }
    }

    fn clean_text(&self, mut text: String) -> String {
        for (name, value) in &self.secrets {
            if text.contains(value.as_str()) {
                text = text.replace(value.as_str(), &format!("[redacted:{name}]"));
            }
        }
        text
    }
}
