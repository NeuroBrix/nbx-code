//! The `agent` tool, an order read from its arguments, and the child's view of the parent's tools.
use nibux_loop::{ToolRunner, ToolSpecView};
use nibux_memory::Subagent;
use nibux_permissions::{Effect, SubjectKind};
use serde_json::{json, Value};

/// The tool's name. A subagent never has it (no nesting).
pub const TOOL: &str = "agent";

/// The loop's own plan tool: not a runner's tool, it follows the session.
const PLAN: &str = "plan";

/// The `agent` tool, declared only when the session has subagents.
pub fn spec(agents: &[Subagent]) -> Option<ToolSpecView> {
    if agents.is_empty() {
        return None;
    }
    let list: Vec<String> = agents.iter().map(|a| format!("- {}: {}", a.name, a.description)).collect();
    let description = format!("Give a task to a subagent: it works on it with its own context, tools and journal, and \
                               its final answer comes back as this call's result. The subagents:\n{}", list.join("\n"));
    Some(ToolSpecView { name: TOOL.to_string(), description,
                        parameters: json!({"type": "object", "required": ["name", "task"], "additionalProperties": false,
                                           "properties": {"name": {"type": "string", "description": "the subagent's name"},
                                                          "task": {"type": "string", "description": "what it must do, in full"}}}),
                        effect: Effect::RunsProcess, subject: Some(("name".to_string(), SubjectKind::Name)) })
}

/// A child run as ordered: what it is, what it does, with what.
#[derive(Debug, Clone, PartialEq)]
pub struct Order {
    pub agent: Subagent,
    pub task: String,
    /// The names of the child's tools (the parent's, filtered).
    pub tools: Vec<String>,
    pub model: String,
}

/// Read an order from the `agent` call's arguments, or the refusal by name.
pub fn order(arguments: &Value, agents: &[Subagent], parent: &[ToolSpecView], model: &str) -> Result<Order, String> {
    let (Some(name), Some(task)) = (arguments["name"].as_str(), arguments["task"].as_str()) else {
        return Err(format!("{TOOL}: the arguments are {{\"name\": <a subagent>, \"task\": <text>}}"));
    };
    let Some(agent) = agents.iter().find(|a| a.name == name) else {
        let names: Vec<&str> = agents.iter().map(|a| a.name.as_str()).collect();
        return Err(format!("{TOOL}: no subagent named {name:?}; the subagents are: {}", names.join(", ")));
    };
    let tools = tools_of(agent, parent)?;
    let model = match agent.model.as_deref() {
        None | Some("inherit") => model.to_string(),
        Some(own) => own.to_string(),
    };
    Ok(Order { agent: agent.clone(), task: task.to_string(), tools, model })
}

/// The child's tools: the definition's list checked against the parent's (all of them for an empty list), never `agent`.
fn tools_of(agent: &Subagent, parent: &[ToolSpecView]) -> Result<Vec<String>, String> {
    if agent.tools.iter().any(|t| t == TOOL) {
        return Err(format!("{TOOL}: the subagent {} lists the tool `{TOOL}`: a subagent cannot start another (no nesting)", agent.name));
    }
    let have: Vec<&str> = parent.iter().map(|s| s.name.as_str()).filter(|n| *n != TOOL).collect();
    if agent.tools.is_empty() {
        return Ok(have.iter().map(|n| n.to_string()).collect());
    }
    let missing: Vec<&str> = agent.tools.iter().map(String::as_str).filter(|t| *t != PLAN && !have.contains(t)).collect();
    if !missing.is_empty() {
        return Err(format!("{TOOL}: the subagent {} names tools this session does not have: {}; the tools are: {}",
                           agent.name, missing.join(", "), have.join(", ")));
    }
    Ok(agent.tools.iter().filter(|t| *t != PLAN).cloned().collect())
}

/// A runner seen through a list of names (a subagent's tools).
pub struct Filtered<'t> {
    inner: &'t mut dyn ToolRunner,
    allowed: Vec<String>,
}

impl<'t> Filtered<'t> {
    pub fn new(inner: &'t mut dyn ToolRunner, allowed: Vec<String>) -> Filtered<'t> {
        Filtered { inner, allowed }
    }
}

impl ToolRunner for Filtered<'_> {
    fn specs(&self) -> Vec<ToolSpecView> {
        self.inner.specs().into_iter().filter(|s| s.name != TOOL && self.allowed.contains(&s.name)).collect()
    }
    fn run(&mut self, name: &str, arguments: &Value) -> (String, bool) {
        if name == TOOL || !self.allowed.contains(&name.to_string()) {
            return (format!("error: {name} is not one of this subagent's tools ({}); nothing was run", self.allowed.join(", ")), true);
        }
        self.inner.run(name, arguments)
    }
}
