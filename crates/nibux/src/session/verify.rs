//! `nibux verify`: a recorded session replayed under its header's settings, nothing run (design page §30).
use crate::args::Options;
use crate::home;
use crate::recorded::Fixed;
use nibux_context::Setup;
use nibux_journal::Journal;
use nibux_memory::Catalogue;
use nibux_loop::{verify as verify_journal, ToolRunner, ToolSpecView};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use super::tools::{recorded_mcp, tools_for};
use super::{limits, setup, with_started};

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
    let catalogue = super::config::catalogue(&home, &project);
    tools.catalogue = Some(catalogue.clone());                  // the skill tool is in the specs the session ran with
    let specs: Vec<ToolSpecView> = tools.specs().into_iter().chain(recorded_mcp(header)).collect();
    let started: Vec<String> = header["session_start"].as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_string).collect();
    let (specs, setup) = replayed_as(header, specs, with_started(setup(options, &catalogue, Fixed::recorded(header)?), &started), &catalogue);
    // the calls mode the session ran with, as its header records it (a server may have chosen it), unless given
    let calls = if options.origins.contains_key("calls") { options.calls } else { crate::calls::recorded(header) };
    let report = verify_journal(&journal, &specs, &setup, options.mode, calls, &model, limits(options))?;
    println!("{}", json!({"event": "verify", "events": report.events, "verified": report.first_difference.is_none(),
                          "first_difference": report.first_difference}));
    Ok(if report.first_difference.is_none() { 0 } else { 1 })
}

/// What a recorded session replays with (design page §30): a subagent's child, its recorded prompt as the instructions
/// and only its recorded tools; a parent, the session's tools and the `agent` tool when it has subagents.
pub(super) fn replayed_as(header: &Value, specs: Vec<ToolSpecView>, mut setup: Setup, catalogue: &Catalogue) -> (Vec<ToolSpecView>, Setup) {
    let Some(sub) = header["subagent"].as_object() else {
        return (specs.into_iter().chain(nibux_agents::spec(&catalogue.agents)).collect(), setup);
    };
    setup.instructions = sub.get("prompt").and_then(Value::as_str).unwrap_or("").to_string();
    let listed: Vec<&str> = sub.get("tools").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).collect();
    (specs.into_iter().filter(|s| listed.contains(&s.name.as_str()) && s.name != nibux_agents::TOOL).collect(), setup)
}
