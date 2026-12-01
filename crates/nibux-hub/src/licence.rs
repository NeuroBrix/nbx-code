//! A model's licence, accepted by the person before nibux fetches the model for them. (Not built yet.)
use std::io::{BufRead, Write};

/// What the person accepted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Accepted {
    pub model: String,
    pub licence: String,
    pub url: String,
}

pub fn accept(_model: &str, _licence: &str, _url: &str, _terminal: bool, _input: &mut dyn BufRead, _output: &mut dyn Write)
              -> Result<Accepted, String> {
    Err("not built yet".to_string())
}
