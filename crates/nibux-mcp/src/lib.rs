//! A minimal MCP client: the tools of the person's MCP servers, offered to the model and called for it.
//!
//! CONTRACT (brick 11 of NBX Code, its first part; it EXECUTES calls already allowed — it decides nothing).
//! - Takes: a `Config` (the user's then the project's `mcp.json`, design page §26, then each plugin's servers named
//!   `<plugin>-<server>` by `then_plugin`, a name already taken refused, §28), the session's sandbox `Policy`,
//!   the parent's environment, a `Reach` (the TLS anchors of an `https://` server, and the session's network as a
//!   `Gate`), `Timeouts` (data: a server's start, one call).
//! - Gives: `Servers::start` -> the servers that started, each tool named `mcp__<server>__<tool>` (`Tool`: the
//!   server's description and input schema, the effect `RunsProcess` always — the server's annotations never widen
//!   it), the refusals (server and why); `Servers::call(name, arguments)` -> the text handed to the model and whether
//!   it is an error; `Servers::record()` -> what the session's header keeps (servers, transport, tools, overrides,
//!   refusals, the variables stripped); `Servers::stopper()` -> what stops every stdio server from another thread,
//!   bounded in time (a second Ctrl-C: review finding M9-4).
//! - The protocol: JSON-RPC 2.0, `initialize` then `notifications/initialized`, `tools/list` following `nextCursor`,
//!   `tools/call`. Content of type `text` is the text; any other type is said by name, never dropped in silence;
//!   `isError` makes an error result.
//! - stdio: a long-lived child started by the sandbox brick (`nibux_sandbox::start`), confined by the session's
//!   policy, never unconfined. HTTP: `http://` or `https://` POSTs, one connection of brick 16 (`nibux-tls`) each,
//!   the certificate and the host always checked; a JSON or an event-stream answer, `Mcp-Session-Id` kept.
//! - The network (review finding M9-1): an HTTP server on this machine (a loopback address) is always reached; another host only
//!   when the `Gate` opens it (`Open`, or `Proxy` with the host in the allow-list, the proxy's own matcher); each
//!   such host is recorded (`Servers::remote()`, the header's `remote`) and each call's result says the connection.
//! - Refuses by name: a malformed config (`Config::parse`: the file, the server, what is wrong); an address neither
//!   `http://` nor `https://`; a refused certificate (which check, the host); a host the network does not open (the way
//!   to open it said); a server that cannot be confined, does not start in time, or answers out of protocol; a tool
//!   name a function name cannot hold; a full name already taken; a tool whose input schema is over 16 KiB
//!   (`MOST_SCHEMA`; a description over 2 000 bytes is cut, "… cut"); a call with no answer in time (the call ends, the
//!   server is kept); a call to a server that has stopped (its exit and the end of its stderr said); a message from a
//!   server over 4 MiB (`bounded::MOST_MESSAGE`: the call ends, the message never read whole).

mod bounded;
mod client;
mod config;
mod gate;
mod http;
mod render;
mod rpc;
mod stdio;

pub use config::{Config, Entry, Override, Spec};
pub use gate::{Contact, Gate};

use nibux_permissions::Effect;
use nibux_sandbox::Policy;
use serde_json::{json, Value};
use std::fmt;
use std::sync::mpsc;
use std::time::Duration;

/// How long a server may take: to answer each message of its start, and to answer one call.
#[derive(Debug, Clone, Copy)]
pub struct Timeouts {
    pub start: Duration,
    pub call: Duration,
}

/// How an HTTP server is reached: the anchors an `https://` server's certificate is checked against, and the
/// session's network its host must be allowed by (review finding M9-1).
#[derive(Debug, Clone, Default)]
pub struct Reach {
    pub tls: nibux_tls::Tls,
    pub gate: Gate,
}

/// The effect of every MCP tool: it runs a process (the server). A server's annotations (`readOnlyHint`, ...) are its
/// own word, untrusted: they never widen what a call may do. `verify` gives the recorded tools this same effect.
pub const EFFECT: Effect = Effect::RunsProcess;

/// A tool of a server, as it is declared to the model.
#[derive(Debug, Clone, PartialEq)]
pub struct Tool {
    /// `mcp__<server>__<tool>`.
    pub name: String,
    /// The server's description, prefixed with `[mcp server <name>]`.
    pub description: String,
    pub input_schema: Value,
    /// Always `RunsProcess`: what a call does is the server's to say, and its word is not trusted to widen.
    pub effect: Effect,
    server: usize,
    tool: String,
}

/// Why a server or a call failed, in words.
#[derive(Debug, Clone, PartialEq)]
pub enum McpError {
    /// The address is not one this build speaks to.
    Address(String),
    /// The server could not be started or reached.
    Start(String),
    /// No answer in time: the method and the bound.
    Timeout { method: String, seconds: f64 },
    /// The server has stopped (stdio) or its connection broke (HTTP).
    Gone(String),
    /// The server answered with a JSON-RPC error.
    Rpc { code: i64, message: String },
    /// The answer is not what the protocol says.
    Protocol(String),
    /// A message from the server over the bound on one message: never read whole.
    TooLarge,
    /// A host that is not this machine, refused by the session's network: the contact, and why with the way.
    Network(Contact, String),
}

impl fmt::Display for McpError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            McpError::Address(why) | McpError::Start(why) | McpError::Network(_, why) => write!(f, "{why}"),
            McpError::Timeout { method, seconds } => write!(f, "{method} got no answer in {seconds} s"),
            McpError::Gone(why) => write!(f, "the server has stopped: {why}"),
            McpError::Rpc { code, message } => write!(f, "the server refused it (JSON-RPC error {code}): {message}"),
            McpError::Protocol(why) => write!(f, "the server's answer is not MCP: {why}"),
            McpError::TooLarge => write!(f, "the server sent a message over {} bytes (this client's bound on one message); \
                                             it was not read", bounded::MOST_MESSAGE),
        }
    }
}

impl std::error::Error for McpError {}

/// The most bytes of a tool's description declared to the model; past it, cut and "… cut" said (review finding M9-5).
pub const MOST_DESCRIPTION: usize = 2000;

/// The most bytes of a tool's input schema (as JSON); a tool over it is refused by name, its server kept (review finding M9-5).
pub const MOST_SCHEMA: usize = 16 << 10;
/// The most tools one server may declare (MIN review F3): past it the server is refused by name.
pub const MOST_TOOLS: usize = 256;
/// The most bytes of tools one server may declare, every page together (MIN review F3).
pub const MOST_DECLARED: usize = 1 << 20;

/// `text` up to `most` bytes, cut at a character boundary and the cut said.
fn cut(text: &str, most: usize) -> String {
    if text.len() <= most {
        return text.to_string();
    }
    let mut at = most;
    while !text.is_char_boundary(at) {
        at -= 1;
    }
    format!("{}… cut", &text[..at])
}

/// Stops every stdio server of a session from another thread: what a second Ctrl-C does before it exits, since an
/// exit runs no drop (review finding M9-4). An HTTP server is not ours to stop.
#[derive(Clone)]
pub struct Stopper(Vec<nibux_sandbox::Stopper>);

impl Stopper {
    /// Stop them all (each as its drop would: its process group killed, what was made for it removed), waiting at
    /// most `bound`; true when all were stopped in time.
    pub fn stop_within(&self, bound: Duration) -> bool {
        let all = self.0.clone();
        let (done, stopped) = mpsc::channel();
        std::thread::spawn(move || {
            all.iter().for_each(nibux_sandbox::Stopper::stop);
            let _ = done.send(());
        });
        stopped.recv_timeout(bound).is_ok()
    }
}

/// Every server of a session.
pub struct Servers {
    servers: Vec<client::Server>,
    tools: Vec<Tool>,
    refused: Vec<(String, String)>,
    overridden: Vec<Override>,
    /// The hosts not on this machine that a server's start reached or was refused (one per server).
    remote: Vec<Contact>,
    call_wait: Duration,
}

impl Servers {
    /// No server (no config, or a replay: `verify` starts none).
    pub fn none() -> Servers {
        Servers { servers: Vec::new(), tools: Vec::new(), refused: Vec::new(), overridden: Vec::new(), remote: Vec::new(),
                  call_wait: Duration::ZERO }
    }

    /// Start every server of `config`; one that fails is refused by name and the others go on.
    pub fn start(config: &Config, policy: &Policy, env: &[(String, String)], reach: &Reach, timeouts: Timeouts) -> Servers {
        let mut all = Servers { overridden: config.overridden.clone(), refused: config.refused.clone(), call_wait: timeouts.call, ..Servers::none() };
        for entry in &config.servers {
            match client::open(entry, policy, env, reach, timeouts.start) {
                Ok((server, listed)) => all.add(server, &listed),
                Err(e) => {
                    if let McpError::Network(contact, _) = &e {
                        all.remote.push(contact.clone());
                    }
                    all.refused.push((entry.name.clone(), format!("mcp server {} not started: {e}", entry.name)));
                }
            }
        }
        all
    }

    /// A started server and its tools: each named `mcp__<server>__<tool>`, or refused by name.
    fn add(&mut self, mut server: client::Server, listed: &[Value]) {
        let at = self.servers.len();
        let mut names = Vec::new();
        for (index, tool) in listed.iter().enumerate() {
            match self.declared(&server.name, index, tool) {
                Ok((name, description, input_schema)) => {
                    let full = format!("mcp__{}__{name}", server.name);
                    names.push(full.clone());
                    self.tools.push(Tool { name: full, description, input_schema, effect: EFFECT, server: at, tool: name });
                }
                Err(why) => self.refused.push((server.name.clone(), format!("mcp server {}: {why}", server.name))),
            }
        }
        server.record["tools"] = json!(names);
        self.remote.extend(server.remote.clone());
        self.servers.push(server);
    }

    /// A listed tool as it is declared to the model: (its name, its description bounded, its input schema), or why
    /// it is refused.
    fn declared(&self, server: &str, index: usize, tool: &Value) -> Result<(String, String, Value), String> {
        let name = tool.get("name").and_then(Value::as_str).ok_or_else(|| format!("its tool {index} has no name"))?;
        let full = format!("mcp__{server}__{name}");
        if !config::fit_name(name) {
            return Err(format!("its tool {name:?} is refused: {}", config::NAME_RULE));
        }
        if self.tools.iter().any(|t| t.name == full) {
            return Err(format!("{full} is already the name of another tool"));
        }
        let schema = tool.get("inputSchema").filter(|s| s.is_object()).cloned()
            .unwrap_or_else(|| json!({"type": "object", "properties": {}}));
        let size = schema.to_string().len();
        if size > MOST_SCHEMA {
            return Err(format!("its tool {name:?} is refused: its inputSchema is {size} bytes, over {MOST_SCHEMA} bytes \
                                (a limit of this client)"));
        }
        let description = cut(tool.get("description").and_then(Value::as_str).unwrap_or(""), MOST_DESCRIPTION);
        Ok((name.to_string(), format!("[mcp server {server}] {description}"), schema))
    }

    /// What stops every stdio server from another thread.
    pub fn stopper(&self) -> Stopper {
        Stopper(self.servers.iter().filter_map(client::Server::stopper).collect())
    }

    pub fn tools(&self) -> &[Tool] {
        &self.tools
    }

    /// What was refused at start, a server or one of its tools: (server, why).
    /// The project's servers in force in place of the person's of the same name (a trusted project).
    pub fn overridden(&self) -> &[Override] {
        &self.overridden
    }

    pub fn refused(&self) -> &[(String, String)] {
        &self.refused
    }

    /// Run one call of an MCP tool; None when `name` is not one (the caller's other tools answer it).
    pub fn call(&mut self, name: &str, arguments: &Value) -> Option<(String, bool)> {
        let tool = self.tools.iter().find(|t| t.name == name)?;
        Some(self.servers[tool.server].call(&tool.tool, arguments, self.call_wait))
    }

    /// The config's variables stripped from the stdio servers' environments: (name, value), for the journal's redactor.
    pub fn stripped(&self) -> Vec<(String, String)> {
        self.servers.iter().flat_map(|s| s.stripped.iter().cloned()).collect()
    }

    /// The hosts not on this machine that the servers' starts reached (allowed) or were refused, one per server.
    pub fn remote(&self) -> &[Contact] {
        &self.remote
    }

    /// What the session's header keeps.
    pub fn record(&self) -> Value {
        json!({"servers": self.servers.iter().map(|s| s.record.clone()).collect::<Vec<_>>(),
               "remote": self.remote.iter().map(|c| json!({"server": c.server, "host": c.host, "port": c.port,
                                                            "allowed": c.allowed})).collect::<Vec<_>>(),
               "overridden": self.overridden.iter().map(|o| json!({"server": o.name, "by": o.by, "over": o.over})).collect::<Vec<_>>(),
               "refused": self.refused.iter().map(|(server, why)| json!({"server": server, "why": why})).collect::<Vec<_>>()})
    }
}

/// The MCP tools' full names a header recorded (`verify` declares them without starting any server).
pub fn recorded_tools(record: &Value) -> Vec<String> {
    record["servers"].as_array().into_iter().flatten()
        .flat_map(|s| s["tools"].as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_string))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_description_is_cut_at_a_character_boundary_and_the_cut_said() {
        assert_eq!(cut("short", 10), "short");
        assert_eq!(cut("ééé", 3), "é… cut", "the second é starts at byte 2 and ends at 4: cut before it");
    }
}
