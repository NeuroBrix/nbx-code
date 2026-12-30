//! How a session begins: what every session starts (trust, transport, the roots' files, the sandboxed tools), then
//! either a new journal with its header, or a recorded journal continued with the header it has (design page §14).
use super::config::{allow_list, extensions, rules_for, start_proxy, trusted};
use super::tools::{tools_with, Started};
use super::{level_name, session_name, session_started, setup, with_started, Current, Session, Tools};
use crate::args::Options;
use crate::home;
use crate::recorded::Fixed;
use crate::tls::tls_for;
use nibux_api::{HttpTransport, Timeouts};
use nibux_journal::{Journal, Redactor};
use nibux_memory::Catalogue;
use nibux_permissions::Rules;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// What every session starts with, new or continued.
pub(super) struct Base {
    project: PathBuf,
    trust: Value,
    transport: HttpTransport,
    /// The model's `/v1/models` entry (`listed::at_start`), read before the first program.
    entry: crate::listed::Entry,
    allow_record: Option<Value>,
    /// The rules files' (a continued session keeps its header's).
    rules: Rules,
    catalogue: Catalogue,
    tools: Tools,
    redactor: Redactor,
    /// What would travel in clear (`in_clear`).
    in_clear: Vec<String>,
}

impl Base {
    pub(super) fn start(options: &Options, consent: &mut dyn FnMut(&str) -> bool) -> Result<Base, String> {
        let home = home::person()?;
        let project = crate::paths::project()?;
        let trust = trusted(&project, &home, options, consent)?;
        let tls = tls_for(options)?;
        let transport = transport(options)?.with_tls(tls.clone());
        let entry = crate::listed::at_start(options, &transport);      // before the first program starts (`listed`)
        if let Some(why) = entry.as_ref().ok().and_then(|e| crate::calls::refusal(options.model.as_deref().unwrap_or(""), e.as_ref())) {
            return Err(why);                                           // no journal, no program, no task
        }
        let allow = if options.network_proxy { Some(allow_list(&project, &home)?) } else { None };
        // nibux's own MCP connections obey the session's network as a command does (design page §35)
        let gate = allow.clone().map_or(nibux_mcp::Gate::Isolated, nibux_mcp::Gate::Proxy);
        let allow_record = allow.as_ref().map(nibux_proxy::AllowList::to_json);
        let rules = rules_for(&project, &home)?;
        // `trusted` returned: the project is trusted or brings nothing (an untrusted one has stopped the start)
        let (catalogue, mcp, hooks) = extensions(&project, &home, true)?;
        let in_clear = crate::in_clear::warnings(options.base_url.as_deref().unwrap_or(""), options.api_key_file.is_some(), &mcp);
        let proxy = match allow { Some(list) => Some(start_proxy(list)?), None => None };
        // `.nibux/` exists BEFORE the first program starts (MCP servers here, SessionStart hooks next): a long-lived
        // server's mounts are made once, and only an existing `.nibux/` is laid read-only (design page §26)
        Journal::make_dir(&project).map_err(|e| e.to_string())?;
        let started = Started { proxy, mcp: &mcp, reach: nibux_mcp::Reach { tls, gate }, hooks };
        let (tools, redactor) = tools_with(options, options.full_tools, &project, &home, started);
        Ok(Base { project, trust, transport, entry, allow_record, rules, catalogue, tools, redactor, in_clear })
    }

    /// The session around this base, its journal and setup given.
    fn session(self, parts: Begun, options: &Options) -> Session {
        let Base { project, transport, catalogue, mut tools, redactor, in_clear, .. } = self;
        let mcp_refused = tools.mcp.refused().to_vec();
        let mcp_remote = tools.mcp.remote().iter().filter(|c| c.allowed).cloned().collect();
        let mcp_overridden = tools.mcp.overridden().to_vec();
        tools.catalogue = Some(catalogue);
        let children = crate::resume::children_of(&project, &parts.name);
        Session { transport, tools, journal: parts.journal, setup: parts.setup, rules: parts.rules, level: level_name(options.level),
                  mcp_refused, mcp_remote, mcp_overridden, in_clear, project, name: parts.name, header: parts.header, redactor, children,
                  recorded: parts.recorded, current: parts.current, calls: parts.calls }
    }
}

/// The transport to the model's server, with the session's waits and key.
fn transport(options: &Options) -> Result<HttpTransport, String> {
    let key = match &options.api_key_file {
        Some(file) => Some(std::fs::read_to_string(file).map_err(|e| format!("{file}: {e}"))?.trim().to_string()),
        None => None,
    };
    let timeouts = Timeouts { connect: Duration::from_secs(10), first_byte: Duration::from_secs(options.wait_first),
                              between_bytes: Duration::from_secs(options.wait_between) };
    HttpTransport::new(options.base_url.as_deref().unwrap_or(""), key, timeouts).map_err(|e| e.to_string())
}

/// What differs between a new session and a continued one.
struct Begun {
    journal: Journal,
    name: String,
    header: Value,
    setup: nibux_context::Setup,
    rules: Rules,
    recorded: Current,
    current: Current,
    calls: nibux_loop::Calls,
}

/// A new session: the rules files read, the SessionStart hooks run, the effort resolved, the header written.
pub(super) fn new(base: Base, options: &Options) -> Result<Session, String> {
    let rules = base.rules.clone();
    let started = session_started(&base.tools.hooks)?;
    let effort = crate::effort::resolve(options, Some(&base.entry));
    effort.note.iter().for_each(|note| eprintln!("nibux: {note}"));
    let calls = crate::calls::resolve(options, &base.entry);
    let mut fixed = Fixed::new(options);
    fixed.sampling.thinking = effort.thinking;
    let setup = with_started(setup(options, &base.catalogue, fixed), &started);
    let mut header = header(&base, options, &rules, &started, calls.calls);
    header["calls_from"] = json!(calls.from);
    if options.accept_slow {
        header["accept_slow"] = json!(true);                // the consent given before: the replay reads it here
    }
    if let (Some(header), Value::Object(fixed)) = (header.as_object_mut(), fixed.header()) {
        header.extend(fixed);
    }
    if let Some(from) = effort.from {
        header["effort_param_from"] = json!(from);
    }
    let name = session_name(&base.project);
    let journal = Journal::create(&base.project, &name, header.clone(), base.redactor.clone()).map_err(|e| e.to_string())?;
    let recorded = Current { model: options.model.clone().unwrap_or_default(), thinking: fixed.sampling.thinking,
                             accept_slow: options.accept_slow };
    Ok(base.session(Begun { journal, name, header, setup, rules, current: recorded.clone(), recorded, calls: calls.calls }, options))
}

/// What a new session's header records (the fixed part, `Fixed::header`, is added after); `calls` as resolved
/// (`calls::resolve`).
fn header(base: &Base, options: &Options, rules: &Rules, started: &[String], calls: nibux_loop::Calls) -> Value {
    let calls = crate::calls::name(calls);
    json!({"nibux": env!("CARGO_PKG_VERSION"), "level": level_name(options.level), "approve": options.mode.name(), "calls": calls,
           "plan": options.plan, "context_tokens": options.context_tokens,
           "model": options.model, "base_url": options.base_url, "rules": rules.to_json(),
           "tools": if options.full_tools { "full" } else { "minimal" },
           "network": if options.network_proxy { "proxy" } else { "none" }, "allow": base.allow_record,
           "read": options.read.iter().map(|f| f.display().to_string()).collect::<Vec<_>>(),
           "instructions": base.catalogue.record(), "mcp": base.tools.mcp.record(),
           "hooks": base.tools.hooks.record(), "trust": base.trust, "session_start": started,
           "tls": crate::tls::recorded(options), "proxy": crate::proxied::recorded(options), "settings": options.origins})
}

/// A recorded session continued on its journal: the rules, the SessionStart hooks' words and what the header fixes
/// are the header's (the hooks are not run again), so `verify` replays the whole journal under one header. A model
/// or an effort given on the command line is the switch in force.
pub(super) fn resumed(base: Base, options: &Options, path: &Path) -> Result<Session, String> {
    let events = Journal::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let header = events[0].data["header"].clone();
    let name = events[0].data["session"].as_str().unwrap_or_default().to_string();
    let rules = Rules::from_json(&header["rules"])?;
    let started: Vec<String> = header["session_start"].as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_string).collect();
    let fixed = Fixed::recorded(&header)?;
    let setup = with_started(setup(options, &base.catalogue, fixed), &started);
    let accept_slow = header["accept_slow"] == true;
    let recorded = Current { model: header["model"].as_str().unwrap_or_default().to_string(), thinking: fixed.sampling.thinking, accept_slow };
    let current = Current { model: options.model.clone().unwrap_or_default(), thinking: switched_thinking(options, &base, &recorded),
                            accept_slow: accept_slow || options.accept_slow };
    let journal = Journal::open(path, base.redactor.clone()).map_err(|e| format!("{}: {e}", path.display()))?;
    let calls = crate::calls::recorded(&header);
    Ok(base.session(Begun { journal, name, header, setup, rules, recorded, current, calls }, options))
}

/// The thinking of a continued session: the header's, unless an effort was given on the command line.
fn switched_thinking(options: &Options, base: &Base, recorded: &Current) -> Option<nibux_api::Thinking> {
    if !crate::resume::flagged(options, "effort") && !crate::resume::flagged(options, "effort_param") {
        return recorded.thinking;
    }
    let effort = crate::effort::resolve(options, Some(&base.entry));
    effort.note.iter().for_each(|note| eprintln!("nibux: {note}"));
    effort.thinking
}
