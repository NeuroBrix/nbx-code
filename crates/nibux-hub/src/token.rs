//! The person's hub token. (Not built yet: nothing is checked, nothing hidden.)
use std::fmt;

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Token(String);

impl Token {
    pub fn parse(text: &str) -> Result<Token, String> {
        Ok(Token(text.to_string()))
    }

    pub fn secret(&self) -> &str {
        &self.0
    }

    pub fn shown(&self) -> String {
        self.0.clone()
    }
}

impl fmt::Display for Token {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

pub fn scrub(text: &str) -> String {
    text.to_string()
}
