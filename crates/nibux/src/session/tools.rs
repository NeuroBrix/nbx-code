//! The session's tools behind the loop's seam: our set, the MCP servers', the skill tool, between the hooks.
use crate::args::Options;
use nibux_journal::Redactor;
use nibux_memory::Catalogue;
use nibux_loop::{ToolRunner, ToolSpecView};
use nibux_hooks::{Answer, Hook, Hooks};
use nibux_mcp::{Config as McpConfig, Servers, Timeouts as McpTimeouts};
use nibux_permissions::Effect;
use nibux_sandbox::{Network, Policy};
use nibux_tools::{SubjectKind, ToolSet};
use serde_json::{json, Value};
use std::path::Path;
use std::time::Duration;

/// The real tools behind the loop's seam: our tool set, the session's MCP servers' tools after them (design page §26),
/// the instruction files (§25, §27: a folder's memory and the scoped rules a file tool's path reaches first, appended
/// to that call's result; the `skill` tool), and the proxy when the network goes through one: the connections a call
/// made are appended to its result (§22) — the journal, the model and the view all see them.
pub(crate) struct Tools {
    pub(super) set: ToolSet,
    /// How a set of this session's kind is made at another root (a subagent's, design page §30).
    pub(super) maker: SetMaker,
    pub(super) proxy: Option<nibux_proxy::Proxy>,
    pub(super) mcp: Servers,
    pub(super) catalogue: Option<Catalogue>,
    /// The hooks (§28): before a call (a block is an error result), after it (lines appended), on a task.
    pub(super) hooks: Hooks,
    /// Last, so dropped after the MCP servers it confines have stopped: the session's project put back as it was.
    pub(super) _released: Released,
}

/// When the session's tools go, its project is released: on Windows the access its containers were given is taken
/// back, and their profiles deleted, now rather than when the process ends (`nibux_sandbox::release`).
pub(crate) struct Released(std::path::PathBuf);

impl Drop for Released {
    fn drop(&mut self) {
        nibux_sandbox::release(&self.0);
    }
}

/// The session's sandbox policy and tool kind: a fresh set at the parent's root or a worktree's.
pub(crate) struct SetMaker {
    policy: Policy,
    env: Vec<(String, String)>,
    limit: Duration,
    full: bool,
}

impl SetMaker {
    /// The sandbox's project at `root`: the folder as the file system names it.
    fn project(root: &Path) -> std::path::PathBuf {
        root.canonicalize().unwrap_or_else(|_| root.to_path_buf())
    }

    /// The policy of a tool set at `root`: the session's, with `root` as the project. A worktree (another root) also
    /// reads the parent's `.git`, where its own `.git` file points: git runs there on every system (on Linux the rest
    /// of the file system is read already; Windows and macOS give only what is named). Read only, as every opened
    /// folder: the parent's history is never written from a worktree's commands.
    fn policy_at(&self, root: &Path) -> Policy {
        let project = Self::project(root);
        let mut policy = Policy { project: project.clone(), ..self.policy.clone() };
        let parents_git = self.policy.project.join(".git");
        if project != self.policy.project && parents_git.is_dir() && !policy.opened.contains(&parents_git) {
            policy.opened.push(parents_git);
        }
        policy
    }

    fn at(&self, root: &Path) -> ToolSet {
        let policy = self.policy_at(root);
        if self.full { ToolSet::full(policy, self.env.clone(), self.limit) } else { ToolSet::minimal(policy, self.env.clone(), self.limit) }
    }
}

impl Tools {
    /// Run `inner` as this session's child would see its tools: a fresh set at `root` and the instruction files with
    /// nothing given yet, the MCP servers, hooks and proxy shared; the parent's set and files are put back after.
    /// A child that worked in a project of its own (a worktree) has it released when it ends: its commands ran in
    /// that project's own sandbox, and nothing of it stays given while the session goes on.
    pub(crate) fn as_child<T>(&mut self, root: &Path, inner: impl FnOnce(&mut Tools) -> T) -> T {
        let project = SetMaker::project(root);
        let mut set = self.maker.at(root);
        let mut catalogue = self.catalogue.as_ref().map(Catalogue::unseen);
        std::mem::swap(&mut self.set, &mut set);
        std::mem::swap(&mut self.catalogue, &mut catalogue);
        let out = inner(self);
        std::mem::swap(&mut self.set, &mut set);
        std::mem::swap(&mut self.catalogue, &mut catalogue);
        drop(set);
        if project != self.maker.policy.project {
            nibux_sandbox::release(&project);
        }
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
pub(super) const SKILL_TOOL: &str = "skill";

pub(super) fn skill_spec() -> ToolSpecView {
    ToolSpecView { name: SKILL_TOOL.to_string(),
                   description: "Read a skill's instructions by its name (the skills are listed in the system message), then follow them.".to_string(),
                   parameters: json!({"type": "object", "properties": {"name": {"type": "string"}}, "required": ["name"]}),
                   effect: Effect::ReadsOnly, subject: None }
}

/// How long an MCP server may take: each message of its start, and one call (the tools' own limit).
pub(super) const MCP_TIMEOUTS: McpTimeouts = McpTimeouts { start: Duration::from_secs(30), call: Duration::from_secs(120) };

/// The tools of a replay: no MCP server is started and no hook runs (`verify` runs nothing).
pub(super) fn tools_for(options: &Options, full: bool, project: &Path, home: &Path) -> (Tools, Redactor) {
    let started = Started { proxy: None, mcp: &McpConfig::none(), reach: nibux_mcp::Reach::default(), hooks: Vec::new() };
    tools_with(options, full, project, home, started)
}

/// What a session starts besides its tools: the proxy, the MCP servers (and how an HTTP one is reached), the hooks.
pub(super) struct Started<'a> {
    pub(super) proxy: Option<(nibux_proxy::Proxy, nibux_sandbox::ProxyPlace)>,
    pub(super) mcp: &'a McpConfig,
    pub(super) reach: nibux_mcp::Reach,
    pub(super) hooks: Vec<Hook>,
}

pub(super) fn tools_with(options: &Options, full: bool, project: &Path, home: &Path, started: Started) -> (Tools, Redactor) {
    let Started { proxy, mcp, reach, hooks } = started;
    let mut policy = Policy::new(project, home, options.level, Network::Isolated).with_opened(&options.read);
    let proxy = proxy.map(|(running, place)| {
        policy = policy.clone().with_proxy(place);
        running
    });
    let (env, settings) = without_settings(std::env::vars().collect());
    let servers = Servers::start(mcp, &policy, &env, &reach, MCP_TIMEOUTS);    // confined by the session's policy, as a command is
    let mut stripped: Vec<(String, String)> = env.iter().filter(|(name, _)| policy.strips(name)).cloned().collect();
    stripped.extend(settings);
    stripped.extend(servers.stripped());
    let limit = Duration::from_secs(120);
    let hooks = Hooks::new(hooks, policy.clone(), env.clone());    // confined by the session's policy, as a command is
    let released = Released(policy.project.clone());
    let maker = SetMaker { policy: policy.clone(), env, limit, full };
    let set = maker.at(project);
    (Tools { set, maker, proxy, mcp: servers, catalogue: None, hooks, _released: released }, Redactor::new(stripped))
}

/// The MCP tools a header recorded, as the loop sees them: their names and their effect, no server started.
pub(super) fn recorded_mcp(header: &Value) -> Vec<ToolSpecView> {
    nibux_mcp::recorded_tools(&header["mcp"]).into_iter()
        .map(|name| ToolSpecView { name, description: String::new(), parameters: json!({}), effect: nibux_mcp::EFFECT, subject: None })
        .collect()
}

/// Variables as (name, value).
type Pairs = Vec<(String, String)>;

/// The person's environment less nibux's own settings variables (`NIBUX_<KEY>`, design page §36; `NIBUX_PROXY` may
/// hold the proxy's credentials): (what commands, hooks and MCP servers get, what was taken out — kept out of the
/// journal as every stripped variable is).
fn without_settings(env: Pairs) -> (Pairs, Pairs) {
    let setting = |name: &str| crate::settings::KEYS.iter().any(|(key, _)| name == format!("NIBUX_{}", key.to_uppercase()));
    env.into_iter().partition(|(name, _)| !setting(name))
}

#[cfg(test)]
mod worktree {
    use super::SetMaker;
    use nibux_sandbox::{Level, Network, Policy};
    use std::time::Duration;

    /// A worktree's `.git` is a file naming a folder under the parent's `.git`: a child working there runs git only if
    /// it can read that, so the parent's `.git` is opened to it for reading (never writing: an opened folder is read
    /// only). The parent's own set is unchanged.
    #[test]
    fn a_worktree_child_reads_the_parents_git_and_the_parent_is_as_it_was() {
        let root = std::env::temp_dir().join(format!("nibux-worktree-policy-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (parent, child) = (root.join("repo"), root.join("worktree"));
        std::fs::create_dir_all(parent.join(".git")).unwrap();
        std::fs::create_dir_all(&child).unwrap();
        let parent = parent.canonicalize().unwrap();
        let policy = Policy::new(&parent, &root.join("home"), Level::Project, Network::Isolated);
        let maker = SetMaker { policy: policy.clone(), env: Vec::new(), limit: Duration::from_secs(1), full: false };
        let at_child = maker.policy_at(&child);
        assert!(at_child.opened.contains(&parent.join(".git")), "the parent's .git is not opened to the child: {:?}", at_child.opened);
        assert_eq!(maker.policy_at(&parent).opened, policy.opened, "the parent's own set changed");
        let _ = std::fs::remove_dir_all(&root);
    }
}

#[cfg(test)]
mod tests {
    use super::without_settings;

    /// The variables of nibux's own settings (`NIBUX_PROXY` may hold the proxy's credentials) never reach a
    /// command, a hook or an MCP server; they are counted as stripped, so the journal keeps their values out. The
    /// variables nibux gives its own scripts (`NIBUX_CWD`…) are not settings and are not touched.
    #[test]
    fn the_settings_variables_never_reach_a_command_and_are_kept_out_of_the_journal() {
        let pair = |n: &str, v: &str| (n.to_string(), v.to_string());
        let env = vec![pair("PATH", "/bin"), pair("NIBUX_PROXY", "http://alice:s3cret@proxy.example:3128"),
                       pair("NIBUX_API_KEY_FILE", "/h/key"), pair("NIBUX_MODEL", "m"), pair("NIBUX_PLUGIN_ROOT", "/p"),
                       pair("NIBUXX", "x")];
        let (kept, stripped) = without_settings(env);
        assert_eq!(kept, [pair("PATH", "/bin"), pair("NIBUX_PLUGIN_ROOT", "/p"), pair("NIBUXX", "x")]);
        assert_eq!(stripped.len(), 3, "{stripped:?}");
        assert!(stripped.contains(&pair("NIBUX_PROXY", "http://alice:s3cret@proxy.example:3128")));
    }
}
