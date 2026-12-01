//! The command line, read into options or refused by name.
use nibux_loop::Calls;
use nibux_permissions::{level_for, Mode};
use nibux_sandbox::Level;

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Command {
    Exec,
    Chat,
    Verify,
}

/// How a task is shown: JSON lines for scripts, text for a person.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum View {
    Json,
    Text,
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
    pub(crate) view: View,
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
}

pub(crate) fn parse(argv: &[String]) -> Result<Options, String> {
    let command = match argv.first().map(String::as_str) {
        Some("exec") => Command::Exec,
        Some("chat") => Command::Chat,
        Some("verify") => Command::Verify,
        Some(other) => return Err(format!("no command {other:?}; the commands are: exec, chat, verify")),
        None => return Err("a command is required: exec, chat, verify".to_string()),
    };
    let subject = match (command, argv.get(1).filter(|s| !s.starts_with("--"))) {
        (Command::Chat, _) => String::new(),
        (_, Some(subject)) => subject.clone(),
        (Command::Exec, None) => return Err("exec: the task is required".to_string()),
        (_, None) => return Err("verify: the journal is required".to_string()),
    };
    let options_from = if command == Command::Chat { 1 } else { 2 };
    let mut options = Options { command, subject, base_url: None, model: None, level: Level::Project, mode: Mode::Default, calls: Calls::Auto, plan: true, full_tools: true, view: if command == Command::Chat { View::Text } else { View::Json }, theme: "dark".to_string(), network_proxy: false, read: Vec::new(),
                                max_tokens: 1024, max_turns: 30, context_tokens: 8192, api_key_file: None, wait_first: 900, wait_between: 300, trust_project: false, ca_files: Vec::new(),
                                tls_roots: nibux_tls::Roots::System };
    let mut rest = argv[options_from..].iter();
    while let Some(flag) = rest.next() {
        if flag == "--trust-project" {
            options.trust_project = true;
            continue;
        }
        let value = rest.next().ok_or_else(|| format!("{flag}: a value is required"))?;
        set(&mut options, flag, value)?;
    }
    if command != Command::Verify && (options.base_url.is_none() || options.model.is_none()) {
        return Err("--base-url and --model are required".to_string());
    }
    Ok(options)
}

fn set(options: &mut Options, flag: &str, value: &str) -> Result<(), String> {
    let number = |what: &str| value.parse::<u64>().map_err(|_| format!("{what}: {value:?} is not a number"));
    match flag {
        "--base-url" => options.base_url = Some(value.to_string()),
        "--model" => options.model = Some(value.to_string()),
        "--level" => options.level = level_for(value)?,
        "--approve" => options.mode = Mode::from_name(value)?,
        "--calls" => options.calls = match value {
            "auto" => Calls::Auto,
            "required" => Calls::Required,
            other => return Err(format!("no --calls {other:?}; it is auto or required")),
        },
        "--plan" => options.plan = match value {
            "on" => true,
            "off" => false,
            other => return Err(format!("no --plan {other:?}; it is on or off")),
        },
        "--tools" => options.full_tools = match value {
            "minimal" => false,
            "full" => true,
            other => return Err(format!("no --tools {other:?}; it is minimal or full")),
        },
        "--network" => options.network_proxy = match value {
            "none" => false,
            "proxy" => true,
            other => return Err(format!("no --network {other:?}; it is none or proxy")),
        },
        "--read" => options.read.push(std::path::PathBuf::from(value)),
        "--theme" => options.theme = match value {
            "dark" | "light" => value.to_string(),
            other => return Err(format!("no --theme {other:?}; it is dark or light")),
        },
        "--view" => options.view = match value {
            "json" => View::Json,
            "text" => View::Text,
            other => return Err(format!("no --view {other:?}; it is json or text")),
        },
        "--max-tokens" => options.max_tokens = number(flag)? as u32,
        "--max-turns" => options.max_turns = number(flag)? as u32,
        "--context-tokens" => options.context_tokens = number(flag)?,
        "--wait-first" => options.wait_first = number(flag)?,
        "--wait-between" => options.wait_between = number(flag)?,
        "--api-key-file" => options.api_key_file = Some(value.to_string()),
        "--ca-file" => options.ca_files.push(std::path::PathBuf::from(value)),
        "--tls-roots" => options.tls_roots = nibux_tls::Roots::from_name(value)?,
        other => return Err(format!("no option {other}")),
    }
    Ok(())
}

/// The server's place as the banner says it: the base URL's host and port only (`127.0.0.1:8765`), without its scheme,
/// a `user:key@`, its path, query or fragment.
pub(crate) fn server_place(base_url: &str) -> &str {
    let rest = base_url.split_once("://").map_or(base_url, |(_, rest)| rest);
    let authority = rest.split(['/', '?', '#']).next().unwrap_or(rest);
    authority.rsplit_once('@').map_or(authority, |(_, host)| host)    // a `user:key@` is never shown (review finding M4)
}

/// Review finding M4: the banner shows where the server is, never a key written in its URL.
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
