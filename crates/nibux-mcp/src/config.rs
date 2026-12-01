//! The servers the person declared: `mcp.json`, the user's then the project's (design page §26).
use serde_json::Value;
use std::path::PathBuf;

/// How a server is reached.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Spec {
    /// A long-lived child speaking newline-delimited JSON on its stdin and stdout, confined by the sandbox.
    Stdio { command: String, args: Vec<String>, env: Vec<(String, String)> },
    /// One POST per message to `url` (`http://` or `https://`); `headers` are sent, never recorded.
    Http { url: String, headers: Vec<(String, String)> },
}

/// One declared server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub name: String,
    pub spec: Spec,
    /// The file it was read from.
    pub source: String,
}

/// A project entry that replaced a user entry of the same name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Override {
    pub name: String,
    /// The file whose entry is in force.
    pub by: String,
    /// The file whose entry it replaced.
    pub over: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Config {
    pub servers: Vec<Entry>,
    pub overridden: Vec<Override>,
    /// A plugin's server not used, its composed name already taken: (server, why).
    pub refused: Vec<(String, String)>,
    /// The names that are the person's (their `mcp.json`, their plugins'): a project's server never takes one.
    pub persons: std::collections::BTreeSet<String>,
}

impl Config {
    pub fn none() -> Config {
        Config::default()
    }

    /// The servers of one file's text, or the refusal by name (the file, the server, what is wrong).
    pub fn parse(text: &str, source: &str) -> Result<Vec<Entry>, String> {
        let doc: Value = serde_json::from_str(text).map_err(|e| format!("{source}: not JSON ({e})"))?;
        let servers = doc.get("mcpServers").and_then(Value::as_object).ok_or_else(|| format!(
            "{source}: no object `mcpServers` (the shape is {{\"mcpServers\": {{\"<name>\": {{\"command\", \"args\", \"env\"}} \
             or {{\"url\", \"headers\"}}}}}})"))?;
        servers.iter()
            .map(|(name, entry)| one(name, entry).map(|spec| Entry { name: name.clone(), spec, source: source.to_string() })
                                                 .map_err(|why| format!("{source}: server {name:?}: {why}")))
            .collect()
    }

    /// These servers, then `entries`: an entry of a name already here replaces it, and the replacement is kept.
    pub fn then(mut self, entries: Vec<Entry>) -> Config {
        for entry in entries {
            if let Some(at) = self.servers.iter().position(|e| e.name == entry.name) {
                let old = self.servers.remove(at);
                self.overridden.push(Override { name: entry.name.clone(), by: entry.source.clone(), over: old.source });
            }
            self.servers.push(entry);
        }
        self
    }

    /// The person's own servers (`~/.nibux/mcp.json`): as `then`, each name recorded as the person's.
    pub fn then_persons(mut self, entries: Vec<Entry>) -> Config {
        self.persons.extend(entries.iter().map(|e| e.name.clone()));
        self.then(entries)
    }

    /// A project's servers (its `.nibux/mcp.json`, design page §26). Trusted (§29), as `then`: a server of a name
    /// already here (the person's) replaces it, and the replacement is kept to be said at start. Not trusted, none is
    /// used: each is named as ignored, the person's own of the same name kept.
    pub fn then_project(mut self, entries: Vec<Entry>, trusted: bool) -> Config {
        if trusted {
            return self.then(entries);
        }
        for entry in entries {
            let kept = self.servers.iter().find(|e| e.name == entry.name)
                .map_or(String::new(), |e| format!("; yours of {} is kept", e.source));
            let why = format!("mcp server {} of {} ignored: this project is not trusted{kept}", entry.name, entry.source);
            self.refused.push((entry.name, why));
        }
        self
    }

    /// These servers, then a plugin's (design page §28), each named `<plugin>-<server>`. A composed name already
    /// taken (by a server of an `mcp.json` or of another plugin: `a` + `b-c` and `a-b` + `c` are both `a-b-c`) is
    /// refused by name, the earlier kept: never an override, or the person's rules on `mcp__a-b-c__*` would apply to
    /// another server (review finding M11-2). One exception, the same rule seen from the person (MIN review F2): a
    /// person's plugin (`by_person`) takes its name back from a project's server, which is refused by name.
    pub fn then_plugin(mut self, plugin: &str, by_person: bool, entries: Vec<Entry>) -> Config {
        for mut entry in entries {
            entry.name = format!("{plugin}-{}", entry.name);
            let taken = self.servers.iter().position(|e| e.name == entry.name);
            match taken {
                Some(at) if by_person && !self.persons.contains(&entry.name) => {
                    let project = self.servers.remove(at);
                    let why = format!("mcp server {} of {} not started: the name is yours, the server of {}; a project's \
                                       server never takes the name of one of yours", project.name, project.source, entry.source);
                    self.refused.push((project.name, why));
                    self.persons.insert(entry.name.clone());
                    self.servers.push(entry);
                }
                Some(at) => {
                    let why = format!("mcp server {} of {} not started: the name is already the server of {}; a plugin's \
                                       server never replaces another", entry.name, entry.source, self.servers[at].source);
                    self.refused.push((entry.name, why));
                }
                None => {
                    if by_person {
                        self.persons.insert(entry.name.clone());
                    }
                    self.servers.push(entry);
                }
            }
        }
        self
    }

    /// The files in order (the user's, then the project's); a missing file is no server.
    pub fn load(files: &[PathBuf]) -> Result<Config, String> {
        let mut config = Config::none();
        for file in files {
            match std::fs::read_to_string(file) {
                Ok(text) => config = config.then(Config::parse(&text, &file.display().to_string())?),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(format!("{}: {e}", file.display())),
            }
        }
        Ok(config)
    }
}

/// Whether `name` may name a server or a tool: `[A-Za-z0-9_-]+`, what a function name may hold.
pub(crate) fn fit_name(name: &str) -> bool {
    !name.is_empty() && name.len() <= MOST_NAME && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

/// The longest name of a server or a tool (MIN review F3): the function names of the chat APIs stop at 64.
const MOST_NAME: usize = 64;

/// The characters a name may hold, in words.
pub(crate) const NAME_RULE: &str = "a name holds only A-Z a-z 0-9 _ -, at most 64 of them";

const STDIO_FIELDS: [&str; 3] = ["command", "args", "env"];
const HTTP_FIELDS: [&str; 2] = ["url", "headers"];

/// One entry's spec, or what is wrong with it.
fn one(name: &str, entry: &Value) -> Result<Spec, String> {
    if !fit_name(name) {
        return Err(format!("{NAME_RULE} (it names the tools: mcp__<server>__<tool>)"));
    }
    let fields = entry.as_object().ok_or("not an object")?;
    if let Some(unknown) = fields.keys().find(|k| !STDIO_FIELDS.contains(&k.as_str()) && !HTTP_FIELDS.contains(&k.as_str())) {
        return Err(format!("no field `{unknown}` (the fields are: command, args, env; or url, headers)"));
    }
    let misplaced = |others: &[&str], kind: &str| match others.iter().find(|f| fields.contains_key(**f)) {
        Some(field) => Err(format!("`{field}` belongs to a `{kind}` server")),
        None => Ok(()),
    };
    match (fields.get("command"), fields.get("url")) {
        (Some(_), Some(_)) => Err("both `command` and `url`: a server is one or the other".to_string()),
        (None, None) => Err("neither `command` nor `url`".to_string()),
        (Some(command), None) => {
            misplaced(&HTTP_FIELDS[1..], "url")?;
            let command = command.as_str().ok_or("`command` is not a string")?;
            if command.is_empty() {
                return Err("`command` is empty".to_string());
            }
            let args = match fields.get("args") {
                None => Vec::new(),
                Some(list) => list.as_array().and_then(|l| l.iter().map(|a| a.as_str().map(str::to_string)).collect())
                    .ok_or("`args` is not a list of strings")?,
            };
            Ok(Spec::Stdio { command: command.to_string(), args, env: pairs(fields.get("env"), "env")? })
        }
        (None, Some(url)) => {
            misplaced(&STDIO_FIELDS[1..], "command")?;
            let url = url.as_str().ok_or("`url` is not a string")?;
            Ok(Spec::Http { url: url.to_string(), headers: pairs(fields.get("headers"), "headers")? })
        }
    }
}

/// An optional object of strings, as pairs.
fn pairs(value: Option<&Value>, field: &str) -> Result<Vec<(String, String)>, String> {
    let Some(value) = value else { return Ok(Vec::new()) };
    value.as_object().and_then(|o| o.iter().map(|(k, v)| v.as_str().map(|v| (k.clone(), v.to_string()))).collect())
        .ok_or_else(|| format!("`{field}` is not an object of strings"))
}
