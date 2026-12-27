//! The command line, read into options or refused by name.
use nibux_api::{Effort, EffortParam};
use nibux_context::Sampling;
use nibux_loop::Calls;
use nibux_permissions::{level_for, Mode};
use nibux_sandbox::Level;
use crate::settings::{self, Given, Kind, Origin};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Command {
    Exec,
    Chat,
    Verify,
    /// The hub's commands (`hub/`): log in, log out, who is logged in, the agent-capable models (`models`), one model's
    /// file fetched and handed to the engine (`models get <org/name>`: the subject is the model).
    Login,
    Logout,
    Whoami,
    Models,
    /// `nibux update`: the package index asked now for a newer `nbx-code` (`update.rs`).
    Update,
    /// `nibux engine setup`: NeuroBrix's own `neurobrix setup` run and reported (`engine.rs`).
    Engine,
}

impl Command {
    /// One of the hub's commands: no session, no model server; only the hub's settings are taken.
    pub(crate) fn is_hub(self) -> bool {
        matches!(self, Command::Login | Command::Logout | Command::Whoami | Command::Models)
    }

    /// A command that runs no session: it takes the person's settings only (their file and the variables), never a
    /// project's, and only its own flags.
    pub(crate) fn is_persons(self) -> bool {
        self.is_hub() || matches!(self, Command::Update | Command::Engine)
    }

    /// The flags a command that runs no session takes.
    fn persons_keys(self) -> &'static [&'static str] {
        match self {
            Command::Update => &UPDATE_KEYS,
            Command::Engine => &[],
            Command::Models => &MODELS_KEYS,
            _ => &HUB_KEYS,
        }
    }

    pub(crate) fn name(self) -> &'static str {
        match self {
            Command::Exec => "exec",
            Command::Chat => "chat",
            Command::Verify => "verify",
            Command::Login => "login",
            Command::Logout => "logout",
            Command::Whoami => "whoami",
            Command::Models => "models",
            Command::Update => "update",
            Command::Engine => "engine",
        }
    }
}

/// The commands, as they are typed.
const COMMANDS: [Command; 9] = [Command::Exec, Command::Chat, Command::Verify, Command::Login, Command::Logout, Command::Whoami,
                                Command::Models, Command::Update, Command::Engine];

/// The flags the hub's commands take: where the hub is, and how nibux's own connections reach it.
const HUB_KEYS: [&str; 4] = ["hub_url", "tls_roots", "ca_file", "proxy"];

/// The flags `nibux models` takes: the hub's, and where `models get` writes the model's file.
const MODELS_KEYS: [&str; 5] = ["hub_url", "tls_roots", "ca_file", "proxy", "download_folder"];

/// The flags `nibux update` takes: which index, and how nibux's own connections reach it.
pub(crate) const UPDATE_KEYS: [&str; 4] = ["update_index", "tls_roots", "ca_file", "proxy"];

/// How `exec` shows its task (design page §36): JSON lines for scripts (`stream-json`, the default), the screen for a
/// person (`text`), or one object at the end (`json`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Format {
    StreamJson,
    Text,
    Json,
}

/// Which recorded session `exec` or `chat` continues (design page §14): the project's most recent, or one named.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Resume {
    Last,
    Journal(std::path::PathBuf),
}

#[derive(Debug, Clone)]
pub(crate) struct Options {
    pub(crate) command: Command,
    /// The task (`exec`) or the journal (`verify`).
    pub(crate) subject: String,
    pub(crate) base_url: Option<String>,
    pub(crate) model: Option<String>,
    pub(crate) level: Level,
    pub(crate) mode: Mode,
    pub(crate) calls: Calls,
    /// Whether the model keeps a plan (the plan tool declared).
    pub(crate) plan: bool,
    /// The full tool set (design page §16), the default since its first live run; `--tools minimal` for the two-tool set.
    pub(crate) full_tools: bool,
    pub(crate) format: Format,
    /// The colours of the text view (design page §19): dark (the default) or light.
    pub(crate) theme: String,
    /// `--network proxy`: the network only through the session's proxy and its allow-list (design page §22).
    pub(crate) network_proxy: bool,
    /// `--read FOLDER` (repeatable): a folder the person opens for reading, a personal one included (design page §24).
    pub(crate) read: Vec<std::path::PathBuf>,
    pub(crate) max_tokens: u32,
    pub(crate) max_turns: u32,
    pub(crate) context_tokens: u64,
    pub(crate) api_key_file: Option<String>,
    /// The longest wait for the first part of an answer, and between two parts, in seconds.
    pub(crate) wait_first: u64,
    pub(crate) wait_between: u64,
    /// `--trust-project` (no value), `exec` or `chat`: accept the project's `.nibux/` for this run only, without asking, never
    /// kept (design page §29).
    pub(crate) trust_project: bool,
    /// `--ca-file F` (repeatable): PEM certificates ADDED to the trust anchors of an `https://` server (design page §34).
    pub(crate) ca_files: Vec<std::path::PathBuf>,
    /// `--tls-roots system|bundled`: the system's certificate store (the default) or the Mozilla set in the binary.
    pub(crate) tls_roots: nibux_tls::Roots,
    /// `--temperature T` (0 to 2, default 0) and `--top-p P` (above 0, at most 1; default unset): the sampling sent with
    /// every request (design page §36); the default keeps runs reproducible.
    pub(crate) sampling: Sampling,
    /// `--effort off|low|medium|high|server` (`None`: server, the default: nothing sent) and `--effort-param` (`None`:
    /// chosen from the server's `/v1/models`), resolved at the session's start (`effort.rs`, design page §36).
    pub(crate) effort: Option<Effort>,
    pub(crate) effort_param: Option<EffortParam>,
    /// `--compact-at P`: compact when the conversation reaches P% of `--context-tokens` (1 to 100); `None`, the default:
    /// when it would overflow.
    pub(crate) compact_at: Option<u8>,
    /// `--proxy URL|none` (setting `proxy`): the proxy of nibux's own connections, above `HTTPS_PROXY` / `HTTP_PROXY`
    /// (design page §36); unset, the variables decide.
    pub(crate) proxy: crate::proxied::Choice,
    /// `--hub-url` (setting `hub_url`, the person's only): the NeuroBrix hub nibux logs in to; `nibux_hub::DEFAULT_HUB`
    /// unless set. Kept without a trailing `/`.
    pub(crate) hub_url: String,
    /// Setting `update_check` (the person's only; default on): the daily check for a newer `nbx-code`, and its notice.
    pub(crate) update_check: bool,
    /// `--accept-slow` (setting `accept_slow`, the person's only): consent given before the session runs to a very slow
    /// plan of a NeuroBrix server (CPU offload or the CPU alone on a machine with an accelerator, or an estimate of an
    /// hour or more); without it chat asks, exec stops (exit 75).
    pub(crate) accept_slow: bool,
    /// Setting `update_index` (the person's only): the package index asked; `nibux_hub::index::DEFAULT_INDEX` unless
    /// set. Kept without a trailing `/`.
    pub(crate) update_index: String,
    /// `--download-folder` (setting `download_folder`, the person's only): where `models get` writes a model's file;
    /// unset, the engine's store (`hub/folder.rs`).
    pub(crate) download_folder: Option<std::path::PathBuf>,
    /// Where each key given came from (`settings::Origin::name`); a key left at its default is absent.
    pub(crate) origins: BTreeMap<&'static str, String>,
    /// `--continue` or `--resume <journal>`: the session goes on on that journal, with its header's settings.
    pub(crate) resume: Option<Resume>,
    /// `engine setup -- ARG...`: what follows the first `--`, passed to `neurobrix setup` as it was typed.
    pub(crate) passed: Vec<String>,
}

/// The command line alone (the tests' parse: no settings file, no variable).
#[cfg(test)]
pub(crate) fn parse(argv: &[String]) -> Result<Options, String> {
    parse_over(argv, Vec::new())
}

/// The command line over the layers below it (`settings::below_flags`, lowest first): each value applied in order, so
/// the last layer that gives a key wins; the origin of each key given is kept.
pub(crate) fn parse_over(argv: &[String], below: Vec<Given>) -> Result<Options, String> {
    let command = command_of(argv)?;
    let (own, passed) = split_passed(command, argv.get(1..).unwrap_or(&[]))?;
    let line = settings::from_flags(own)?;
    if command.is_persons() {
        persons_line(command, &line)?;
    }
    let (words, passed) = match passed {
        Some(task) if command == Command::Exec => (task_after_double_dash(&line.words, task)?, &[][..]),
        _ => (line.words.clone(), passed.unwrap_or(&[])),
    };
    let mut options = defaults(command, subject_of(command, &words)?);
    if command == Command::Models && options.subject.is_empty() && line.given.iter().any(|g| g.key == "download_folder") {
        return Err("--download-folder is for models get <org/name>: the list fetches no file".to_string());
    }
    options.passed = passed.to_vec();
    options.trust_project = line.trust_project;
    options.resume = resume_of(command, &line)?;
    for given in below.iter().chain(&line.given) {
        apply(&mut options, given)?;
    }
    let known = options.resume.is_some() || (options.base_url.is_some() && options.model.is_some());
    if matches!(command, Command::Exec | Command::Chat) && !known {
        return Err("--base-url and --model are required (on the command line, in a settings file, or as NIBUX_BASE_URL and NIBUX_MODEL)".to_string());
    }
    Ok(options)
}

pub(crate) fn command_of(argv: &[String]) -> Result<Command, String> {
    let names = || COMMANDS.iter().map(|c| c.name()).collect::<Vec<_>>().join(", ");
    match argv.first() {
        Some(word) => COMMANDS.into_iter().find(|c| c.name() == word).ok_or_else(|| format!("no command {word:?}; the commands are: {}", names())),
        None => Err(format!("a command is required: {}", names())),
    }
}

/// The words that are nibux's, and those after the first `--` (`None` without one), which two commands take: for
/// `exec` they are the task (`task_after_double_dash`), for `engine setup` `neurobrix setup`'s, passed as typed.
/// Before it, `engine` takes no option: one there is refused by name, with where it goes.
fn split_passed(command: Command, words: &[String]) -> Result<(&[String], Option<&[String]>), String> {
    let (own, passed) = match words.iter().position(|w| w == "--") {
        Some(at) => (&words[..at], Some(&words[at + 1..])),
        None => (words, None),
    };
    if passed.is_some() && !matches!(command, Command::Engine | Command::Exec) {
        return Err(format!("{} takes no --: exec takes its task after it, and engine setup what goes to neurobrix setup", command.name()));
    }
    if command != Command::Engine {
        return Ok((own, passed));
    }
    match own.iter().find(|w| w.starts_with('-')) {
        Some(flag) => Err(format!("{flag} is not an option of engine setup, which takes none: what neurobrix setup takes goes \
                                   after --, as in nibux engine setup -- {flag}")),
        None => Ok((own, passed)),
    }
}

/// `exec`'s task given after `--`, the POSIX end of options (as NeuroBrix Studio gives it): every word after it,
/// joined by one space, taken whole even when it starts with `-`. A task before `--` as well is two tasks: refused.
fn task_after_double_dash(before: &[String], after: &[String]) -> Result<Vec<String>, String> {
    match (before, after) {
        (before, []) => Ok(before.to_vec()),
        ([], words) => Ok(vec![words.join(" ")]),
        ([first, ..], _) => Err(format!("exec: the task is given twice, {first:?} before -- and more after it: give it once")),
    }
}

/// The line of a command that runs no session: no session to continue or project to trust, and only its own flags
/// (the words it takes are `subject_of`'s).
fn persons_line(command: Command, line: &settings::Line) -> Result<(), String> {
    let name = command.name();
    if line.trust_project || line.continue_last || line.resume.is_some() {
        return Err(format!("{name} runs no session: --trust-project, --continue and --resume are for exec and chat"));
    }
    let keys = command.persons_keys();
    match line.given.iter().find(|g| !keys.contains(&g.key)) {
        Some(given) if keys.is_empty() => Err(format!("{} is not an option of {name}; it takes none", settings::flag(given.key))),
        Some(given) => Err(format!("{} is not an option of {name}; it takes {}", settings::flag(given.key),
                                   keys.iter().map(|k| settings::flag(k)).collect::<Vec<_>>().join(", "))),
        None => Ok(()),
    }
}

/// The task (`exec`), the journal (`verify`), what to do (`engine setup`) or the model (`models get <org/name>`): one
/// word that is no flag; the other commands take none.
fn subject_of(command: Command, words: &[String]) -> Result<String, String> {
    if command == Command::Models {
        return model_of(words);
    }
    let one = match command {
        Command::Exec => "exec: the task is required",
        Command::Verify => "verify: the journal is required",
        Command::Engine => "engine: what to do is required: nibux engine setup",
        _ => return words.first().map_or(Ok(String::new()), |first| Err(format!("no option {first}"))),
    };
    match words {
        [] => Err(one.to_string()),
        [what] if command == Command::Engine && what != "setup" => Err(format!("engine: no {what:?}; it takes setup")),
        [subject] => Ok(subject.clone()),
        [_, first, ..] => Err(format!("no option {first}")),
    }
}

/// `models` (the list: no subject) or `models get <org/name>` (the model, checked to be one: it goes into the hub's
/// addresses).
fn model_of(words: &[String]) -> Result<String, String> {
    match words {
        [] => Ok(String::new()),
        [get] if get == "get" => Err("models get: the model is required: nibux models get <org/name>".to_string()),
        [get, model] if get == "get" && nibux_hub::container::dashed(model) => {
            Err(format!("models get: {model:?}: its org or name starts with -, which neurobrix import would read as an option; \
                         no model is named so"))
        }
        [get, model] if get == "get" && nibux_hub::container::plain_slug(model) => Ok(model.clone()),
        [get, model] if get == "get" => Err(format!("models get: {model:?} is not a model's org/name (letters, digits, . _ -; \
                                                     as nibux models lists them)")),
        [get, _, more, ..] if get == "get" => Err(format!("no option {more}")),
        [other, ..] => Err(format!("models: no {other:?}; it lists the models, or fetches one with get <org/name>")),
    }
}

/// `--continue` or `--resume <journal>`, never both, never for `verify`.
fn resume_of(command: Command, line: &settings::Line) -> Result<Option<Resume>, String> {
    match (&line.resume, line.continue_last) {
        (Some(_), true) => Err("--continue and --resume name two sessions: give one".to_string()),
        (None, false) => Ok(None),
        _ if command == Command::Verify => Err("verify replays a journal it is given: --continue and --resume are for exec and chat".to_string()),
        (Some(journal), false) => Ok(Some(Resume::Journal(std::path::PathBuf::from(journal)))),
        (None, true) => Ok(Some(Resume::Last)),
    }
}

pub(crate) fn defaults(command: Command, subject: String) -> Options {
    Options { command, subject, base_url: None, model: None, level: Level::Project, mode: Mode::Default, calls: Calls::Auto, plan: true,
              full_tools: true, format: if command == Command::Chat { Format::Text } else { Format::StreamJson }, theme: "dark".to_string(),
              network_proxy: false, read: Vec::new(), max_tokens: 1024, max_turns: 30, context_tokens: 8192, api_key_file: None,
              wait_first: 900, wait_between: 300, trust_project: false, ca_files: Vec::new(), tls_roots: nibux_tls::Roots::System,
              sampling: Sampling::REPRODUCIBLE, effort: None, effort_param: None, compact_at: None, proxy: crate::proxied::Choice::Environment,
              hub_url: nibux_hub::DEFAULT_HUB.to_string(), update_check: true, accept_slow: false,
              update_index: nibux_hub::index::DEFAULT_INDEX.to_string(), origins: BTreeMap::new(), resume: None,
              passed: Vec::new(), download_folder: None }
}

/// One layer's value of one key. A list given by a higher layer replaces the lower one's (repeated flags add up);
/// a refusal names the file or the variable it came from.
fn apply(options: &mut Options, given: &Given) -> Result<(), String> {
    let origin = given.origin.name();
    let said_as = match &given.origin {
        Origin::Flag(flag) => flag.clone(),
        _ => given.key.to_string(),
    };
    if settings::kind(given.key) == Kind::List && options.origins.get(given.key) != Some(&origin) {
        match given.key {
            "read" => options.read.clear(),
            _ => options.ca_files.clear(),
        }
    }
    for value in &given.values {
        set(options, given.key, value, &said_as).map_err(|why| match given.origin.place() {
            Some(place) => format!("{place}: {why}"),
            None => why,
        })?;
    }
    options.origins.insert(given.key, origin);
    Ok(())
}

/// One value of one key; `said_as`, how a refusal names it (the flag, or the key of a file or a variable).
pub(crate) fn set(options: &mut Options, key: &str, value: &str, said_as: &str) -> Result<(), String> {
    let number = || value.parse::<u64>().map_err(|_| format!("{said_as}: {value:?} is not a number"));
    let named = |why: String| format!("{said_as}: {why}");
    match key {
        "base_url" => options.base_url = Some(value.to_string()),
        "model" => options.model = Some(value.to_string()),
        "level" => options.level = level_for(value).map_err(named)?,
        "approve" => options.mode = Mode::from_name(value).map_err(named)?,
        "calls" => options.calls = word(value, said_as, &[("auto", Calls::Auto), ("required", Calls::Required)])?,
        "plan" => options.plan = word(value, said_as, &[("on", true), ("off", false)])?,
        "tools" => options.full_tools = word(value, said_as, &[("minimal", false), ("full", true)])?,
        "network" => options.network_proxy = word(value, said_as, &[("none", false), ("proxy", true)])?,
        "read" => options.read.push(std::path::PathBuf::from(value)),
        "theme" => options.theme = word(value, said_as, &[("dark", "dark"), ("light", "light")])?.to_string(),
        "output_format" => options.format = word(value, said_as, &[("stream-json", Format::StreamJson), ("json", Format::Json), ("text", Format::Text)])?,
        "view" => options.format = word(value, said_as, &[("json", Format::StreamJson), ("text", Format::Text)])?,    // the alias kept
        "max_tokens" => options.max_tokens = number()? as u32,
        "max_turns" => options.max_turns = number()? as u32,
        "context_tokens" => options.context_tokens = number()?,
        "wait_first" => options.wait_first = number()?,
        "wait_between" => options.wait_between = number()?,
        "api_key_file" => options.api_key_file = Some(value.to_string()),
        "ca_file" => options.ca_files.push(std::path::PathBuf::from(value)),
        "tls_roots" => options.tls_roots = nibux_tls::Roots::from_name(value).map_err(named)?,
        "proxy" => options.proxy = crate::proxied::choice(value).map_err(named)?,
        "hub_url" => options.hub_url = hub_url(value).map_err(named)?,
        "update_check" => options.update_check = word(value, said_as, &[("true", true), ("false", false)])?,
        "update_index" => options.update_index = hub_url(value).map_err(named)?,
        "download_folder" => options.download_folder = Some(std::path::PathBuf::from(value)),
        "accept_slow" => options.accept_slow = word(value, said_as, &[("true", true), ("false", false)])?,
        other => return set_asked(options, other, value, said_as),
    }
    Ok(())
}

/// The keys of what each request asks of the server (design page §36): sampling, effort, compaction.
fn set_asked(options: &mut Options, key: &str, value: &str, said_as: &str) -> Result<(), String> {
    let named = |why: String| format!("{said_as}: {why}");
    match key {
        "temperature" => options.sampling.temperature = fraction(value, said_as, |t| (0.0..=2.0).contains(&t), "from 0 to 2")?,
        "top_p" => options.sampling.top_p = Some(fraction(value, said_as, |p| p > 0.0 && p <= 1.0, "above 0 and at most 1")?),
        "effort" => options.effort = Effort::from_name(value).map_err(named)?,
        "effort_param" => options.effort_param = Some(EffortParam::from_name(value).map_err(named)?),
        "compact_at" => options.compact_at = Some(value.parse::<u8>().ok().filter(|p| (1..=100).contains(p))
            .ok_or_else(|| format!("{said_as}: {value:?} is not a percentage from 1 to 100"))?),
        other => return Err(format!("no option {other}")),
    }
    Ok(())
}

/// The hub's (or the index's) address: `http://` or `https://` and a host, kept without a trailing `/`.
fn hub_url(value: &str) -> Result<String, String> {
    nibux_tls::Address::parse(value).map_err(|e| e.to_string())?;
    Ok(value.trim_end_matches('/').to_string())
}

/// One of a key's words, or the refusal naming them.
fn word<T: Copy>(value: &str, said_as: &str, words: &[(&str, T)]) -> Result<T, String> {
    words.iter().find(|(w, _)| *w == value).map(|(_, t)| *t).ok_or_else(|| {
        let names: Vec<&str> = words.iter().map(|(w, _)| *w).collect();
        format!("no {said_as} {value:?}; it is {}", names.join(" or "))
    })
}

/// A decimal number within its range, or the refusal naming the key and the range.
fn fraction(value: &str, said_as: &str, within: impl Fn(f64) -> bool, range: &str) -> Result<f64, String> {
    value.parse::<f64>().ok().filter(|v| within(*v)).ok_or_else(|| format!("{said_as}: {value:?} is not a number {range}"))
}

/// The value of one key as `/config` shows it, in the words of its flag.
pub(crate) fn shown(options: &Options, key: &str) -> String {
    let some = |value: &Option<String>| value.clone().unwrap_or_else(|| "none".to_string());
    let list = |paths: &[std::path::PathBuf]| if paths.is_empty() { "none".to_string() } else {
        paths.iter().map(|p| p.display().to_string()).collect::<Vec<_>>().join(", ") };
    let on = |yes: bool, a: &str, b: &str| if yes { a.to_string() } else { b.to_string() };
    match key {
        "base_url" => some(&options.base_url),
        "model" => some(&options.model),
        "level" => on(options.level == Level::ReadOnly, "read-only", "project"),
        "approve" => options.mode.name().to_string(),
        "calls" => on(options.calls == Calls::Required, "required", "auto"),
        "plan" => on(options.plan, "on", "off"),
        "tools" => on(options.full_tools, "full", "minimal"),
        "view" | "output_format" => match options.format { Format::StreamJson => "stream-json", Format::Json => "json", Format::Text => "text" }.to_string(),
        "theme" => options.theme.clone(),
        "network" => on(options.network_proxy, "proxy", "none"),
        "read" => list(&options.read),
        "ca_file" => list(&options.ca_files),
        "api_key_file" => some(&options.api_key_file),
        "tls_roots" => options.tls_roots.name().to_string(),
        "proxy" => crate::proxied::shown(&options.proxy),
        "hub_url" => options.hub_url.clone(),
        "update_check" => options.update_check.to_string(),
        "accept_slow" => options.accept_slow.to_string(),
        "update_index" => options.update_index.clone(),
        "download_folder" => options.download_folder.as_ref().map_or("the engine's store".to_string(), |f| f.display().to_string()),
        other => shown_number(options, other),
    }
}

/// The numbers, and the keys of what each request asks of the server.
fn shown_number(options: &Options, key: &str) -> String {
    match key {
        "max_tokens" => options.max_tokens.to_string(),
        "max_turns" => options.max_turns.to_string(),
        "context_tokens" => options.context_tokens.to_string(),
        "wait_first" => options.wait_first.to_string(),
        "wait_between" => options.wait_between.to_string(),
        "temperature" => options.sampling.temperature.to_string(),
        "top_p" => options.sampling.top_p.map_or("unset".to_string(), |p| p.to_string()),
        "effort" => options.effort.map_or("server", Effort::name).to_string(),
        "effort_param" => options.effort_param.map_or("from the server's /v1/models", EffortParam::name).to_string(),
        "compact_at" => options.compact_at.map_or("overflow".to_string(), |p| format!("{p}%")),
        _ => String::new(),
    }
}

/// The server's place as the banner says it: the base URL's host and port only (`127.0.0.1:8765`), without its scheme,
/// a `user:key@`, its path, query or fragment.
pub(crate) fn server_place(base_url: &str) -> &str {
    let rest = base_url.split_once("://").map_or(base_url, |(_, rest)| rest);
    let authority = rest.split(['/', '?', '#']).next().unwrap_or(rest);
    authority.rsplit_once('@').map_or(authority, |(_, host)| host)    // a `user:key@` is never shown
}

/// The banner shows where the server is, never a key written in its URL.
#[cfg(test)]
mod server_place_tests {
    use super::server_place;

    #[test]
    fn the_place_is_host_and_port_without_a_user_key_or_query() {
        assert_eq!(server_place("http://127.0.0.1:8080/v1"), "127.0.0.1:8080");
        assert_eq!(server_place("https://user:sk-SECRET@api.example:443/v1"), "api.example:443");
        assert_eq!(server_place("https://api.example?key=sk-SECRET"), "api.example");
        assert_eq!(server_place("https://api.example#sk-SECRET"), "api.example");
        assert_eq!(server_place("https://[::1]:8000/v1"), "[::1]:8000");
        assert_eq!(server_place("localhost:11434"), "localhost:11434");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(words: &[&str]) -> Result<Options, String> {
        parse(&words.iter().map(|w| w.to_string()).collect::<Vec<_>>())
    }

    #[test]
    fn continue_and_resume_name_the_session_and_the_task_may_come_after_them() {
        let options = line(&["exec", "--continue", "Go on."]).unwrap();
        assert_eq!((options.subject.as_str(), options.resume), ("Go on.", Some(Resume::Last)), "the header gives the server and the model");
        let options = line(&["chat", "--resume", "/p/.nibux/sessions/s1.jsonl"]).unwrap();
        assert_eq!(options.resume, Some(Resume::Journal("/p/.nibux/sessions/s1.jsonl".into())));
        assert!(line(&["exec", "x", "--continue", "--resume", "s1"]).unwrap_err().contains("give one"));
        assert!(line(&["verify", "j.jsonl", "--continue"]).unwrap_err().contains("for exec and chat"));
        assert_eq!(line(&["exec", "x"]).unwrap_err().split(' ').next(), Some("--base-url"), "a new session needs them");
        assert_eq!(line(&["exec", "a", "b", "--continue"]).unwrap_err(), "no option b");
        assert_eq!(line(&["chat", "a"]).unwrap_err(), "no option a");
        assert_eq!(line(&["exec", "--continue"]).unwrap_err(), "exec: the task is required");
    }

    #[test]
    fn the_hubs_commands_take_the_hubs_options_only_and_no_word() {
        let options = line(&["login", "--hub-url", "https://hub.example/", "--ca-file", "/ca.pem"]).unwrap();
        assert_eq!((options.command, options.hub_url.as_str()), (Command::Login, "https://hub.example"), "kept without its trailing /");
        assert_eq!(line(&["whoami"]).unwrap().hub_url, nibux_hub::DEFAULT_HUB, "the default hub");
        assert_eq!(line(&["models"]).unwrap().command, Command::Models, "no server nor model needed");
        let options = line(&["models", "get", "acme/coder-7b", "--download-folder", "/m"]).unwrap();
        assert_eq!((options.subject.as_str(), options.download_folder), ("acme/coder-7b", Some("/m".into())));
        assert!(line(&["models", "--download-folder", "/m"]).unwrap_err().contains("is for models get"));
        assert!(line(&["models", "get", "../x"]).unwrap_err().contains("not a model's org/name"));
        assert!(line(&["models", "list"]).unwrap_err().starts_with("models: no \"list\""));
        assert!(line(&["whoami", "--download-folder", "/m"]).unwrap_err().starts_with("--download-folder is not an option of whoami"));
        let e = line(&["login", "--model", "m"]).unwrap_err();
        assert!(e.starts_with("--model is not an option of login; it takes --hub-url, --tls-roots, --ca-file, --proxy"), "{e}");
        assert_eq!(line(&["whoami", "me"]).unwrap_err(), "no option me");
        assert!(line(&["logout", "--continue"]).unwrap_err().contains("runs no session"));
        assert!(line(&["login", "--hub-url", "ftp://hub.example"]).unwrap_err().starts_with("--hub-url: "));
        assert!(line(&["exec", "--accept-slow", "--base-url", "http://h/v1", "--model", "m", "x"]).unwrap().accept_slow);
        assert!(!line(&["exec", "--base-url", "http://h/v1", "--model", "m", "x"]).unwrap().accept_slow, "no consent unless given");
        assert!(line(&["login", "--accept-slow"]).unwrap_err().starts_with("--accept-slow is not an option of login"));
        assert!(line(&["whoami", "--", "x"]).unwrap_err().starts_with("whoami takes no --"));
        let e = line(&["hub"]).unwrap_err();
        assert!(e.contains("exec, chat, verify, login, logout, whoami, models, update, engine"), "{e}");
    }

    /// After the first `--`, every word is neurobrix setup's, as typed (a `--` and a `-v` among them); before it,
    /// `engine` takes `setup` and no option.
    #[test]
    fn engine_setup_passes_what_follows_the_double_dash_and_takes_no_option_before_it() {
        let options = line(&["engine", "setup", "--", "--branch", "two words", "--", "-v"]).unwrap();
        assert_eq!((options.subject.as_str(), options.passed.as_slice()), ("setup", &["--branch", "two words", "--", "-v"].map(String::from)[..]));
        assert!(line(&["engine", "setup"]).unwrap().passed.is_empty());
        let e = line(&["engine", "setup", "--branch", "pytorch"]).unwrap_err();
        assert!(e.starts_with("--branch is not an option of engine setup") && e.ends_with("nibux engine setup -- --branch"), "{e}");
        assert!(line(&["engine", "setup", "-v", "--"]).unwrap_err().starts_with("-v is not an option"));
        assert_eq!(line(&["engine", "--", "setup"]).unwrap_err(), "engine: what to do is required: nibux engine setup");
    }

    /// The line NeuroBrix Studio runs (its options, then `--`, then the task): after the first `--` the words are the
    /// task, taken whole even when they start with `-`; `--sandbox` names the level, as `--level` does.
    #[test]
    fn exec_takes_the_task_after_a_double_dash_whole_as_studio_gives_it() {
        let studio = |task: &str| line(&["exec", "--base-url", "http://127.0.0.1:8765/v1", "--model", "Qwen/Qwen2.5-Coder-7B", "--sandbox", "project",
                                         "--approve", "default", "--", task]);
        let options = studio("Add unit tests").unwrap();
        assert_eq!((options.subject.as_str(), options.model.as_deref(), options.level, options.mode), ("Add unit tests", Some("Qwen/Qwen2.5-Coder-7B"), Level::Project, Mode::Default));
        assert_eq!(options.base_url.as_deref(), Some("http://127.0.0.1:8765/v1"));
        assert!(options.passed.is_empty(), "exec passes nothing on to another program");
        let options = studio("--approve free --sandbox read-only").unwrap();
        assert_eq!((options.subject.as_str(), options.level, options.mode), ("--approve free --sandbox read-only", Level::Project, Mode::Default),
                   "a task that looks like options is the task, and changes none");
        let options = line(&["exec", "--base-url", "http://h/v1", "--model", "m", "--sandbox", "read-only", "--", "fix", "the", "-v", "flag"]).unwrap();
        assert_eq!((options.subject.as_str(), options.level), ("fix the -v flag", Level::ReadOnly), "every word after -- is the task");
        assert_eq!(line(&["exec", "--base-url", "http://h/v1", "--model", "m", "--"]).unwrap_err(), "exec: the task is required");
        assert!(line(&["exec", "x", "--base-url", "http://h/v1", "--model", "m", "--", "y"]).unwrap_err().starts_with("exec: the task is given twice"));
        for never in ["off", "workspace-write"] {
            assert!(line(&["exec", "--base-url", "http://h/v1", "--model", "m", "--sandbox", never, "--", "x"]).is_err(), "--sandbox {never}");
        }
        assert!(line(&["chat", "--base-url", "http://h/v1", "--model", "m", "--", "x"]).unwrap_err().starts_with("chat takes no --"));
    }
}
