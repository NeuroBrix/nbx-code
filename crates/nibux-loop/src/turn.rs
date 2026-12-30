//! One task as turns; one turn as a request, an answer, and its calls.
use crate::{consent, Calls, LoopEvent, Outcome, Parts, ToolSpecView};
use nibux_api::{ApiError, Completion, Delta, Finish, Request, ToolCall};
use nibux_context::{compaction_now, events, next_request, plan_tool, read_plan, rendered_plan, standing_refusals, standing_repeat, standing_stop, Next, PlanShown,
                    Repeat, RequestParts, Stop};
use nibux_journal::{Journal, JournalError, Kind};
use nibux_permissions::{decide_call, refusal, Call, Subject, SubjectKind, Verdict};
use serde_json::{json, Value};

/// What a required call that did not come says (design page §32): the server did not hold `tool_choice` "required" (seen
/// with llama.cpp and Ollama, 2026-11-30), and the way to run with it.
const NOT_FORCED: &str = ": the server did not force the call (tool_choice \"required\"); with this server, run with --calls auto";

pub(crate) fn run(task: &str, invoked: &Value, parts: &mut Parts, on_event: &mut dyn FnMut(&LoopEvent)) -> Outcome {
    let specs = parts.tools.specs();
    parts.setup.tools = declarations(&specs, parts.calls, parts.setup.keeps_plan);
    parts.setup.reply_tokens = u64::from(parts.limits.max_tokens);
    if let Err(e) = parts.journal.append(Kind::User, events::user_invoked(task, invoked)) {
        return Outcome::Failed(e.to_string());
    }
    for number in 1..=parts.limits.max_turns {
        let started = std::time::Instant::now();
        let mut first_byte = None;
        let ended = turn(parts, &specs, &mut first_byte, on_event);
        let writing = first_byte.map_or(0.0, |(first, last): (std::time::Instant, std::time::Instant)| (last - first).as_secs_f64());
        on_event(&LoopEvent::Turn { number, seconds: started.elapsed().as_secs_f64(), writing, generated: last_generated(parts),
                                    shaped: parts.calls == Calls::Required });
        match ended {
            Ok(None) => {}
            Ok(Some(outcome)) => return outcome,
            Err(e) => return failed(parts, e.to_string()),
        }
    }
    Outcome::TurnLimit(parts.limits.max_turns)
}

/// The tokens the model generated in the last answer, as the server counted them (0 when it said nothing).
fn last_generated(parts: &Parts) -> u64 {
    Journal::read(parts.journal.path()).ok().and_then(|all| all.iter().rev().find(|e| e.kind == Kind::Response)
        .and_then(|e| e.data["usage"]["completion"].as_u64())).unwrap_or(0)
}

/// What is declared to the model: each tool, the plan tool when the session keeps a plan, and - when calls are
/// required - the answer tool.
fn declarations(specs: &[ToolSpecView], calls: Calls, keeps_plan: bool) -> Vec<Value> {
    let mut tools: Vec<Value> = specs.iter().map(|s| json!({"type": "function", "function": {
        "name": s.name, "description": s.description, "parameters": s.parameters}})).collect();
    if keeps_plan {
        tools.push(plan_tool());
    }
    if calls == Calls::Required {
        tools.push(json!({"type": "function", "function": {
            "name": "answer", "description": "End the task: say in plain text what you did or found. Call it once, when the task is done.",
            "parameters": {"type": "object", "required": ["text"], "additionalProperties": false,
                           "properties": {"text": {"type": "string"}}}}}));
    }
    tools
}

/// A request's event with what it asks of the server beyond today's (`Sampling::recorded`): a replay under another
/// sampling departs from the record; a reproducible request is recorded as an older version did.
fn with_sampling(mut event: Value, request: &Request) -> Value {
    if let Some(sampling) = request.sampling.recorded() {
        event["sampling"] = sampling;
    }
    event
}

/// The names of the tools a request declares: what the journal keeps of them (the model saw them).
fn declared(tools: &[Value]) -> Vec<&str> {
    tools.iter().filter_map(|t| t["function"]["name"].as_str()).collect()
}

/// One turn. `Ok(None)`: the model called tools, the task goes on.
/// `writing`: when the answer's first and last streamed parts arrived (what the turn's speed is measured on).
fn turn(parts: &mut Parts, specs: &[ToolSpecView], writing: &mut Option<(std::time::Instant, std::time::Instant)>,
        on_event: &mut dyn FnMut(&LoopEvent)) -> Result<Option<Outcome>, JournalError> {
    let asked = loop {
        match next_request(&Journal::read(parts.journal.path())?, &parts.setup) {
            Ok(Next::Ask(asked)) => break asked,
            Ok(Next::Compact { request, covers, summary_tokens }) => if let Some(ended) = compaction(parts, request, covers, summary_tokens, None, on_event)? {
                return Ok(Some(ended));
            },
            Err(e) => return Ok(Some(failed(parts, e.to_string()))),
        }
    };
    let request = Request { model: parts.model.clone(), messages: asked.messages, tools: asked.tools,
                            max_tokens: Some(parts.limits.max_tokens), sampling: parts.setup.sampling,
                            tool_choice: (parts.calls == Calls::Required).then(|| "required".to_string()),
                            one_call_a_turn: parts.calls == Calls::Required, accept_slow: consent::given(parts)? };
    let mut show = |d: &Delta| {
        let now = std::time::Instant::now();
        *writing = Some(writing.map_or((now, now), |(first, _)| (first, now)));
        if let Delta::Text(t) = d {
            on_event(&LoopEvent::Text(t.clone()));
        }
    };
    let answer = match sent(parts, request, &mut show)? {
        Ok(answer) => answer,
        Err(ended) => return Ok(Some(ended)),
    };
    parts.journal.append(Kind::Response, response_event(&answer))?;
    match answer.finish {
        Finish::Length => {
            let forced = if answer.tool_calls.is_empty() && parts.calls == Calls::Required {
                format!("; a call was required and none came{NOT_FORCED}")
            } else {
                String::new()
            };
            Ok(Some(Outcome::Cut(format!("the answer was cut by the token bound ({} tokens): nothing of that turn was executed{forced}",
                                         parts.limits.max_tokens))))
        }
        _ if answer.tool_calls.is_empty() && parts.calls == Calls::Required => Ok(Some(failed(parts, format!(
            "a call was required and the turn is not one (the server returned text: {:?}){NOT_FORCED}", answer.content)))),
        _ if answer.tool_calls.is_empty() && answer.content.trim().is_empty() && empty_answers_of_this_task(parts)? == 1 => Ok(None),
        _ if answer.tool_calls.is_empty() => ended(parts, answer.content),
        _ => calls_of_a_turn(parts, specs, &answer.tool_calls, on_event),
    }
}

/// The request recorded and sent; its answer, or how the task ends. A very slow plan is asked about once: a yes sends
/// the very same request again, with the consent.
fn sent(parts: &mut Parts, mut request: Request, show: &mut dyn FnMut(&Delta)) -> Result<Result<Completion, Outcome>, JournalError> {
    let event = with_sampling(json!({"model": request.model, "messages": request.messages,
                                     "tools": declared(&request.tools), "max_tokens": request.max_tokens}), &request);
    parts.journal.append(Kind::Request, consent::recorded(event.clone(), request.accept_slow))?;
    loop {
        match parts.transport.complete(&request, show, &parts.cancel) {
            Ok(answer) => return Ok(Ok(answer)),
            Err(ApiError::Cancelled) => {
                parts.journal.append(Kind::Error, json!({"what": "cancelled"}))?;
                return Ok(Err(Outcome::Cancelled));
            }
            Err(ApiError::SlowPlan(plan)) if !request.accept_slow => {
                if let Some(stopped) = consent::asked(parts, &plan)? {
                    return Ok(Err(stopped));
                }
                request.accept_slow = true;
                parts.journal.append(Kind::Request, consent::recorded(event.clone(), true))?;
            }
            Err(e) => return Ok(Err(server_said(parts, &e))),
        }
    }
}

/// How many answers of the current task (since the human's last message) had neither a word nor a call: the first
/// is told and the task goes on, a second ends it (design page §17).
fn empty_answers_of_this_task(parts: &Parts) -> Result<usize, JournalError> {
    let all = Journal::read(parts.journal.path())?;
    let since = all.iter().rposition(|e| e.kind == Kind::User).unwrap_or(0);
    Ok(all[since..].iter().filter(|e| e.kind == Kind::Response && events::is_empty_answer(&e.data)).count())
}

/// The compaction the person asks for now (`/compact`), outside any task: its request event says `asked` and records
/// `invoked` (a switch of model or effort, as a task's event does), so a replay runs it in its place. Nothing to
/// compact is refused by name, nothing written.
pub(crate) fn compact_now(invoked: &Value, parts: &mut Parts, on_event: &mut dyn FnMut(&LoopEvent)) -> Outcome {
    parts.setup.reply_tokens = u64::from(parts.limits.max_tokens);
    let next = match Journal::read(parts.journal.path()) {
        Ok(all) => compaction_now(&all, &parts.setup),
        Err(e) => return Outcome::Failed(e.to_string()),
    };
    let (request, covers, summary_tokens) = match next {
        Ok(Next::Compact { request, covers, summary_tokens }) => (request, covers, summary_tokens),
        Ok(Next::Ask(_)) => return Outcome::Failed("the context gave no compaction".to_string()),
        Err(e) => return Outcome::Failed(e.to_string()),
    };
    let asked = json!({"asked": "/compact", "invoked": invoked});
    match compaction(parts, request, covers, summary_tokens, Some(asked), on_event) {
        Ok(None) => Outcome::Done("compacted".to_string()),
        Ok(Some(ended)) => ended,
        Err(e) => failed(parts, e.to_string()),
    }
}

/// A compaction: the model is asked for the summary of its work, and the summary is recorded as ONE event the
/// context builds every later request from. It is not a turn of the task; `Some` ends the task.
/// `by`: the keys a compaction the person asked for adds to its request event.
fn compaction(parts: &mut Parts, asked: RequestParts, covers: u64, summary_tokens: u64, by: Option<Value>,
              on_event: &mut dyn FnMut(&LoopEvent)) -> Result<Option<Outcome>, JournalError> {
    let bound = u32::try_from(summary_tokens).unwrap_or(u32::MAX);
    let request = Request { model: parts.model.clone(), messages: asked.messages, tools: asked.tools,
                            max_tokens: Some(bound), sampling: parts.setup.sampling, tool_choice: None, one_call_a_turn: false,
                            accept_slow: consent::given(parts)? };
    let mut event = json!({"purpose": "compaction", "model": request.model, "messages": request.messages,
                           "tools": declared(&request.tools), "max_tokens": request.max_tokens});
    if let (Some(Value::Object(by)), Some(event)) = (by, event.as_object_mut()) {
        event.extend(by.into_iter().filter(|(_, v)| !v.is_null()));
    }
    parts.journal.append(Kind::Request, consent::recorded(with_sampling(event, &request), request.accept_slow))?;
    let summary = match parts.transport.complete(&request, &mut |_| {}, &parts.cancel) {
        Ok(summary) => summary,
        Err(ApiError::Cancelled) => {
            parts.journal.append(Kind::Error, json!({"what": "cancelled"}))?;
            return Ok(Some(Outcome::Cancelled));
        }
        Err(e) => return Ok(Some(server_said(parts, &e))),
    };
    if summary.finish == Finish::Length || summary.content.trim().is_empty() {
        return Ok(Some(failed(parts, format!(
            "the conversation had to be compacted and the model's summary was {} (token bound {}): a summary that is \
             not whole is not used", if summary.content.trim().is_empty() { "empty" } else { "cut" }, bound))));
    }
    let usage = summary.usage.map(|u| (u.prompt_tokens, u.completion_tokens));
    parts.journal.append(Kind::Compaction, events::compaction(&summary.content, covers, usage))?;
    on_event(&LoopEvent::Compacted { summary_tokens: usage.map_or(0, |(_, completion)| completion) });
    Ok(None)
}

/// The calls of one turn, in the model's order. The `answer` call (when calls are required) ends the task.
fn calls_of_a_turn(parts: &mut Parts, specs: &[ToolSpecView], calls: &[ToolCall],
                   on_event: &mut dyn FnMut(&LoopEvent)) -> Result<Option<Outcome>, JournalError> {
    let mut answered = None;
    for call in calls {
        if parts.calls == Calls::Required && call.name == "answer" && answered.is_none() {
            answered = final_answer(parts, call)?;
        } else {
            one_call(parts, specs, call, on_event)?;
        }
        if let Repeat::Stuck(why) = standing_repeat(&Journal::read(parts.journal.path())?, parts.setup.repeat) {
            return stuck(parts, why);
        }
    }
    if let Some(answer) = answered {
        return ended(parts, answer);
    }
    match standing_refusals(&Journal::read(parts.journal.path())?, parts.setup.repeat) {
        Some(why) => stuck(parts, why),
        None => Ok(None),
    }
}

/// The model's answer: the task is done, unless its plan is unfinished - told once (the task goes on), then stuck.
fn ended(parts: &mut Parts, answer: String) -> Result<Option<Outcome>, JournalError> {
    match standing_stop(&Journal::read(parts.journal.path())?, parts.setup.repeat) {
        Stop::Ends => Ok(Some(Outcome::Done(answer))),
        Stop::Told => Ok(None),
        Stop::Stuck(why) => stuck(parts, why),
    }
}

/// The task ended as stuck, recorded.
fn stuck(parts: &mut Parts, why: String) -> Result<Option<Outcome>, JournalError> {
    parts.journal.append(Kind::Error, json!({"what": why}))?;
    Ok(Some(Outcome::Stuck(why)))
}

/// The `answer` call: its text ends the task; without a text the model is told and the task goes on.
fn final_answer(parts: &mut Parts, call: &ToolCall) -> Result<Option<String>, JournalError> {
    let text = serde_json::from_str::<Value>(&call.arguments).ok()
        .and_then(|a| a.get("text").and_then(Value::as_str).map(str::to_string)).filter(|t| !t.trim().is_empty());
    let (output, is_error) = match &text {
        Some(_) => ("answered".to_string(), false),
        None => ("answer: the argument `text` (what you did or found) is required".to_string(), true),
    };
    parts.journal.append(Kind::ToolResult, events::tool_result(&call.id, &output, is_error))?;
    Ok(text)
}

/// The answer as its journal event (the context's shape, plus how the turn ended).
fn response_event(answer: &Completion) -> Value {
    let calls: Vec<(&str, &str, &str)> = answer.tool_calls.iter().map(|c| (c.id.as_str(), c.name.as_str(), c.arguments.as_str())).collect();
    let mut data = events::response(&answer.content, &calls, answer.usage.map(|u| (u.prompt_tokens, u.completion_tokens)));
    data["finish"] = json!(match &answer.finish {
        Finish::Stop => "stop",
        Finish::ToolCalls => "tool_calls",
        Finish::Length => "length",
        Finish::Other(other) => other.as_str(),
    });
    data
}

/// One call: its arguments read, the plan handled, the decision taken and recorded, the tool run, the result recorded.
fn one_call(parts: &mut Parts, specs: &[ToolSpecView], call: &ToolCall, on_event: &mut dyn FnMut(&LoopEvent)) -> Result<(), JournalError> {
    on_event(&LoopEvent::Calling { tool: call.name.clone(), arguments: call.arguments.clone() });
    let (output, is_error) = match serde_json::from_str::<Value>(&call.arguments) {
        Err(e) => (format!("{}: the arguments are not JSON ({e}); nothing was run", call.name), true),
        Ok(arguments) if call.name == "plan" && parts.setup.keeps_plan => match read_plan(&arguments) {
            Ok(plan) => {
                let reply = match parts.setup.plan_shown {    // where the model reads its plan (nibux_context::PlanShown)
                    PlanShown::InResult => format!("plan updated:\n{}", rendered_plan(&plan)),
                    PlanShown::InSystem => "plan updated".to_string(),
                };
                parts.journal.append(Kind::Plan, plan)?;
                (reply, false)
            }
            Err(refusal) => (refusal, true),
        },
        Ok(arguments) => decided(parts, specs, call, &arguments, on_event)?,
    };
    on_event(&LoopEvent::Result { tool: call.name.clone(), is_error, output: output.clone() });
    parts.journal.append(Kind::ToolResult, events::tool_result(&call.id, &output, is_error))?;
    Ok(())
}

/// The decision on a call, recorded; the tool run when it may.
fn decided(parts: &mut Parts, specs: &[ToolSpecView], call: &ToolCall, arguments: &Value,
           on_event: &mut dyn FnMut(&LoopEvent)) -> Result<(String, bool), JournalError> {
    let Some(spec) = specs.iter().find(|s| s.name == call.name) else {
        return Ok(parts.tools.run(&call.name, arguments));          // the tool set answers "no tool named ..." itself
    };
    let decision = decide_call(call_seen(spec, &call.name, arguments), &parts.rules, parts.mode);
    let mut record = json!({"call": call.id, "tool": call.name, "rule": decision.rule});
    let (verdict, allowed) = match decision.verdict {
        Verdict::Allow => ("allow", true),
        Verdict::Deny => ("deny", false),
        Verdict::Ask => {
            let yes = parts.asker.ask(&call.name, &call.arguments, &decision.rule);
            record["answer"] = json!(yes);
            ("ask", yes)
        }
    };
    record["verdict"] = json!(verdict);
    on_event(&LoopEvent::Decided { tool: call.name.clone(), verdict, rule: decision.rule.clone() });
    parts.journal.append(Kind::Permission, record)?;
    if allowed {
        Ok(parts.tools.run(&call.name, arguments))
    } else {
        Ok((refusal(&call.name, &decision.rule), true))
    }
}

/// A call as the permission rules see it: its subject is the argument the tool's spec names.
fn call_seen<'a>(spec: &ToolSpecView, tool: &'a str, arguments: &'a Value) -> Call<'a> {
    let subject = match &spec.subject {
        Some((key, kind)) => match (arguments.get(key.as_str()).and_then(Value::as_str), kind) {
            (Some(text), SubjectKind::Command) => Subject::Command(text),
            (Some(text), SubjectKind::Path) => Subject::Path(text),
            (Some(text), SubjectKind::Name) => Subject::Name(text),
            (None, _) => Subject::None,
        },
        None => Subject::None,
    };
    Call { tool, subject, effect: spec.effect }
}

/// The server's refusal or a failure to reach it: recorded as the transport's (a replay feeds it back as an answer).
fn server_said(parts: &mut Parts, error: &ApiError) -> Outcome {
    let why = error.to_string();
    let _ = parts.journal.append(Kind::Error, json!({"what": why, "from": "server"}));
    Outcome::Failed(why)
}

/// Record a failure and end the task with it.
fn failed(parts: &mut Parts, why: String) -> Outcome {
    let _ = parts.journal.append(Kind::Error, json!({"what": why}));
    Outcome::Failed(why)
}
