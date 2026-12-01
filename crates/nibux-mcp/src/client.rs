//! One server: reached through its channel, started (`initialize`, `notifications/initialized`, `tools/list`), called.
use crate::rpc::{Channel, PROTOCOL};
use crate::{http, render, stdio, Contact, Entry, McpError, Reach, Spec};
use nibux_sandbox::Policy;
use serde_json::{json, Value};
use std::time::Duration;

/// The most pages of `tools/list` followed: a server that never stops paging is refused by name.
const MOST_PAGES: usize = 100;

pub(crate) struct Server {
    pub(crate) name: String,
    channel: Box<dyn Channel>,
    /// What the header keeps of it (transport, source, protocol; never a header's value).
    pub(crate) record: Value,
    /// The config's variables stripped from its environment: (name, value).
    pub(crate) stripped: Vec<(String, String)>,
    /// The host not on this machine its start reached, when it is one (HTTP).
    pub(crate) remote: Vec<Contact>,
}

/// Reach the server of `entry`, start it, and list its tools (each as the server gave it).
pub(crate) fn open(entry: &Entry, policy: &Policy, env: &[(String, String)], reach: &Reach, wait: Duration)
                   -> Result<(Server, Vec<Value>), McpError> {
    let (channel, stripped, mut record): (Box<dyn Channel>, Vec<(String, String)>, Value) = match &entry.spec {
        Spec::Stdio { command, args, env: extra } => {
            let (channel, stripped) = stdio::open(command, args, extra, policy, env)?;
            let names: Vec<&str> = stripped.iter().map(|(k, _)| k.as_str()).collect();
            let record = json!({"transport": "stdio", "command": command, "stripped": names});
            (Box::new(channel), stripped, record)
        }
        Spec::Http { url, headers } => {
            let names: Vec<&str> = headers.iter().map(|(k, _)| k.as_str()).collect();
            let record = json!({"transport": "http", "url": url, "headers": names});
            (Box::new(http::open(url, headers, reach, &entry.name)?), Vec::new(), record)
        }
    };
    let mut server = Server { name: entry.name.clone(), channel, record: Value::Null, stripped, remote: Vec::new() };
    let protocol = server.initialize(wait)?;
    let tools = server.list(wait)?;
    server.remote = server.channel.take_contacts().into_iter().take(1).collect();    // the start's POSTs: one host
    record["name"] = json!(entry.name);
    record["source"] = json!(entry.source);
    record["protocol"] = json!(protocol);
    server.record = record;
    Ok((server, tools))
}

impl Server {
    /// What stops its process from another thread, when it has one (stdio).
    pub(crate) fn stopper(&self) -> Option<nibux_sandbox::Stopper> {
        self.channel.stopper()
    }

    /// `initialize`, then the notification that the client is ready; gives the protocol version the server chose.
    fn initialize(&mut self, wait: Duration) -> Result<String, McpError> {
        let params = json!({"protocolVersion": PROTOCOL, "capabilities": {},
                            "clientInfo": {"name": "nibux", "version": env!("CARGO_PKG_VERSION")}});
        let answer = self.channel.request("initialize", params, wait)?;
        let protocol = answer.get("protocolVersion").and_then(Value::as_str)
            .ok_or_else(|| McpError::Protocol(format!("initialize: no `protocolVersion` in {answer}")))?.to_string();
        self.channel.negotiated(&protocol);
        self.channel.notify("notifications/initialized", json!({}))?;
        Ok(protocol)
    }

    /// Every page of `tools/list`, following `nextCursor`; at most `MOST_TOOLS` tools and `MOST_DECLARED` bytes of them.
    fn list(&mut self, wait: Duration) -> Result<Vec<Value>, McpError> {
        let (mut tools, mut cursor, mut declared) = (Vec::new(), None::<String>, 0usize);
        for _ in 0..MOST_PAGES {
            let params = match &cursor {
                Some(c) => json!({"cursor": c}),
                None => json!({}),
            };
            let page = self.channel.request("tools/list", params, wait)?;
            let listed = page.get("tools").and_then(Value::as_array)
                .ok_or_else(|| McpError::Protocol(format!("tools/list: no list `tools` in {page:.200}")))?;
            declared += listed.iter().map(|t| t.to_string().len()).sum::<usize>();
            tools.extend(listed.iter().cloned());
            if tools.len() > crate::MOST_TOOLS {
                return Err(McpError::Protocol(format!("tools/list: more than {} tools (a limit of this client)", crate::MOST_TOOLS)));
            }
            if declared > crate::MOST_DECLARED {
                return Err(McpError::Protocol(format!("tools/list: more than {} MiB of tools declared (a limit of this client)",
                                                      crate::MOST_DECLARED >> 20)));
            }
            cursor = page.get("nextCursor").and_then(Value::as_str).map(str::to_string);
            if cursor.is_none() {
                return Ok(tools);
            }
        }
        Err(McpError::Protocol(format!("tools/list: more than {MOST_PAGES} pages (a limit of this client)")))
    }

    /// One call: (the text for the model, whether it is an error). Every failure is said, by the server's name.
    pub(crate) fn call(&mut self, tool: &str, arguments: &Value, wait: Duration) -> (String, bool) {
        let said = |e: McpError| format!("mcp server {}: {e}", self.name);
        if !arguments.is_object() {
            return (said(McpError::Protocol(format!("tools/call {tool}: the arguments must be a JSON object"))), true);
        }
        let (text, is_error) = self.answer(tool, arguments, wait);
        let network: Vec<String> = self.channel.take_contacts().iter().map(Contact::line).collect();
        if network.is_empty() { (text, is_error) } else { (format!("{text}\n{}", network.join("\n")), is_error) }
    }

    /// One call's answer as the text for the model, every failure said by the server's name.
    fn answer(&mut self, tool: &str, arguments: &Value, wait: Duration) -> (String, bool) {
        let said = |e: McpError| format!("mcp server {}: {e}", self.name);
        match self.channel.request("tools/call", json!({"name": tool, "arguments": arguments}), wait) {
            Ok(result) => render::result(&result),
            Err(McpError::Timeout { seconds, .. }) => (format!("{}; the call is ended",
                said(McpError::Timeout { method: format!("tools/call {tool}"), seconds })), true),
            Err(McpError::TooLarge) => (format!("{}; the call tools/call {tool} is ended", said(McpError::TooLarge)), true),
            Err(McpError::Rpc { code, message }) => (format!("mcp server {}: tools/call {tool}: {}", self.name,
                                                             McpError::Rpc { code, message }), true),
            Err(e) => (said(e), true),
        }
    }
}
