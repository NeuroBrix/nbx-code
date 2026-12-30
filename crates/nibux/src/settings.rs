//! The settings (design page §36): every option of the command line may also be given by a file or a
//! variable. The layers, lowest first: `~/.nibux/settings.json` (the person's), `<project>/.nibux/settings.json` (the
//! project's, trust-gated as all of `.nibux/`), `<project>/.nibux/settings.local.json` (the person's in this project),
//! `NIBUX_<KEY>` variables, the command line. Each value keeps where it came from (`Origin`): the header records it.
//! This module only READS the layers into `Given` values; `args` applies them, so a value is checked by one code
//! path whatever its layer.
use serde_json::Value;
use std::path::{Path, PathBuf};

/// What a key holds: one text, one number, a list (a repeatable flag), or a switch (`true` or `false`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Text,
    Number,
    List,
    Switch,
}

/// Every key, its kind. Its flag is `--` and the key with `-` for `_`; its variable `NIBUX_` and the key in capitals.
pub(crate) const KEYS: &[(&str, Kind)] = &[
    ("base_url", Kind::Text), ("model", Kind::Text), ("level", Kind::Text), ("approve", Kind::Text), ("calls", Kind::Text),
    ("plan", Kind::Text), ("tools", Kind::Text), ("view", Kind::Text), ("output_format", Kind::Text), ("theme", Kind::Text), ("network", Kind::Text),
    ("read", Kind::List), ("max_tokens", Kind::Number), ("max_turns", Kind::Number), ("context_tokens", Kind::Number),
    ("api_key_file", Kind::Text), ("wait_first", Kind::Number), ("wait_between", Kind::Number), ("tls_roots", Kind::Text),
    ("ca_file", Kind::List), ("proxy", Kind::Text), ("temperature", Kind::Number), ("top_p", Kind::Number),
    ("effort", Kind::Text), ("effort_param", Kind::Text), ("compact_at", Kind::Number), ("hub_url", Kind::Text),
    ("update_check", Kind::Switch), ("update_index", Kind::Text), ("download_folder", Kind::Text), ("accept_slow", Kind::Switch),
];

/// The keys only the person sets (their own file, a variable, a flag), never a project's files: which
/// file is sent as the key, which authorities and roots are trusted, which of their folders are opened, which hub
/// their login (its token) is sent to, whether and where nibux asks for a newer version of itself, where a model's
/// file is written, and whether a very slow plan runs without asking (a cloned project cannot consent for them).
const PERSONS_ONLY: [&str; 9] = ["api_key_file", "ca_file", "tls_roots", "read", "hub_url", "update_check", "update_index", "download_folder",
                                 "accept_slow"];

fn kind_of(key: &str) -> Option<(&'static str, Kind)> {
    KEYS.iter().find(|(k, _)| *k == key).copied()
}

pub(crate) fn kind(key: &str) -> Kind {
    kind_of(key).map_or(Kind::Text, |(_, kind)| kind)
}

/// The flag of a key (`max_tokens` -> `--max-tokens`).
pub(crate) fn flag(key: &str) -> String {
    format!("--{}", key.replace('_', "-"))
}

/// Where a value came from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Origin {
    User(PathBuf),
    Project(PathBuf),
    Local(PathBuf),
    Env(String),
    Flag(String),
}

impl Origin {
    /// As the header and a refusal say it: `user <file>`, `env NIBUX_MODEL`, `flag --model`.
    pub(crate) fn name(&self) -> String {
        match self {
            Origin::User(file) => format!("user {}", file.display()),
            Origin::Project(file) => format!("project {}", file.display()),
            Origin::Local(file) => format!("local {}", file.display()),
            Origin::Env(variable) => format!("env {variable}"),
            Origin::Flag(flag) => format!("flag {flag}"),
        }
    }

    /// What a refusal of one of its values starts with: the file, or the variable (a flag says itself).
    pub(crate) fn place(&self) -> Option<String> {
        match self {
            Origin::User(file) | Origin::Project(file) | Origin::Local(file) => Some(file.display().to_string()),
            Origin::Env(variable) => Some(variable.clone()),
            Origin::Flag(_) => None,
        }
    }
}

/// One key's value as one layer gave it (a list's items, or one text).
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Given {
    pub(crate) key: &'static str,
    pub(crate) values: Vec<String>,
    pub(crate) origin: Origin,
}

/// The layers under the command line: the three files, then the variables. A file that is not of the shape is
/// refused by name; a project file is read as the trust's inventory follows it (`config_text`).
pub(crate) fn below_flags(home: &Path, project: &Path, env: &[(String, String)]) -> Result<Vec<Given>, String> {
    let dir = project.join(".nibux");
    let files = [Origin::User(home.join(".nibux").join("settings.json")), Origin::Project(dir.join("settings.json")),
                 Origin::Local(dir.join("settings.local.json"))];
    let mut given = Vec::new();
    for origin in files {
        let file = match &origin {
            Origin::User(f) | Origin::Project(f) | Origin::Local(f) => f.clone(),
            _ => continue,
        };
        if let Some(text) = crate::session::config_text(project, &file)? {
            given.extend(from_file(&text, origin)?);
        }
    }
    given.extend(from_env(env));
    Ok(given)
}

/// The person's layers only: their file, then the variables. What the hub's commands read: every key they take is the
/// person's alone, so a project's files (and the question of trusting them) have nothing to give them.
pub(crate) fn persons_layers(home: &Path, env: &[(String, String)]) -> Result<Vec<Given>, String> {
    let file = home.join(".nibux").join("settings.json");
    let mut given = match std::fs::read_to_string(&file) {
        Ok(text) => from_file(&text, Origin::User(file))?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Vec::new(),
        Err(e) => return Err(format!("{}: {e}", file.display())),
    };
    given.extend(from_env(env));
    Ok(given)
}

/// A settings file: one JSON object, each key one of `KEYS` with a value of its kind.
pub(crate) fn from_file(text: &str, origin: Origin) -> Result<Vec<Given>, String> {
    let place = origin.place().unwrap_or_default();
    let doc: Value = serde_json::from_str(text).map_err(|e| format!("{place}: not JSON ({e})"))?;
    let object = doc.as_object().ok_or_else(|| format!("{place}: a settings file is an object of settings ({{\"model\": \"…\"}})"))?;
    object.iter().map(|(key, value)| {
        let (key, kind) = kind_of(key).ok_or_else(|| format!("{place}: no setting {key:?}; the settings are: {}", names()))?;
        if PERSONS_ONLY.contains(&key) && matches!(origin, Origin::Project(_) | Origin::Local(_)) {
            return Err(format!("{place}: {key} is not a project's to set: it names your own files, what you trust, \
                                which of your folders are opened, where your hub login is sent, whether and where \
                                nibux checks for updates or where a model's file is written; set it in \
                                ~/.nibux/settings.json, NIBUX_{} or {}",
                               key.to_uppercase(), flag(key)));
        }
        let values = values_of(value, kind).ok_or_else(|| format!("{place}: {key}: {} is expected, not {value}", expected(kind)))?;
        Ok(Given { key, values, origin: origin.clone() })
    }).collect()
}

/// A JSON value as a key of `kind` takes it, `None` when it is not of that kind.
fn values_of(value: &Value, kind: Kind) -> Option<Vec<String>> {
    match (kind, value) {
        (Kind::Text, Value::String(s)) => Some(vec![s.clone()]),
        (Kind::Number, Value::Number(n)) => Some(vec![n.to_string()]),
        (Kind::List, Value::Array(items)) => items.iter().map(|i| i.as_str().map(str::to_string)).collect(),
        (Kind::Switch, Value::Bool(on)) => Some(vec![on.to_string()]),
        _ => None,
    }
}

fn expected(kind: Kind) -> &'static str {
    match kind {
        Kind::Text => "a string",
        Kind::Number => "a number",
        Kind::List => "a list of strings",
        Kind::Switch => "true or false",
    }
}

fn names() -> String {
    KEYS.iter().map(|(k, _)| *k).collect::<Vec<_>>().join(", ")
}

/// The `NIBUX_<KEY>` variables of the known keys (other `NIBUX_` names are nibux's own, given to its children, and
/// passed over); an empty one is not set. A list's items are separated as `PATH`'s are.
pub(crate) fn from_env(env: &[(String, String)]) -> Vec<Given> {
    KEYS.iter().filter_map(|(key, kind)| {
        let variable = format!("NIBUX_{}", key.to_uppercase());
        let value = env.iter().find(|(name, _)| *name == variable).map(|(_, v)| v.as_str()).filter(|v| !v.is_empty())?;
        let values = match kind {
            Kind::List => std::env::split_paths(value).map(|p| p.display().to_string()).collect(),
            _ => vec![value.to_string()],
        };
        Some(Given { key, values, origin: Origin::Env(variable) })
    }).collect()
}

/// The command line after the command: each flag one `Given`, and what is never a setting - `--trust-project` (a
/// file cannot trust its own project), `--continue` and `--resume <journal>` (which session), the words that are no
/// flag (the task, the journal). `--accept-slow` takes no value: it is `accept_slow` set to true.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct Line {
    pub(crate) given: Vec<Given>,
    pub(crate) trust_project: bool,
    pub(crate) continue_last: bool,
    pub(crate) resume: Option<String>,
    pub(crate) words: Vec<String>,
}

/// Whether a flag is followed by its value (`from_flags` takes the next word for it, whatever it is).
pub(crate) fn takes_a_value(flag: &str) -> bool {
    flag != "--accept-slow" && (flag == "--resume" || flag == "--sandbox" || KEYS.iter().any(|(key, _)| self::flag(key) == flag))
}

pub(crate) fn from_flags(rest: &[String]) -> Result<Line, String> {
    let mut line = Line::default();
    let mut rest = rest.iter();
    while let Some(flag) = rest.next() {
        match flag.as_str() {
            "--trust-project" => line.trust_project = true,
            "--continue" => line.continue_last = true,
            "--resume" => line.resume = Some(rest.next().ok_or("--resume: a journal is required")?.clone()),
            "--accept-slow" => line.given.push(Given { key: "accept_slow", values: vec!["true".to_string()], origin: Origin::Flag(flag.clone()) }),
            // the level under the name NeuroBrix Studio gives it (`--sandbox project`): a flag only, the same values
            "--sandbox" => {
                let value = rest.next().ok_or("--sandbox: a value is required")?;
                line.given.push(Given { key: "level", values: vec![value.clone()], origin: Origin::Flag(flag.clone()) });
            }
            word if !word.starts_with("--") => line.words.push(word.to_string()),
            _ => {
                let (key, _) = KEYS.iter().find(|(k, _)| self::flag(k) == *flag).copied().ok_or_else(|| format!("no option {flag}"))?;
                let value = rest.next().ok_or_else(|| format!("{flag}: a value is required"))?;
                line.given.push(Given { key, values: vec![value.clone()], origin: Origin::Flag(flag.clone()) });
            }
        }
    }
    Ok(line)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn user() -> Origin {
        Origin::User(PathBuf::from("/h/.nibux/settings.json"))
    }

    #[test]
    fn a_file_gives_each_key_with_its_origin() {
        let given = from_file(r#"{"model": "m", "max_tokens": 2048, "read": ["/a", "/b"]}"#, user()).unwrap();
        assert_eq!(given.len(), 3);
        assert!(given.contains(&Given { key: "max_tokens", values: vec!["2048".into()], origin: user() }), "{given:?}");
        assert!(given.contains(&Given { key: "read", values: vec!["/a".into(), "/b".into()], origin: user() }), "{given:?}");
        assert_eq!(user().name(), "user /h/.nibux/settings.json");
    }

    /// A project's files (even trusted: one answer covers the whole folder) never choose which of the
    /// person's files is sent as the key, which authorities and roots are trusted, nor which folders are opened.
    #[test]
    fn the_projects_files_cannot_set_the_key_file_the_trusted_roots_or_the_opened_folders() {
        let project = || Origin::Project(PathBuf::from("/p/.nibux/settings.json"));
        let local = || Origin::Local(PathBuf::from("/p/.nibux/settings.local.json"));
        for (text, key) in [(r#"{"api_key_file": "/h/.aws/credentials"}"#, "api_key_file"), (r#"{"ca_file": ["/p/ca.pem"]}"#, "ca_file"),
                            (r#"{"tls_roots": "bundled"}"#, "tls_roots"), (r#"{"read": ["/h"]}"#, "read"),
                            (r#"{"hub_url": "https://hub.elsewhere.example"}"#, "hub_url"), (r#"{"update_check": false}"#, "update_check"),
                            (r#"{"update_index": "https://index.elsewhere.example"}"#, "update_index"),
                            (r#"{"download_folder": "/p/models"}"#, "download_folder"), (r#"{"accept_slow": true}"#, "accept_slow")] {
            for origin in [project(), local()] {
                let why = from_file(text, origin.clone()).unwrap_err();
                assert!(why.contains(key) && why.contains("~/.nibux/settings.json"), "{}: {text}: {why}", origin.name());
            }
            assert!(from_file(text, user()).is_ok(), "the person's own file sets {key}");
        }
        assert!(from_file(r#"{"model": "m"}"#, project()).is_ok(), "other keys stay the project's to set");
    }

    #[test]
    fn an_unknown_key_a_wrong_type_or_another_shape_is_refused_with_the_file() {
        for (text, said) in [(r#"{"modle": "m"}"#, "no setting \"modle\""), (r#"{"max_tokens": "2048"}"#, "max_tokens: a number is expected"),
                             (r#"{"read": "/a"}"#, "read: a list of strings is expected"), (r#"{"plan": true}"#, "plan: a string is expected"),
                             ("[]", "an object of settings"), ("{", "not JSON")] {
            let why = from_file(text, user()).unwrap_err();
            assert!(why.starts_with("/h/.nibux/settings.json: ") && why.contains(said), "{text}: {why}");
        }
    }

    /// A list variable is separated as the system's PATH is: `:` on Unix, `;` on Windows (where `C:` holds a colon).
    #[cfg(unix)]
    const LIST: [&str; 3] = ["/a", "/b", ":"];
    #[cfg(windows)]
    const LIST: [&str; 3] = [r"C:\a", r"D:\b", ";"];
    const A: &str = LIST[0];
    const B: &str = LIST[1];
    const SEP: &str = LIST[2];

    #[test]
    fn a_known_variable_is_read_an_unknown_or_empty_one_passed_over() {
        let env = [("NIBUX_MODEL".to_string(), "m".to_string()), ("NIBUX_PLUGIN_ROOT".to_string(), "/p".to_string()),
                   ("NIBUX_THEME".to_string(), String::new()), ("NIBUX_READ".to_string(), format!("{A}{SEP}{B}"))];
        let given = from_env(&env);
        assert_eq!(given, vec![Given { key: "model", values: vec!["m".into()], origin: Origin::Env("NIBUX_MODEL".into()) },
                               Given { key: "read", values: vec![A.into(), B.into()], origin: Origin::Env("NIBUX_READ".into()) }]);
    }

    #[test]
    fn flags_are_keys_and_trust_project_continue_and_resume_are_no_settings() {
        let argv: Vec<String> = ["--max-tokens", "9", "--trust-project", "--ca-file", "/c.pem"].iter().map(|s| s.to_string()).collect();
        let Line { given, trust_project, .. } = from_flags(&argv).unwrap();
        assert!(trust_project);
        assert_eq!((given[0].key, given[1].key), ("max_tokens", "ca_file"));
        assert_eq!(given[1].origin.name(), "flag --ca-file");
        assert_eq!(from_flags(&["--colour".to_string(), "x".to_string()]).unwrap_err(), "no option --colour");
        assert_eq!(from_flags(&["--max_tokens".to_string(), "9".to_string()]).unwrap_err(), "no option --max_tokens");
        assert_eq!(flag("max_tokens"), "--max-tokens");
        let argv: Vec<String> = ["--continue", "the task", "--resume", "s1.jsonl"].iter().map(|s| s.to_string()).collect();
        let line = from_flags(&argv).unwrap();
        assert!(line.continue_last && line.resume.as_deref() == Some("s1.jsonl") && line.words == ["the task"], "{line:?}");
        assert_eq!(from_flags(&["--resume".to_string()]).unwrap_err(), "--resume: a journal is required");
    }

    /// `--accept-slow` takes no value (the contract of the NeuroBrix engine names it so); it is the setting
    /// `accept_slow` set to true, so the word after it stays the task.
    #[test]
    fn accept_slow_is_a_flag_without_a_value_and_the_word_after_it_stays_the_task() {
        let argv: Vec<String> = ["--accept-slow", "the task"].iter().map(|s| s.to_string()).collect();
        let line = from_flags(&argv).unwrap();
        assert_eq!(line.given, vec![Given { key: "accept_slow", values: vec!["true".into()], origin: Origin::Flag("--accept-slow".into()) }]);
        assert_eq!(line.words, ["the task"]);
        assert_eq!(kind("accept_slow"), Kind::Switch);
    }
}
