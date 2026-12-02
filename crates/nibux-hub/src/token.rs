//! The person's hub token: `nbxu_` and hexadecimal digits. It goes in an `Authorization` header and in the token file,
//! nowhere else: printed, logged or put in an error it is `nbxu_…` and its last 4 characters.
use std::fmt;

const PREFIX: &str = "nbxu_";

/// The longest token taken (the contract's is 53 characters).
const LONGEST: usize = 256;

#[derive(Clone, PartialEq, Eq)]
pub struct Token(String);

impl Token {
    /// A token as the hub gives it: `nbxu_` then letters and digits only (nothing that could end a header line).
    pub fn parse(text: &str) -> Result<Token, String> {
        let rest = text.strip_prefix(PREFIX).ok_or_else(|| format!("the hub's token does not start with {PREFIX}"))?;
        if rest.is_empty() || text.len() > LONGEST || !rest.chars().all(|c| c.is_ascii_alphanumeric()) {
            return Err(format!("the hub's token is not {PREFIX} followed by letters and digits"));
        }
        Ok(Token(text.to_string()))
    }

    /// The token itself: for the `Authorization` header and the token file only.
    pub fn secret(&self) -> &str {
        &self.0
    }

    /// `nbxu_…` and the last 4 characters.
    pub fn shown(&self) -> String {
        hidden(&self.0)
    }
}

fn hidden(token: &str) -> String {
    let last: String = token.chars().rev().take(4).collect::<Vec<_>>().into_iter().rev().collect();
    format!("{PREFIX}…{last}")
}

impl fmt::Debug for Token {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Token({})", self.shown())
    }
}

impl fmt::Display for Token {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.shown())
    }
}

/// `text` with every run shaped as a token (`nbxu_` and letters or digits) said as `nbxu_…` and its last 4: what the
/// hub says back is shown only through this.
pub fn scrub(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find(PREFIX) {
        out.push_str(&rest[..at]);
        let after = &rest[at + PREFIX.len()..];
        let length = after.find(|c: char| !c.is_ascii_alphanumeric()).unwrap_or(after.len());
        if length == 0 {
            out.push_str(PREFIX);
        } else {
            out.push_str(&hidden(&rest[at..at + PREFIX.len() + length]));
        }
        rest = &after[length..];
    }
    out.push_str(rest);
    out
}
