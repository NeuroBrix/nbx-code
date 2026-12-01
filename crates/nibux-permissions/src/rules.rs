//! Fine rules: per tool and pattern, read from the user's and the project's files (design page §15). Data only —
//! `decide` reads them; the loop never branches on them.
use crate::Verdict;
use serde_json::{json, Value};

/// What a rule's pattern is matched against, as the tools brick states it for each tool.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Subject<'a> {
    /// A command line a shell will run: an allow rule never matches one that chains or substitutes.
    Command(&'a str),
    /// A path in the project.
    Path(&'a str),
    /// A name (a subagent's, design page §30): matched whole by the pattern; it is neither a command line nor a path.
    Name(&'a str),
    /// The tool has no subject: only the pattern `*` matches it.
    None,
}

/// The kind of a tool's subject, beside the name of the argument that holds it (the tools brick's data).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SubjectKind {
    Command,
    Path,
    Name,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rule {
    pub tool: String,
    pub pattern: String,
    pub verdict: Verdict,
    /// The file it was read from and its index there, for the decision's words.
    pub source: String,
    pub index: usize,
}

impl Rule {
    pub(crate) fn words(&self) -> String {
        format!("rule {} of {}: {} {:?} {}", self.index, self.source, self.tool, self.pattern, verdict_name(self.verdict))
    }

    /// Whether this rule speaks for a call of `tool` on `subject`.
    pub(crate) fn matches(&self, tool: &str, subject: Subject) -> bool {
        if self.tool != tool {
            return false;
        }
        match subject {
            Subject::None => self.pattern == "*",
            Subject::Path(path) => glob(&self.pattern, path.strip_prefix("./").unwrap_or(path)),
            Subject::Name(name) => glob(&self.pattern, name),
            Subject::Command(line) if self.verdict == Verdict::Allow => !chains(line) && glob(&self.pattern, line.trim()),
            Subject::Command(line) => glob(&self.pattern, line.trim()) || parts(line).any(|part| glob(&self.pattern, part)),
        }
    }
}

/// Every rule in force, in the order read (the user's file, then the project's).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Rules(pub Vec<Rule>);

impl Rules {
    pub fn none() -> Rules {
        Rules(Vec::new())
    }

    /// The rules of one file's text; a file not of the shape `{"rules": [{"tool", "pattern", "verdict"}, ...]}` is
    /// refused by name: its source, the rule's index, what is wrong.
    pub fn parse(text: &str, source: &str) -> Result<Rules, String> {
        let doc: Value = serde_json::from_str(text).map_err(|e| format!("{source}: not JSON ({e})"))?;
        let list = doc.get("rules").and_then(Value::as_array)
            .ok_or_else(|| format!("{source}: no list `rules` (the shape is {{\"rules\": [{{\"tool\", \"pattern\", \"verdict\"}}]}})"))?;
        list.iter().enumerate().map(|(index, rule)| one_rule(rule, source, index)).collect::<Result<Vec<_>, _>>().map(Rules)
    }

    /// These rules followed by `other`'s.
    pub fn then(mut self, other: Rules) -> Rules {
        self.0.extend(other.0);
        self
    }

    /// The rules as the session's first event records them.
    pub fn to_json(&self) -> Value {
        Value::Array(self.0.iter().map(|r| json!({"tool": r.tool, "pattern": r.pattern, "verdict": verdict_name(r.verdict),
                                                  "source": r.source, "index": r.index})).collect())
    }

    /// The rules a journal recorded (absent in a journal written before rules existed: none).
    pub fn from_json(recorded: &Value) -> Result<Rules, String> {
        let Some(list) = recorded.as_array() else { return Ok(Rules::none()) };
        list.iter().map(|r| {
            let source = r.get("source").and_then(Value::as_str).unwrap_or("the journal").to_string();
            let index = r.get("index").and_then(Value::as_u64).unwrap_or(0) as usize;
            one_rule(r, &source, index)
        }).collect::<Result<Vec<_>, _>>().map(Rules)
    }
}

fn one_rule(rule: &Value, source: &str, index: usize) -> Result<Rule, String> {
    let field = |key: &str| rule.get(key).and_then(Value::as_str)
        .ok_or_else(|| format!("{source}: rule {index} has no string `{key}`"));
    let verdict = match field("verdict")? {
        "allow" => Verdict::Allow,
        "ask" => Verdict::Ask,
        "deny" => Verdict::Deny,
        other => return Err(format!("{source}: rule {index}: no verdict {other:?}; the verdicts are: allow, ask, deny")),
    };
    Ok(Rule { tool: field("tool")?.to_string(), pattern: field("pattern")?.to_string(), verdict, source: source.to_string(), index })
}

pub(crate) fn verdict_name(verdict: Verdict) -> &'static str {
    match verdict {
        Verdict::Allow => "allow",
        Verdict::Ask => "ask",
        Verdict::Deny => "deny",
    }
}

/// How restrictive a verdict is: the most restrictive matching rule wins.
pub(crate) fn weight(verdict: Verdict) -> u8 {
    match verdict {
        Verdict::Allow => 0,
        Verdict::Ask => 1,
        Verdict::Deny => 2,
    }
}

/// What makes one command line run more than one command, or run one taken from elsewhere.
const CHAINING: [&str; 9] = [";", "&&", "||", "|", "`", "$(", "\n", ">", "<"];

fn chains(line: &str) -> bool {
    CHAINING.iter().any(|mark| line.contains(mark))
}

/// The commands of a chained line, each trimmed (a deny rule is matched on each).
fn parts(line: &str) -> impl Iterator<Item = &str> {
    line.split([';', '|', '&', '\n', '`', '(', ')']).map(str::trim).filter(|p| !p.is_empty())
}

/// `*` matches any run of characters, everything else is literal; the whole text must match.
pub fn glob(pattern: &str, text: &str) -> bool {
    let pieces: Vec<&str> = pattern.split('*').collect();
    if pieces.len() == 1 {
        return pattern == text;
    }
    let (first, last) = (pieces[0], pieces[pieces.len() - 1]);
    if !text.starts_with(first) || !text[first.len()..].ends_with(last) || text.len() < first.len() + last.len() {
        return false;
    }
    let mut rest = &text[first.len()..text.len() - last.len()];
    for piece in &pieces[1..pieces.len() - 1] {
        match rest.find(piece) {
            Some(at) => rest = &rest[at + piece.len()..],
            None => return false,
        }
    }
    true
}
