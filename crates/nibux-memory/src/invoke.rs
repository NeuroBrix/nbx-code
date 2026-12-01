//! A task that names a command or a skill (design page §27): resolved to the task the loop runs. Pure data: nothing
//! runs here, the loop runs the task it is given.
use crate::frontmatter::parse;
use crate::{guard, Catalogue};

/// What a `/<name> …` task stands for.
#[derive(Debug, Clone, PartialEq)]
pub struct Invocation {
    /// The command's or skill's name.
    pub name: String,
    /// The task the journal records and the model reads.
    pub text: String,
    /// A command's `allowed-tools`, as written: `tool` or `tool(pattern)`.
    pub allowed_tools: Vec<String>,
    /// A command's `model`.
    pub model: Option<String>,
}

/// `None` for an ordinary task (no `/` first, or a path such as `/usr/bin/cc`); a command first, then a skill.
pub(crate) fn invoke(c: &Catalogue, line: &str) -> Option<Result<Invocation, String>> {
    let rest = line.trim_start().strip_prefix('/')?;
    let (name, arguments) = rest.split_once(char::is_whitespace).unwrap_or((rest, ""));
    if name.is_empty() || name.contains('/') {
        return None;
    }
    if let Some(command) = c.commands.iter().find(|x| x.name == name) {
        return Some(Ok(Invocation { name: name.to_string(), text: command.expand(arguments), allowed_tools: command.allowed_tools.clone(),
                                    model: command.model.clone() }));
    }
    if c.skills.iter().any(|s| s.name == name) {
        return Some(skill_text(c, name).map(|body| {
            let asked = if arguments.trim().is_empty() { String::new() } else { format!("\n\nARGUMENTS: {}", arguments.trim()) };
            Invocation { name: name.to_string(), text: format!("Use the skill {name}.\n\n{body}{asked}\n"), allowed_tools: Vec::new(), model: None }
        }));
    }
    Some(Err(format!("/{name} is neither a command nor a skill of this session; the commands: {}; the skills: {}",
                     names(c.commands.iter().map(|x| x.name.as_str())), names(c.skills.iter().map(|s| s.name.as_str())))))
}

/// A list of names for a refusal, or `none`.
fn names<'a>(all: impl Iterator<Item = &'a str>) -> String {
    let list: Vec<String> = all.map(|n| format!("/{n}")).collect();
    if list.is_empty() { "none".to_string() } else { list.join(", ") }
}

/// A skill's body, read now from its file (it may have changed since the start), its folder named.
pub(crate) fn skill_text(c: &Catalogue, name: &str) -> Result<String, String> {
    let Some(skill) = c.skills.iter().find(|s| s.name == name) else {
        return Err(format!("no skill {name:?}; the skills are: {}", c.skills.iter().map(|s| s.name.as_str()).collect::<Vec<_>>().join(", ")));
    };
    let shown = c.shown(&skill.file);
    let (_, text) = guard::read(c, &skill.file).map_err(|why| why.text(&shown))?;
    let front = parse(&text, &shown)?;
    let folder = skill.file.parent().map(|d| c.shown(d)).unwrap_or_default();
    Ok(format!("[skill {name}, from {shown}; its other files are in {folder}/]\n{}", front.body.trim_end()))
}
