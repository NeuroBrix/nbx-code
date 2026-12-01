//! One session: the bricks assembled for `exec`, and for `verify`.
use crate::args::{Options, View};
use crate::home;
use crate::tls::tls_for;
use crate::subagents::{Parent, SharedAsker, WithAgents};
use std::cell::RefCell;
use nibux_api::{Cancel, HttpTransport, Timeouts};
use nibux_context::{PlanShown, RepeatBy, RepeatRule, Setup};
use nibux_journal::{Journal, Redactor};
use nibux_memory::{Catalogue, Invocation, Plugin, Scope};
use nibux_loop::{verify as verify_journal, Asker, Limits, LoopEvent, Outcome, Parts, ToolRunner, ToolSpecView};
use nibux_hooks::{Answer, Hook, Hooks};
use nibux_mcp::{Config as McpConfig, Entry as McpEntry, Servers, Spec as McpSpec, Timeouts as McpTimeouts};
use nibux_permissions::{Effect, Mode, Rule, Rules, Verdict};
use nibux_sandbox::{Level, Network, Policy};
use nibux_tools::{SubjectKind, ToolSet};
use nibux_trust::{Inventory, Status, Store};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const INSTRUCTIONS: &str = "You are NBX Code, a coding agent working in the user's project directory. Use the tools to \
read, change and run things; keep a plan with the plan tool for a task of several steps; when the task is done, answer \
in plain text what you did. A tool result that starts with an error tells you what to change.";

/// The real tools behind the loop's seam: our tool set, the session's MCP servers' tools after them (design page §26),
/// the instruction files (§25, §27: a folder's memory and the scoped rules a file tool's path reaches first, appended
/// to that call's result; the `skill` tool), and the proxy when the network goes through one: the connections a call
/// made are appended to its result (§22) — the journal, the model and the view all see them.
pub(crate) struct Tools {
    set: ToolSet,
    /// How a set of this session's kind is made at another root (a subagent's, design page §30).
    maker: SetMaker,
    proxy: Option<nibux_proxy::Proxy>,
    mcp: Servers,
    catalogue: Option<Catalogue>,
    /// The hooks (§28): before a call (a block is an error result), after it (lines appended), on a task.
    hooks: Hooks,
}

/// The session's sandbox policy and tool kind: a fresh set at the parent's root or a worktree's.
pub(crate) struct SetMaker {
    policy: Policy,
    env: Vec<(String, String)>,
    limit: Duration,
    full: bool,
}

impl SetMaker {
    fn at(&self, root: &Path) -> ToolSet {
        let policy = Policy { project: root.canonicalize().unwrap_or_else(|_| root.to_path_buf()), ..self.policy.clone() };
        if self.full { ToolSet::full(policy, self.env.clone(), self.limit) } else { ToolSet::minimal(policy, self.env.clone(), self.limit) }
    }
}

impl Tools {
    /// Run `inner` as this session's child would see its tools: a fresh set at `root` and the instruction files with
    /// nothing given yet, the MCP servers, hooks and proxy shared; the parent's set and files are put back after.
    pub(crate) fn as_child<T>(&mut self, root: &Path, inner: impl FnOnce(&mut Tools) -> T) -> T {
        let mut set = self.maker.at(root);
        let mut catalogue = self.catalogue.as_ref().map(Catalogue::unseen);
        std::mem::swap(&mut self.set, &mut set);
        std::mem::swap(&mut self.catalogue, &mut catalogue);
        let out = inner(self);
        std::mem::swap(&mut self.set, &mut set);
        std::mem::swap(&mut self.catalogue, &mut catalogue);
        out
    }

    /// The session's subagents (design page §30).
    pub(crate) fn agents(&self) -> &[nibux_memory::Subagent] {
        self.catalogue.as_ref().map_or(&[], |c| c.agents.as_slice())
    }

    /// The instruction files a call's path reaches for the first time, as a last part of its result.
    fn instructions_for(&mut self, name: &str, arguments: &Value) -> Option<String> {
        let catalogue = self.catalogue.as_mut()?;
        let key = self.set.specs().into_iter().find(|s| s.name == name)
            .and_then(|s| s.subject.filter(|(_, kind)| *kind == SubjectKind::Path).map(|(key, _)| key))?;
        catalogue.on_path(arguments[key].as_str()?)
    }

    /// The `skill` tool's answer (§27).
    fn skill(&self, arguments: &Value) -> (String, bool) {
        match (self.catalogue.as_ref(), arguments["name"].as_str()) {
            (Some(catalogue), Some(skill)) => catalogue.skill_text(skill).map_or_else(|why| (format!("error: {why}"), true), |t| (t, false)),
            _ => ("error: the skill tool takes {\"name\": <a skill's name>}".to_string(), true),
        }
    }

    /// A call to our set or to an MCP server, with the instruction files its path reaches.
    fn answer(&mut self, name: &str, arguments: &Value) -> (String, bool) {
        if let Some(answered) = self.mcp.call(name, arguments) {
            return answered;
        }
        let result = self.set.run(name, arguments);
        let mut output = result.output;
        if !result.is_error {
            if let Some(text) = self.instructions_for(name, arguments) {
                output.push_str("\n\n");
                output.push_str(&text);
            }
        }
        (output, result.is_error)
    }
}

impl ToolRunner for Tools {
    fn specs(&self) -> Vec<ToolSpecView> {
        let own = self.set.specs().into_iter().map(|s| ToolSpecView { name: s.name.to_string(), description: s.description.to_string(),
                                                                       parameters: s.parameters, effect: s.effect,
                                                                       subject: s.subject.map(|(key, kind)| (key.to_string(), kind)) });
        let mcp = self.mcp.tools().iter().map(|t| ToolSpecView { name: t.name.clone(), description: t.description.clone(),
                                                                  parameters: t.input_schema.clone(), effect: t.effect, subject: None });
        let skill = self.catalogue.as_ref().filter(|c| !c.skills.is_empty()).map(|_| skill_spec());
        own.chain(mcp).chain(skill).collect()
    }
    fn run(&mut self, name: &str, arguments: &Value) -> (String, bool) {
        self.hooked(name, arguments, |tools| if name == SKILL_TOOL { tools.skill(arguments) } else { tools.answer(name, arguments) })
    }
}

impl Tools {
    /// One call between the hooks (§28): `inner` answers it unless a pre hook blocks it; the post hooks' lines and the
    /// proxy's connections are appended to its result.
    pub(crate) fn hooked(&mut self, name: &str, arguments: &Value, inner: impl FnOnce(&mut Tools) -> (String, bool)) -> (String, bool) {
        let notes = match self.hooks.pre_tool(name, arguments) {
            Answer::Block(why) => return (format!("error: a hook blocked this call: {why}"), true),
            Answer::Go(lines) => lines,
        };
        let (mut output, is_error) = inner(self);
        let after = self.hooks.post_tool(name, arguments, &output);
        for line in notes.iter().chain(&after) {
            output.push('\n');
            output.push_str(line);
        }
        if let Some(proxy) = &self.proxy {
            std::thread::sleep(Duration::from_millis(50));              // a connection's record lands as it closes
            for event in proxy.take_events() {
                output.push('\n');
                output.push_str(&event.line());
            }
        }
        (output, is_error)
    }
}

/// The model's way to a skill (design page §27): declared when the session has skills; it reads only.
const SKILL_TOOL: &str = "skill";

fn skill_spec() -> ToolSpecView {
    ToolSpecView { name: SKILL_TOOL.to_string(),
                   description: "Read a skill's instructions by its name (the skills are listed in the system message), then follow them.".to_string(),
                   parameters: json!({"type": "object", "properties": {"name": {"type": "string"}}, "required": ["name"]}),
                   effect: Effect::ReadsOnly, subject: None }
}

/// The allow rules a command's `allowed-tools` (`tool` or `tool(pattern)`) adds for its task (design page §27).
fn command_rules(invocation: &Invocation) -> Rules {
    let source = format!("command /{} allowed-tools", invocation.name);
    Rules(invocation.allowed_tools.iter().enumerate().map(|(index, item)| {
        let (tool, pattern) = match item.split_once('(') {
            Some((tool, rest)) => (tool.trim(), rest.trim_end_matches(')').trim()),
            None => (item.trim(), "*"),
        };
        Rule { tool: tool.to_string(), pattern: pattern.to_string(), verdict: Verdict::Allow, source: source.clone(), index }
    }).collect())
}

/// How many times a Stop hook may send the model back for one task (design page §31).
const STOP_ROUNDS: u32 = 3;

/// A task ready for the loop: its text, its rules and model, and what its event records of how it was made (§27, §31).
struct Prepared {
    text: String,
    rules: Rules,
    model: String,
    invoked: Value,
}

impl Prepared {
    /// The task a Stop hook sends back (§31): the hook's words, the same rules and model; recorded with `stop_round`.
    fn continued(&self, why: &str, round: u32) -> Prepared {
        let mut invoked = if self.invoked.is_null() { json!({"name": "stop hook", "rules": [], "model": self.model}) } else { self.invoked.clone() };
        invoked["stop_round"] = json!(round);
        Prepared { text: format!("A Stop hook says the task is not finished:\n{why}"), rules: self.rules.clone(), model: self.model.clone(), invoked }
    }
}

/// The SessionStart hooks, run once (§31): the lines they said, or the session refused by name.
fn session_started(hooks: &Hooks) -> Result<Vec<String>, String> {
    match hooks.session_start() {
        Answer::Block(why) => Err(format!("a SessionStart hook refused the session: {why}")),
        Answer::Go(lines) => Ok(lines),
    }
}

/// The setup with what the SessionStart hooks said (from them at the start; from the header in `verify`).
fn with_started(mut setup: Setup, lines: &[String]) -> Setup {
    if !lines.is_empty() {
        let said = format!("SessionStart hooks said:\n{}", lines.join("\n"));
        setup.memory = Some(match setup.memory.take() {
            Some(memory) => format!("{memory}\n\n{said}"),
            None => said,
        });
    }
    setup
}

/// Nobody is there: a call that asks is answered no.
struct NoHuman;

impl Asker for NoHuman {
    fn ask(&mut self, _tool: &str, _arguments: &str, _rule: &str) -> bool {
        false
    }
}

fn level_name(level: Level) -> &'static str {
    match level {
        Level::ReadOnly => "read-only",
        Level::Project => "project",
    }
}

/// The setup of a session. `plan_shown`: a new session shows the plan in its tool's result; a recorded one replays
/// with the placement its header records (a header without it was written with the plan in the system message).
/// The repeat rule the same way: a new session runs `RepeatRule::NEW`; a recorded one, what its header says.
fn setup(options: &Options, catalogue: &Catalogue, plan_shown: PlanShown, repeat: RepeatRule) -> Setup {
    Setup { instructions: INSTRUCTIONS.to_string(), memory: catalogue.system_text(),
            tools: Vec::new(), budget_tokens: options.context_tokens, reply_tokens: u64::from(options.max_tokens), keeps_plan: options.plan,
            plan_shown, repeat }
}

fn limits(options: &Options) -> Limits {
    Limits { max_tokens: options.max_tokens, max_turns: options.max_turns }
}

/// The instruction files of the two roots (design page §25); what was refused or is to be renamed is said to the person
/// on standard error (standard output keeps its JSON lines), and recorded in the header.
fn instruction_files(home: &Path, project: &Path) -> Catalogue {
    let catalogue = Catalogue::load(home, project);
    for line in catalogue.notes.iter().chain(&catalogue.refusals).chain(&catalogue.shadowed) {
        eprintln!("nibux: {line}");
    }
    catalogue
}

/// A configuration file's text, `None` when there is none. One under the project's `.nibux/` is read only where the
/// trust's inventory followed it: a link leaving the project is refused by name (§29, review finding B13-2). The person's own
/// under `~/.nibux/` is read as it is.
fn config_text(project: &Path, file: &Path) -> Result<Option<String>, String> {
    if file.starts_with(project.join(".nibux")) {
        return nibux_trust::read_inside(project, file);
    }
    match std::fs::read_to_string(file) {
        Ok(text) => Ok(Some(text)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("{}: {e}", file.display())),
    }
}

/// The fine permission rules (design page §15): the user's file, then the project's; both optional; a file that is
/// not of the rules' shape stops the session by name.
fn rules_for(project: &Path, home: &Path) -> Result<Rules, String> {
    let mut rules = Rules::none();
    for file in [home.join(".nibux").join("rules.json"), project.join(".nibux").join("rules.json")] {
        if let Some(text) = config_text(project, &file)? {
            rules = rules.then(Rules::parse(&text, &file.display().to_string())?);
        }
    }
    Ok(rules)
}

/// The allow-list (design page §22): the user's file, then the project's; both optional; a malformed one stops the
/// session by name.
pub(crate) fn allow_list(project: &Path, home: &Path) -> Result<nibux_proxy::AllowList, String> {
    let mut list = nibux_proxy::AllowList::none();
    for file in [home.join(".nibux").join("network.json"), project.join(".nibux").join("network.json")] {
        if let Some(text) = config_text(project, &file)? {
            list = list.then(nibux_proxy::AllowList::parse(&text, &file.display().to_string())?);
        }
    }
    Ok(list)
}

/// The session's proxy, when `--network proxy`: listening on 127.0.0.1 and on a socket of its own under /tmp (a
/// Unix socket's path must stay short), the nibux binary itself as the Linux sandbox's bridge.
fn start_proxy(allow: nibux_proxy::AllowList) -> Result<(nibux_proxy::Proxy, nibux_sandbox::ProxyPlace), String> {
    let socket = std::path::PathBuf::from(format!("/tmp/nibux-proxy-{}.sock", std::process::id()));
    let proxy = nibux_proxy::Proxy::start(allow, &socket).map_err(|e| format!("the network proxy could not start: {e}"))?;
    let bridge = std::env::current_exe().map_err(|e| format!("the bridge's binary: {e}"))?;
    let place = nibux_sandbox::ProxyPlace { port: proxy.port, socket, bridge };
    Ok((proxy, place))
}

/// Whether the project's `.nibux/` may be used (design page §29): nothing to trust, already trusted for this content,
/// accepted by `--trust-project` for this run, or accepted by the person now (kept in `~/.nibux/trusted.json`);
/// otherwise the session is refused by name with the list of what would have been used. The record for the header.
fn trusted(project: &Path, home: &Path, options: &Options, consent: &mut dyn FnMut(&str) -> bool) -> Result<Value, String> {
    let inventory = Inventory::of(project)?;
    let mut store = Store::load(home)?;
    let status = store.status(project, &inventory);
    let mut record = json!({"status": status.name(), "fingerprint": inventory.fingerprint});
    if matches!(status, Status::Nothing | Status::Trusted) {
        return Ok(record);
    }
    let why = match &status {
        Status::Changed { was } => format!("this project's .nibux/ changed since you trusted it ({was}); it now brings:"),
        _ => "this project's .nibux/ brings what nibux would use (run, obey or allow):".to_string(),
    };
    let shown = format!("{why}\n{}", inventory.shown());
    let question = format!("{shown}Trust this project's .nibux/? [y/N]");     // asked by chat; exec asks nobody
    if options.trust_project {
        record["accepted"] = json!("--trust-project (this run only)");
    } else if consent(&question) {
        store.trust(project, &inventory)?;
        record["accepted"] = json!("asked: yes (kept in ~/.nibux/trusted.json)");
    } else {
        return Err(format!("{shown}not trusted: the session does not start and nothing of this .nibux/ is used; \
                            read it, then answer y in `nibux chat`, or give --trust-project to `nibux exec` or `nibux chat` for that run only"));
    }
    Ok(record)
}

/// What extends a session (§25, §26, §28): the instruction files; the MCP servers, the person's, the project's, then
/// each plugin's (named `<plugin>-<server>`); the hooks, the person's, the project's, then each plugin's. A malformed
/// file stops the session by name.
fn extensions(project: &Path, home: &Path) -> Result<(Catalogue, McpConfig, Vec<Hook>), String> {
    let catalogue = instruction_files(home, project);
    let mut mcp = mcp_config(project, home)?;
    let mut hook_files = vec![(home.join(".nibux").join("hooks.json"), None), (project.join(".nibux").join("hooks.json"), None)];
    for plugin in &catalogue.plugins {
        if let Some(file) = &plugin.mcp {
            mcp = mcp.then_plugin(&plugin.name, plugin.found_in == Scope::User, plugin_servers(project, plugin, file)?);
        }
        if let Some(file) = &plugin.hooks {
            hook_files.push((file.clone(), Some(plugin.root.clone())));
        }
    }
    let hooks = hooks_from(project, &hook_files)?;
    Ok((catalogue, mcp, hooks))
}

/// A plugin's MCP servers (named after it by `then_plugin`), `${NIBUX_PLUGIN_ROOT}` in a command or its arguments
/// replaced by its folder.
fn plugin_servers(project: &Path, plugin: &Plugin, file: &Path) -> Result<Vec<McpEntry>, String> {
    let text = config_text(project, file)?.ok_or_else(|| format!("{}: no longer there", file.display()))?;
    let root = plugin.root.display().to_string();
    let fill = |s: &mut String| *s = s.replace("${NIBUX_PLUGIN_ROOT}", &root);
    Ok(McpConfig::parse(&text, &file.display().to_string())?.into_iter().map(|mut entry| {
        if let McpSpec::Stdio { command, args, .. } = &mut entry.spec {
            fill(command);
            args.iter_mut().for_each(fill);
        }
        entry
    }).collect())
}

/// The hooks of these files (a plugin's with its folder); a missing file is none, a malformed one a refusal.
fn hooks_from(project: &Path, files: &[(PathBuf, Option<PathBuf>)]) -> Result<Vec<Hook>, String> {
    let mut hooks = Vec::new();
    for (file, plugin_root) in files {
        if let Some(text) = config_text(project, file)? {
            hooks.extend(nibux_hooks::parse(&text, &file.display().to_string(), plugin_root.as_deref())?);
        }
    }
    Ok(hooks)
}

/// The MCP servers declared (design page §26): the user's file, then the project's, a project entry replacing a
/// user entry of the same name; both optional; a malformed one stops the session by name.
fn mcp_config(project: &Path, home: &Path) -> Result<McpConfig, String> {
    let mut config = McpConfig::none();
    for (file, persons) in [(home.join(".nibux").join("mcp.json"), true), (project.join(".nibux").join("mcp.json"), false)] {
        if let Some(text) = config_text(project, &file)? {
            let entries = McpConfig::parse(&text, &file.display().to_string())?;
            config = if persons { config.then_persons(entries) } else { config.then(entries) };
        }
    }
    Ok(config)
}

/// How long an MCP server may take: each message of its start, and one call (the tools' own limit).
const MCP_TIMEOUTS: McpTimeouts = McpTimeouts { start: Duration::from_secs(30), call: Duration::from_secs(120) };

/// The tools of a replay: no MCP server is started and no hook runs (`verify` runs nothing).
fn tools_for(options: &Options, full: bool, project: &Path, home: &Path) -> (Tools, Redactor) {
    let started = Started { proxy: None, mcp: &McpConfig::none(), reach: nibux_mcp::Reach::default(), hooks: Vec::new() };
    tools_with(options, full, project, home, started)
}

/// What a session starts besides its tools: the proxy, the MCP servers (and how an HTTP one is reached), the hooks.
struct Started<'a> {
    proxy: Option<(nibux_proxy::Proxy, nibux_sandbox::ProxyPlace)>,
    mcp: &'a McpConfig,
    reach: nibux_mcp::Reach,
    hooks: Vec<Hook>,
}

fn tools_with(options: &Options, full: bool, project: &Path, home: &Path, started: Started) -> (Tools, Redactor) {
    let Started { proxy, mcp, reach, hooks } = started;
    let mut policy = Policy::new(project, home, options.level, Network::Isolated).with_opened(&options.read);
    let proxy = proxy.map(|(running, place)| {
        policy = policy.clone().with_proxy(place);
        running
    });
    let env: Vec<(String, String)> = std::env::vars().collect();
    let servers = Servers::start(mcp, &policy, &env, &reach, MCP_TIMEOUTS);    // confined by the session's policy, as a command is
    let mut stripped: Vec<(String, String)> = env.iter().filter(|(name, _)| policy.strips(name)).cloned().collect();
    stripped.extend(servers.stripped());
    let limit = Duration::from_secs(120);
    let hooks = Hooks::new(hooks, policy.clone(), env.clone());    // confined by the session's policy, as a command is
    let maker = SetMaker { policy: policy.clone(), env, limit, full };
    let set = maker.at(project);
    (Tools { set, maker, proxy, mcp: servers, catalogue: None, hooks }, Redactor::new(stripped))
}

/// The MCP tools a header recorded, as the loop sees them: their names and their effect, no server started.
fn recorded_mcp(header: &Value) -> Vec<ToolSpecView> {
    nibux_mcp::recorded_tools(&header["mcp"]).into_iter()
        .map(|name| ToolSpecView { name, description: String::new(), parameters: json!({}), effect: nibux_mcp::EFFECT, subject: None })
        .collect()
}

/// Everything a session runs with, assembled once: the sandboxed tools, the transport, the new journal.
pub(crate) struct Session {
    pub(crate) transport: HttpTransport,
    tools: Tools,
    pub(crate) journal: Journal,
    setup: Setup,
    rules: Rules,
    pub(crate) level: &'static str,
    /// What was refused of the MCP servers at start: (server, why) — said by the front door, kept in the header.
    pub(crate) mcp_refused: Vec<(String, String)>,
    /// The hosts not on this machine the MCP servers reached at start, one line each on the screen (review finding M9-1).
    pub(crate) mcp_remote: Vec<nibux_mcp::Contact>,
    /// What a subagent's child takes of the session (design page §30): its project, name, header and redactor, and
    /// how many children it has started.
    project: PathBuf,
    name: String,
    header: Value,
    redactor: Redactor,
    children: u32,
}

impl Session {
    /// `consent`: asks the person whether to trust the project's `.nibux/` (design page §29); `exec` has nobody to ask.
    pub(crate) fn open(options: &Options, consent: &mut dyn FnMut(&str) -> bool) -> Result<Session, String> {
        let home = home::from_user_database()?;
        let project = std::env::current_dir().and_then(|d| d.canonicalize()).map_err(|e| format!("the project directory: {e}"))?;
        let trust = trusted(&project, &home, options, consent)?;
        let key = match &options.api_key_file {
            Some(file) => Some(std::fs::read_to_string(file).map_err(|e| format!("{file}: {e}"))?.trim().to_string()),
            None => None,
        };
        let timeouts = Timeouts { connect: Duration::from_secs(10), first_byte: Duration::from_secs(options.wait_first),
                                  between_bytes: Duration::from_secs(options.wait_between) };
        let tls = tls_for(options);
        let transport = HttpTransport::new(options.base_url.as_deref().unwrap_or(""), key, timeouts).map_err(|e| e.to_string())?
            .with_tls(tls.clone());
        let allow = if options.network_proxy { Some(allow_list(&project, &home)?) } else { None };
        // nibux's own MCP connections obey the session's network as a command does (review finding M9-1, design page §35)
        let gate = allow.clone().map_or(nibux_mcp::Gate::Isolated, nibux_mcp::Gate::Proxy);
        let allow_record = allow.as_ref().map(nibux_proxy::AllowList::to_json);
        let rules = rules_for(&project, &home)?;
        let (catalogue, mcp, hooks) = extensions(&project, &home)?;
        let proxy = match allow { Some(list) => Some(start_proxy(list)?), None => None };
        // `.nibux/` exists BEFORE the first program starts (MCP servers here, SessionStart hooks next): a long-lived
        // server's mounts are made once, and only an existing `.nibux/` is laid read-only (review finding B9-1, design page §26)
        Journal::make_dir(&project).map_err(|e| e.to_string())?;
        let started = Started { proxy, mcp: &mcp, reach: nibux_mcp::Reach { tls, gate }, hooks };
        let (mut tools, redactor) = tools_with(options, options.full_tools, &project, &home, started);
        let mcp_refused = tools.mcp.refused().to_vec();
        let mcp_remote = tools.mcp.remote().iter().filter(|c| c.allowed).cloned().collect();
        let started = session_started(&tools.hooks)?;
        let setup = with_started(setup(options, &catalogue, PlanShown::InResult, RepeatRule::NEW), &started);
        let level = level_name(options.level);
        let calls = if options.calls == nibux_loop::Calls::Required { "required" } else { "auto" };
        let header = json!({"nibux": env!("CARGO_PKG_VERSION"), "level": level, "approve": options.mode.name(), "calls": calls,
                            "plan": options.plan, "plan_shown": "result", "repeat_by": "value", "repeat_cycle": RepeatRule::NEW.longest_cycle, "context_tokens": options.context_tokens,
                            "model": options.model, "base_url": options.base_url, "rules": rules.to_json(),
                            "tools": if options.full_tools { "full" } else { "minimal" },
                            "network": if options.network_proxy { "proxy" } else { "none" }, "allow": allow_record,
                            "read": options.read.iter().map(|f| f.display().to_string()).collect::<Vec<_>>(),
                            "instructions": catalogue.record(), "mcp": tools.mcp.record(),
                            "hooks": tools.hooks.record(), "trust": trust, "session_start": started,
                            "tls": crate::tls::recorded(options)});
        tools.catalogue = Some(catalogue);
        let name = session_name();
        let journal = Journal::create(&project, &name, header.clone(), redactor.clone()).map_err(|e| e.to_string())?;
        Ok(Session { transport, tools, journal, setup, rules, level, mcp_refused, mcp_remote, project, name, header, redactor,
                     children: 0 })
    }

    /// What stops the session's stdio MCP servers from another thread (a second Ctrl-C in chat, review finding M9-4).
    pub(crate) fn mcp_stopper(&self) -> nibux_mcp::Stopper {
        self.tools.mcp.stopper()
    }

    /// One message of the human, run to its end on this session's journal.
    /// `cancel`: a handle the front door may use to stop the task (Ctrl-C in chat).
    /// When it ends done, the Stop hooks (§31) may send the model back, at most `STOP_ROUNDS` times.
    pub(crate) fn run(&mut self, task: &str, options: &Options, cancel: Cancel, asker: &mut dyn Asker, on_event: &mut dyn FnMut(&LoopEvent)) -> Outcome {
        let first = match self.prepare(task, options) {
            Ok(prepared) => prepared,
            Err(why) => return Outcome::Failed(why),
        };
        let mut outcome = self.run_prepared(&first, options, cancel.clone(), &mut *asker, &mut *on_event);
        for round in 1..=STOP_ROUNDS + 1 {
            let Outcome::Done(answer) = &outcome else { return outcome };
            let why = match self.tools.hooks.stop(answer) {
                Answer::Go(lines) => {
                    lines.iter().for_each(|line| eprintln!("nibux: {line}"));
                    return outcome;
                }
                Answer::Block(why) => why,
            };
            if round > STOP_ROUNDS {
                return Outcome::Failed(format!("a Stop hook sent the model back {STOP_ROUNDS} times and still says the task is not \
                                                finished ({why}): the task ends here"));
            }
            outcome = self.run_prepared(&first.continued(&why, round), options, cancel.clone(), &mut *asker, &mut *on_event);
        }
        outcome
    }

    /// A task as the loop will run it: the prompt hooks' additions, and what a `/<name>` stands for (§27).
    fn prepare(&self, task: &str, options: &Options) -> Result<Prepared, String> {
        let added = match self.tools.hooks.prompt(task) {
            Answer::Block(why) => return Err(format!("a hook refused the task: {why}")),
            Answer::Go(lines) => lines,
        };
        let model = options.model.clone().unwrap_or_default();
        let (text, rules, model, invoked) = match self.tools.catalogue.as_ref().and_then(|c| c.invoke(task)) {
            None => (task.to_string(), self.rules.clone(), model, Value::Null),
            Some(Err(why)) => return Err(why),
            Some(Ok(invocation)) => {
                let added = command_rules(&invocation);
                let model = invocation.model.clone().unwrap_or(model);
                let invoked = json!({"name": invocation.name, "rules": added.to_json(), "model": model});
                (invocation.text, self.rules.clone().then(added), model, invoked)
            }
        };
        let text = if added.is_empty() { text } else { format!("{text}\n\n{}", added.join("\n")) };
        Ok(Prepared { text, rules, model, invoked })
    }

    /// One prepared task run on this session's journal, with the `agent` tool beside the session's tools (§30).
    fn run_prepared(&mut self, task: &Prepared, options: &Options, cancel: Cancel, asker: &mut dyn Asker,
                    on_event: &mut dyn FnMut(&LoopEvent)) -> Outcome {
        let asker = RefCell::new(asker);
        let parent = Parent { project: &self.project, session: &self.name, journal: self.journal.path().to_path_buf(), header: &self.header,
                              redactor: &self.redactor, transport: &self.transport, asker: &asker, setup: self.setup.clone(), mode: options.mode,
                              rules: task.rules.clone(), model: task.model.clone(), limits: limits(options), calls: options.calls, cancel: cancel.clone(),
                              children: &mut self.children };
        let mut tools = WithAgents { tools: &mut self.tools, parent };
        let mut shared = SharedAsker(&asker);
        let mut parts = Parts { journal: &mut self.journal, transport: &self.transport, tools: &mut tools, asker: &mut shared, setup: self.setup.clone(),
                                mode: options.mode, rules: task.rules.clone(), model: task.model.clone(), limits: limits(options), calls: options.calls,
                                cancel };
        nibux_loop::run_invoked(&task.text, &task.invoked, &mut parts, on_event)
    }
}

/// A host not on this machine an MCP server reached at start, as the screen says it.
pub(crate) fn remote_line(contact: &nibux_mcp::Contact) -> String {
    format!("mcp server {}: reached {}:{}, a host not on this machine (allowed by the network's allow-list)",
            contact.server, contact.host, contact.port)
}

pub(crate) fn exec(options: &Options) -> Result<u8, String> {
    let mut session = Session::open(options, &mut |_| false)?;          // nobody to ask: --trust-project or a refusal
    let (level, mode, text) = (session.level, options.mode, options.view == View::Text);
    let mut screen = nibux_view::Screen::new(crate::chat::theme(options), crate::chat::width());
    if text {
        println!("{}", screen.banner(options.model.as_deref().unwrap_or(""), crate::args::server_place(options.base_url.as_deref().unwrap_or("")), level));
    }
    for (server, why) in &session.mcp_refused {                 // a server that failed at start: said, the session goes on
        if text {
            println!("{why}");
        } else {
            println!("{}", json!({"event": "mcp", "server": server, "refused": why, "level": level}));
        }
    }
    for contact in &session.mcp_remote {                        // a host not on this machine, reached: said (review finding M9-1)
        if text {
            println!("{}", remote_line(contact));
        } else {
            println!("{}", json!({"event": "mcp", "server": contact.server, "remote": format!("{}:{}", contact.host, contact.port),
                                  "allowed": true, "level": level}));
        }
    }
    if text {
        print!("{}", screen.request(&options.subject));
    }
    let outcome = session.run(&options.subject, options, Cancel::new(), &mut NoHuman, &mut |event| {
        if text {
            print!("{}", screen.event(event));
            let _ = std::io::Write::flush(&mut std::io::stdout());
        } else if !matches!(event, LoopEvent::Turn { .. }) {
            println!("{}", line(event, level, mode));        // the JSON lines are unchanged: no turn line in them
        }
    });
    let (code, mut end) = ending(&outcome);
    if text {
        print!("{}", screen.ended(&outcome));
        eprintln!("session: {}", session.journal.path().display());
        return Ok(code);
    }
    end["event"] = json!("end");
    end["level"] = json!(level);
    end["session"] = json!(session.journal.path().display().to_string());
    println!("{end}");
    Ok(code)
}

/// One event of the loop as a JSON line. A refusal for lack of a human says which option would allow the call.
fn line(event: &LoopEvent, level: &str, mode: Mode) -> Value {
    let mut line = match event {
        LoopEvent::Text(text) => json!({"event": "text", "text": text}),
        LoopEvent::Calling { tool, arguments } => json!({"event": "call", "tool": tool, "arguments": arguments}),
        LoopEvent::Decided { tool, verdict, rule } => {
            let mut decided = json!({"event": "decision", "tool": tool, "verdict": verdict, "rule": rule});
            if *verdict == "ask" {
                decided["note"] = json!(format!("no human is here to answer (mode {}): --approve free would allow it", mode.name()));
            }
            decided
        }
        LoopEvent::Result { tool, is_error, output } => json!({"event": "result", "tool": tool, "is_error": is_error, "output": output}),
        LoopEvent::Compacted { summary_tokens } => json!({"event": "compacted", "summary_tokens": summary_tokens}),
        LoopEvent::Turn { number, .. } => json!({"event": "turn", "number": number}),    // never printed (exec skips it)
    };
    line["level"] = json!(level);
    line
}

fn ending(outcome: &Outcome) -> (u8, Value) {
    match outcome {
        Outcome::Done(answer) => (0, json!({"outcome": "done", "answer": answer})),
        Outcome::Cut(why) => (2, json!({"outcome": "cut", "why": why})),
        Outcome::TurnLimit(n) => (3, json!({"outcome": "turn_limit", "why": format!("the task did not end in {n} turns")})),
        Outcome::Failed(why) => (4, json!({"outcome": "failed", "why": why})),
        Outcome::Stuck(why) => (6, json!({"outcome": "stuck", "why": why})),
        Outcome::Cancelled => (5, json!({"outcome": "cancelled"})),
    }
}

/// A session's name: when it started and which process, as one plain file name.
fn session_name() -> String {
    let seconds = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    format!("s{seconds}-{}", std::process::id())
}

pub(crate) fn verify(options: &Options) -> Result<u8, String> {
    let home = home::from_user_database()?;
    let journal = PathBuf::from(&options.subject);
    let recorded = Journal::read(&journal).map_err(|e| e.to_string())?;
    let header = &recorded[0].data["header"];
    let project = journal.parent().and_then(Path::parent).and_then(Path::parent).map(Path::to_path_buf)
        .ok_or_else(|| format!("{}: not a journal under <project>/.nibux/sessions/", journal.display()))?;
    let model = options.model.clone().or_else(|| header["model"].as_str().map(str::to_string)).unwrap_or_default();
    let full = header["tools"] == "full";                       // the set the session ran with, from its record
    let (mut tools, _) = tools_for(options, full, &project, &home);
    let shown = if header["plan_shown"] == "result" { PlanShown::InResult } else { PlanShown::InSystem };
    let catalogue = Catalogue::load(&home, &project);
    tools.catalogue = Some(catalogue.clone());                  // the skill tool is in the specs the session ran with
    let specs: Vec<ToolSpecView> = tools.specs().into_iter().chain(recorded_mcp(header)).collect();
    let started: Vec<String> = header["session_start"].as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_string).collect();
    let (specs, setup) = replayed_as(header, specs, with_started(setup(options, &catalogue, shown, recorded_repeat(header)?), &started), &catalogue);
    let report = verify_journal(&journal, &specs, &setup, options.mode, options.calls, &model, limits(options))?;
    println!("{}", json!({"event": "verify", "events": report.events, "verified": report.first_difference.is_none(),
                          "first_difference": report.first_difference}));
    Ok(if report.first_difference.is_none() { 0 } else { 1 })
}

/// The repeat rule a recorded session ran with: a header without `repeat_by` compared arguments as written (before
/// 2026-11-30); one without `repeat_cycle` caught only the same call in a row (before 2026-12-01). A `repeat_cycle` no
/// build writes (0 turns the rule off; larger than today's; not a number) is refused by name (review finding C1).
fn recorded_repeat(header: &Value) -> Result<RepeatRule, String> {
    let by = if header["repeat_by"] == "value" { RepeatBy::Value } else { RepeatBy::AsWritten };
    let most = RepeatRule::NEW.longest_cycle;
    let longest_cycle = match &header["repeat_cycle"] {
        Value::Null => 1,
        value => value.as_u64().and_then(|n| usize::try_from(n).ok()).filter(|n| (1..=most).contains(n)).ok_or_else(|| format!(
            "header: repeat_cycle {value} is not a value nibux writes (absent, or 1 to {most}): the journal is not replayed"))?,
    };
    Ok(RepeatRule { by, longest_cycle })
}

/// What a recorded session replays with (design page §30): a subagent's child, its recorded prompt as the instructions
/// and only its recorded tools; a parent, the session's tools and the `agent` tool when it has subagents.
fn replayed_as(header: &Value, specs: Vec<ToolSpecView>, mut setup: Setup, catalogue: &Catalogue) -> (Vec<ToolSpecView>, Setup) {
    let Some(sub) = header["subagent"].as_object() else {
        return (specs.into_iter().chain(nibux_agents::spec(&catalogue.agents)).collect(), setup);
    };
    setup.instructions = sub.get("prompt").and_then(Value::as_str).unwrap_or("").to_string();
    let listed: Vec<&str> = sub.get("tools").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).collect();
    (specs.into_iter().filter(|s| listed.contains(&s.name.as_str()) && s.name != nibux_agents::TOOL).collect(), setup)
}
