//! The loop over a scripted model and scripted tools: what it asks, decides, runs and records.
use nibux_api::{ApiError, Cancel, Completion, Delta, Finish, Request, ToolCall, Transport, Usage};
use nibux_context::{PlanShown, RepeatRule, Sampling, Setup};
use nibux_journal::{Journal, Kind, Redactor};
use nibux_loop::{run, verify, Asker, Calls, Limits, Outcome, Parts, ToolRunner, ToolSpecView};
use nibux_permissions::{Effect, Mode, Rules};
use serde_json::{json, Value};
use std::cell::RefCell;
use std::collections::VecDeque;
use std::fs;
use std::path::PathBuf;

/// A model that answers from a script and remembers every request it was sent.
struct Script {
    answers: RefCell<VecDeque<Result<Completion, ApiError>>>,
    requests: RefCell<Vec<Request>>,
}

impl Script {
    fn new(answers: Vec<Result<Completion, ApiError>>) -> Script {
        Script { answers: RefCell::new(answers.into()), requests: RefCell::new(Vec::new()) }
    }
}

impl Transport for Script {
    fn complete(&self, request: &Request, _on_delta: &mut dyn FnMut(&Delta), _cancel: &Cancel) -> Result<Completion, ApiError> {
        self.requests.borrow_mut().push(request.clone());
        self.answers.borrow_mut().pop_front().expect("the loop asked for more answers than the script holds")
    }
}

fn says(text: &str) -> Result<Completion, ApiError> {
    Ok(Completion { content: text.to_string(), tool_calls: vec![], finish: Finish::Stop, usage: Some(Usage { prompt_tokens: 10, completion_tokens: 3 }) })
}

fn calls(calls_: &[(&str, &str, &str)], finish: Finish) -> Result<Completion, ApiError> {
    let tool_calls = calls_.iter().map(|(id, name, args)| ToolCall { id: id.to_string(), name: name.to_string(), arguments: args.to_string() }).collect();
    Ok(Completion { content: String::new(), tool_calls, finish, usage: Some(Usage { prompt_tokens: 20, completion_tokens: 5 }) })
}

/// Tools that run nothing: they record what they were asked and answer by rule.
#[derive(Default)]
struct Tools {
    ran: Vec<(String, Value)>,
}

impl ToolRunner for Tools {
    fn specs(&self) -> Vec<ToolSpecView> {
        vec![ToolSpecView { name: "shell".to_string(), description: "run".to_string(), parameters: json!({"type": "object"}), effect: Effect::RunsProcess, subject: None },
             ToolSpecView { name: "look".to_string(), description: "read".to_string(), parameters: json!({"type": "object"}), effect: Effect::ReadsOnly, subject: None }]
    }
    fn run(&mut self, name: &str, arguments: &Value) -> (String, bool) {
        self.ran.push((name.to_string(), arguments.clone()));
        (format!("ran {name}"), false)
    }
}

struct Answers(Vec<bool>, Vec<String>);
impl Asker for Answers {
    fn ask(&mut self, tool: &str, arguments: &str, rule: &str) -> bool {
        self.1.push(format!("{tool} {arguments} | {rule}"));
        self.0.remove(0)
    }
    fn slow_plan(&mut self, _plan: &nibux_api::SlowPlan) -> bool {
        panic!("no slow plan in these turns")
    }
}

fn project(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("nibux-loop-{}-{}", name, std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

struct Session {
    journal: Journal,
    tools: Tools,
    asker: Answers,
    script: Script,
}

fn session(name: &str, answers: Vec<Result<Completion, ApiError>>, asks: Vec<bool>) -> Session {
    let journal = Journal::create(&project(name), "s1", json!({}), Redactor::none()).unwrap();
    Session { journal, tools: Tools::default(), asker: Answers(asks, vec![]), script: Script::new(answers) }
}

fn go(s: &mut Session, mode: Mode, max_turns: u32) -> Outcome {
    go_with(s, mode, max_turns, Calls::Auto)
}

fn go_with(s: &mut Session, mode: Mode, max_turns: u32, calls: Calls) -> Outcome {
    go_in(s, mode, max_turns, calls, roomy())
}

/// A session's setup with room for anything and a plan kept.
fn roomy() -> Setup {
    Setup { instructions: "You are a coding agent.".to_string(), memory: None, tools: vec![], budget_tokens: 100_000, reply_tokens: 0, keeps_plan: true,
            plan_shown: PlanShown::InSystem, repeat: RepeatRule::NEW, sampling: Sampling::REPRODUCIBLE, compact_at: None }
}

fn go_in(s: &mut Session, mode: Mode, max_turns: u32, calls: Calls, setup: Setup) -> Outcome {
    let mut parts = Parts { journal: &mut s.journal, transport: &s.script, tools: &mut s.tools, asker: &mut s.asker, setup, mode, rules: Rules::none(),
                            model: "m".to_string(), limits: Limits { max_tokens: 256, max_turns }, calls, cancel: Cancel::new(), accept_slow: false };
    run("Do the task.", &mut parts, &mut |_| {})
}

fn kinds(s: &Session) -> Vec<Kind> {
    Journal::read(s.journal.path()).unwrap().iter().map(|e| e.kind).collect()
}

#[test]
fn an_answer_without_calls_ends_the_task_and_the_journal_holds_the_turn() {
    let mut s = session("answer", vec![says("Done: nothing to do.")], vec![]);
    assert_eq!(go(&mut s, Mode::Free, 8), Outcome::Done("Done: nothing to do.".to_string()));
    assert_eq!(kinds(&s), vec![Kind::SessionStart, Kind::User, Kind::Request, Kind::Response]);
    let sent = &s.script.requests.borrow()[0];
    assert_eq!((sent.model.as_str(), sent.max_tokens), ("m", Some(256)));
    let names: Vec<&str> = sent.tools.iter().map(|t| t["function"]["name"].as_str().unwrap()).collect();
    assert_eq!(names, vec!["shell", "look", "plan"], "the tools' declarations and the plan tool are sent");
    assert_eq!(sent.messages[1]["content"], "Do the task.");
}

#[test]
fn an_allowed_call_is_run_and_its_result_goes_back_to_the_model() {
    let mut s = session("call", vec![calls(&[("c1", "shell", "{\"command\":\"ls\"}")], Finish::ToolCalls), says("Two files.")], vec![]);
    assert_eq!(go(&mut s, Mode::Free, 8), Outcome::Done("Two files.".to_string()));
    assert_eq!(s.tools.ran, vec![("shell".to_string(), json!({"command": "ls"}))]);
    assert_eq!(kinds(&s), vec![Kind::SessionStart, Kind::User, Kind::Request, Kind::Response, Kind::Permission, Kind::ToolResult,
                               Kind::Request, Kind::Response]);
    let second = &s.script.requests.borrow()[1];
    let last = second.messages.last().unwrap();
    assert_eq!((last["role"].clone(), last["tool_call_id"].clone(), last["content"].clone()), (json!("tool"), json!("c1"), json!("ran shell")));
    let events = Journal::read(s.journal.path()).unwrap();
    assert_eq!(events[4].data["verdict"], "allow");
    assert!(events[4].data["rule"].as_str().unwrap().contains("mode free"));
}

#[test]
fn a_call_that_asks_is_run_only_on_a_yes_and_a_no_is_told_to_the_model_with_the_rule() {
    let script = || vec![calls(&[("c1", "shell", "{}"), ("c2", "look", "{}")], Finish::ToolCalls), says("ok")];
    let mut refused = session("ask-no", script(), vec![false]);
    go(&mut refused, Mode::Default, 8);
    assert_eq!(refused.tools.ran, vec![("look".to_string(), json!({}))], "the read is allowed without asking; the refused call never ran");
    assert_eq!(refused.asker.1.len(), 1, "one question, for the call that runs a process");
    let events = Journal::read(refused.journal.path()).unwrap();
    let result = events.iter().find(|e| e.kind == Kind::ToolResult && e.data["call"] == "c1").unwrap();
    assert!(result.data["is_error"] == true && result.data["output"].as_str().unwrap().contains("refused"), "{}", result.data);
    let mut accepted = session("ask-yes", script(), vec![true]);
    go(&mut accepted, Mode::Default, 8);
    assert_eq!(accepted.tools.ran.len(), 2);
}

#[test]
fn the_plan_tool_writes_the_plan_and_runs_nothing() {
    let plan = "{\"items\":[{\"text\":\"look\",\"status\":\"done\"}]}";
    let mut s = session("plan", vec![calls(&[("c1", "plan", plan)], Finish::ToolCalls), says("planned")], vec![]);
    assert_eq!(go(&mut s, Mode::ValidateAll, 8), Outcome::Done("planned".to_string()));
    assert!(s.tools.ran.is_empty() && s.asker.1.is_empty(), "the plan is the model's own: no tool runs, nobody is asked");
    assert!(kinds(&s).contains(&Kind::Plan));
    let second = &s.script.requests.borrow()[1];
    assert!(second.messages[0]["content"].as_str().unwrap().contains("[done] look"));
}

/// With the plan in its result (a new session's placement), the model reads its plan in the plan tool's answer, and
/// the next request starts exactly as the one before (the system message unchanged).
#[test]
fn with_the_plan_in_its_result_the_model_reads_it_there_and_the_request_start_does_not_move() {
    let plan = "{\"items\":[{\"text\":\"look\",\"status\":\"done\"}]}";
    let mut s = session("plan_result", vec![calls(&[("c1", "plan", plan)], Finish::ToolCalls), says("planned")], vec![]);
    let setup = Setup { plan_shown: PlanShown::InResult, ..roomy() };
    assert_eq!(go_in(&mut s, Mode::ValidateAll, 8, Calls::Auto, setup), Outcome::Done("planned".to_string()));
    let requests = s.script.requests.borrow();
    assert_eq!(requests[0].messages[0], requests[1].messages[0], "the system message is the same");
    let result = requests[1].messages.iter().find(|m| m["role"] == "tool").unwrap();
    assert!(result["content"].as_str().unwrap().contains("[done] look"), "{result}");
}

#[test]
fn arguments_that_are_not_json_are_an_error_result_and_nothing_runs() {
    let mut s = session("badjson", vec![calls(&[("c1", "shell", "{\"command\": ")], Finish::ToolCalls), says("sorry")], vec![]);
    go(&mut s, Mode::Free, 8);
    assert!(s.tools.ran.is_empty());
    let events = Journal::read(s.journal.path()).unwrap();
    let result = events.iter().find(|e| e.kind == Kind::ToolResult).unwrap();
    assert!(result.data["is_error"] == true && result.data["output"].as_str().unwrap().contains("not JSON"), "{}", result.data);
}

#[test]
fn a_turn_cut_by_the_token_bound_executes_nothing() {
    let mut s = session("cut", vec![calls(&[("c1", "shell", "{\"command\":\"rm -rf")], Finish::Length)], vec![]);
    match go(&mut s, Mode::Free, 8) {
        Outcome::Cut(why) => assert!(why.contains("256"), "{why}"),
        other => panic!("{other:?}"),
    }
    assert!(s.tools.ran.is_empty(), "a call cut by the token bound is not a call");
    assert!(!kinds(&s).contains(&Kind::ToolResult));
}

#[test]
fn the_turn_limit_stops_a_model_that_never_stops() {
    let endless: Vec<_> = (0..5).map(|i| calls(&[(&format!("c{i}"), "look", &format!("{{\"n\":{i}}}"))], Finish::ToolCalls)).collect();
    let mut s = session("limit", endless, vec![]);
    assert_eq!(go(&mut s, Mode::Free, 3), Outcome::TurnLimit(3));
    assert_eq!(s.script.requests.borrow().len(), 3);
}

#[test]
fn a_refusal_of_the_server_ends_the_task_with_the_servers_words_and_is_recorded() {
    let refusal = Err(ApiError::Refused { status: 400, message: "`tools` is refused for this model".to_string(), param: None, code: None });
    let mut s = session("refused", vec![refusal], vec![]);
    match go(&mut s, Mode::Free, 8) {
        Outcome::Failed(why) => assert!(why.contains("`tools` is refused for this model"), "{why}"),
        other => panic!("{other:?}"),
    }
    assert_eq!(kinds(&s).last(), Some(&Kind::Error));
}

#[test]
fn a_cancel_ends_the_task_as_cancelled() {
    let mut s = session("cancel", vec![Err(ApiError::Cancelled)], vec![]);
    assert_eq!(go(&mut s, Mode::Free, 8), Outcome::Cancelled);
}

#[test]
fn verify_feeds_the_recorded_answers_back_and_finds_the_same_decisions_and_runs_nothing() {
    let mut s = session("verify", vec![calls(&[("c1", "shell", "{\"command\":\"ls\"}"), ("c2", "look", "{}")], Finish::ToolCalls), says("Two files.")], vec![true]);
    go(&mut s, Mode::Default, 8);
    let path = s.journal.path().to_path_buf();
    let setup = Setup { instructions: "You are a coding agent.".to_string(), memory: None, tools: vec![], budget_tokens: 100_000, reply_tokens: 0, keeps_plan: true,
            plan_shown: PlanShown::InSystem, repeat: RepeatRule::NEW, sampling: Sampling::REPRODUCIBLE, compact_at: None };
    let specs = Tools::default().specs();
    let report = verify(&path, &specs, &setup, Mode::Default, Calls::Auto, "m", Limits { max_tokens: 256, max_turns: 8 }).unwrap();
    assert_eq!((report.events, report.first_difference.clone()), (10, None), "{report:?}");
    // a journal whose recorded answer was altered no longer verifies: the difference is named by its event
    // only the recorded ANSWER is altered (its first occurrence): the request the loop then builds no longer matches
    let text = fs::read_to_string(&path).unwrap().replacen("\\\"command\\\":\\\"ls\\\"", "\\\"command\\\":\\\"rm\\\"", 1);
    let altered = path.with_file_name("altered.jsonl");
    fs::write(&altered, text).unwrap();
    let report = verify(&altered, &specs, &setup, Mode::Default, Calls::Auto, "m", Limits { max_tokens: 256, max_turns: 8 }).unwrap();
    assert!(report.first_difference.is_some(), "an altered journal must not verify");
    // and a journal recorded under another mode does not verify under this one (the decisions differ)
    let report = verify(&path, &specs, &setup, Mode::ValidateAll, Calls::Auto, "m", Limits { max_tokens: 256, max_turns: 8 }).unwrap();
    assert!(report.first_difference.is_some());
}

#[test]
fn when_calls_are_required_every_turn_is_a_call_and_the_task_ends_through_the_answer_tool() {
    let mut s = session("required", vec![calls(&[("c1", "look", "{}")], Finish::ToolCalls),
                                         calls(&[("c2", "answer", "{\"text\":\"There are three lines.\"}")], Finish::ToolCalls)], vec![]);
    assert_eq!(go_with(&mut s, Mode::Free, 8, Calls::Required), Outcome::Done("There are three lines.".to_string()));
    let sent = s.script.requests.borrow();
    assert!(sent.iter().all(|r| r.tool_choice.as_deref() == Some("required") && r.one_call_a_turn), "every request forces one call");
    let names: Vec<&str> = sent[0].tools.iter().map(|t| t["function"]["name"].as_str().unwrap()).collect();
    assert_eq!(names, vec!["shell", "look", "plan", "answer"], "the answer tool is declared when calls are required");
    assert_eq!(s.tools.ran.len(), 1, "the answer is not a tool that runs");
    assert_eq!(kinds(&s).last(), Some(&Kind::ToolResult), "the answer call has its result in the journal: the record stays a conversation");
}

#[test]
fn without_required_calls_no_answer_tool_is_declared_and_nothing_is_forced() {
    let mut s = session("auto", vec![says("ok")], vec![]);
    go(&mut s, Mode::Free, 8);
    let sent = &s.script.requests.borrow()[0];
    assert!(sent.tool_choice.is_none() && !sent.one_call_a_turn);
    assert!(sent.tools.iter().all(|t| t["function"]["name"] != "answer"));
}

#[test]
fn a_turn_without_a_call_when_one_was_required_is_a_failure_not_an_answer() {
    let mut s = session("nocall", vec![says("<tool_call>[{\"function\": \"shell\"}]")], vec![]);
    match go_with(&mut s, Mode::Free, 8, Calls::Required) {
        Outcome::Failed(why) => assert!(why.contains("required"), "{why}"),
        other => panic!("a turn that is not a call must not pass for the answer: {other:?}"),
    }
}

#[test]
fn an_answer_without_its_text_is_told_to_the_model_and_the_task_goes_on() {
    let mut s = session("emptyanswer", vec![calls(&[("c1", "answer", "{}")], Finish::ToolCalls),
                                            calls(&[("c2", "answer", "{\"text\":\"done\"}")], Finish::ToolCalls)], vec![]);
    assert_eq!(go_with(&mut s, Mode::Free, 8, Calls::Required), Outcome::Done("done".to_string()));
}

#[test]
fn a_session_that_ended_on_a_refusal_verifies_as_what_it_was() {
    let refusal = Err(ApiError::Refused { status: 400, message: "tools: unsupported: the keyword \"minimum\"".to_string(), param: None, code: None });
    let mut s = session("verify-refusal", vec![refusal], vec![]);
    go(&mut s, Mode::Free, 8);
    let setup = Setup { instructions: "You are a coding agent.".to_string(), memory: None, tools: vec![], budget_tokens: 100_000, reply_tokens: 0, keeps_plan: true,
            plan_shown: PlanShown::InSystem, repeat: RepeatRule::NEW, sampling: Sampling::REPRODUCIBLE, compact_at: None };
    let report = verify(s.journal.path(), &Tools::default().specs(), &setup, Mode::Free, Calls::Auto, "m", Limits { max_tokens: 256, max_turns: 8 }).unwrap();
    assert_eq!(report.first_difference, None, "{report:?}");
}

const LIMITS: Limits = Limits { max_tokens: 256, max_turns: 8 };

#[test]
fn the_same_call_with_the_same_result_is_told_then_ends_the_task_as_stuck() {
    let same: Vec<_> = (0..5).map(|i| calls(&[(&format!("c{i}"), "shell", "{\"command\":\"wc -l a\"}")], Finish::ToolCalls)).collect();
    let mut s = session("stuck", same, vec![]);
    match go(&mut s, Mode::Free, 8) {
        Outcome::Stuck(why) => assert!(why.contains("3 times") && why.contains("wc -l a"), "{why}"),
        other => panic!("{other:?}"),
    }
    assert_eq!(s.tools.ran.len(), 3, "the third call is run (its result is what makes it a repeat), no fourth");
    let requests = s.script.requests.borrow();
    assert_eq!(requests.len(), 3);
    let told = requests[2].messages.last().unwrap()["content"].as_str().unwrap().to_string();
    assert!(told.starts_with("ran shell\n[The same call gave the same result just before"), "{told}");
    let recorded = Journal::read(s.journal.path()).unwrap();
    assert!(recorded.iter().filter(|e| e.kind == Kind::ToolResult).all(|e| e.data["output"] == "ran shell"), "the journal keeps the result as it was");
    assert_eq!(recorded.last().unwrap().kind, Kind::Error);
    let report = verify(s.journal.path(), &Tools::default().specs(), &roomy(), Mode::Free, Calls::Auto, "m", LIMITS).unwrap();
    assert_eq!(report.first_difference, None, "a stuck session verifies as what it was");
}

const DOING: &str = "{\"items\":[{\"text\":\"look\",\"status\":\"done\"},{\"text\":\"repair calc.py\",\"status\":\"doing\"},{\"text\":\"test\",\"status\":\"pending\"}]}";
const DONE: &str = "{\"items\":[{\"text\":\"look\",\"status\":\"done\"},{\"text\":\"repair calc.py\",\"status\":\"done\"},{\"text\":\"test\",\"status\":\"done\"}]}";

fn plan(id: &str, items: &str) -> Result<Completion, ApiError> {
    calls(&[(id, "plan", items)], Finish::ToolCalls)
}

/// The session replayed from its journal is the one that ran.
fn verifies(s: &Session, setup: &Setup, mode: Mode, calls: Calls) {
    let report = verify(s.journal.path(), &Tools::default().specs(), setup, mode, calls, "m", LIMITS).unwrap();
    assert_eq!(report.first_difference, None);
}

/// Seen on real tasks: the plan says `doing`, the model announces the repair and calls nothing. It is told once, and
/// goes on.
#[test]
fn a_model_that_stops_with_its_plan_unfinished_is_told_once_and_goes_on() {
    let mut s = session("plan_told", vec![plan("c1", DOING), says("I will now repair calc.py."), calls(&[("c2", "shell", "{\"command\":\"fix\"}")], Finish::ToolCalls),
                                          plan("c3", DONE), says("Repaired.")], vec![]);
    assert_eq!(go(&mut s, Mode::Free, 8), Outcome::Done("Repaired.".to_string()));
    let requests = s.script.requests.borrow();
    let told = requests[2].messages.last().unwrap();
    assert_eq!(told["role"], "user");
    assert!(told["content"].as_str().unwrap().contains("unfinished steps"), "{told}");
    assert_eq!(requests[4].messages.iter().filter(|m| m["content"].as_str().is_some_and(|c| c.contains("unfinished steps"))).count(), 1);
    assert_eq!(kinds(&s).iter().filter(|k| **k == Kind::User).count(), 1, "the note is derived, never journaled");
    verifies(&s, &roomy(), Mode::Free, Calls::Auto);
}

#[test]
fn a_model_that_stops_again_with_its_plan_unfinished_is_stuck_never_done() {
    let mut s = session("plan_stuck", vec![plan("c1", DOING), says("I will now repair calc.py."), says("The repair comes next.")], vec![]);
    match go(&mut s, Mode::Free, 8) {
        Outcome::Stuck(why) => assert!(why.contains("[doing] repair calc.py") && why.contains("The repair comes next."), "{why}"),
        other => panic!("{other:?}"),
    }
    assert_eq!(*kinds(&s).last().unwrap(), Kind::Error);
    verifies(&s, &roomy(), Mode::Free, Calls::Auto);
}

/// One reminder a task: work done after it does not buy another.
#[test]
fn the_plan_reminder_is_given_once_a_task() {
    let mut s = session("plan_once", vec![plan("c1", DOING), says("Now."), calls(&[("c2", "look", "{}")], Finish::ToolCalls), says("Next.")], vec![]);
    assert!(matches!(go(&mut s, Mode::Free, 8), Outcome::Stuck(_)));
}

/// An empty answer has its own note first; the next one, the plan unfinished, is told of the plan; then stuck.
#[test]
fn empty_answers_do_not_end_a_task_whose_plan_is_unfinished_as_done() {
    let mut s = session("plan_empty", vec![plan("c1", DOING), says(""), says(""), says("")], vec![]);
    assert!(matches!(go(&mut s, Mode::Free, 8), Outcome::Stuck(_)));
    let requests = s.script.requests.borrow();
    let last = |i: usize| requests[i].messages.last().unwrap()["content"].as_str().unwrap().to_string();
    assert!(!last(2).contains("unfinished steps") && last(3).contains("unfinished steps"));
    drop(requests);
    verifies(&s, &roomy(), Mode::Free, Calls::Auto);
}

/// A task can be to write a plan: one never begun is told once, then the task ends.
#[test]
fn a_plan_never_begun_is_told_once_and_may_be_the_answer() {
    let mut s = session("plan_only", vec![plan("c1", "{\"items\":[{\"text\":\"look\",\"status\":\"pending\"}]}"), says("Here is the plan."), says("Only a plan was asked.")], vec![]);
    assert_eq!(go(&mut s, Mode::Free, 8), Outcome::Done("Only a plan was asked.".to_string()));
}

/// Where every turn is a call, the `answer` call is the stop: held the same way, in its result.
#[test]
fn an_answer_call_with_the_plan_unfinished_is_held_too() {
    let answer = |id: &str, text: &str| calls(&[(id, "answer", &format!("{{\"text\":\"{text}\"}}"))], Finish::ToolCalls);
    let mut s = session("plan_answer", vec![plan("c1", DOING), answer("c2", "I will repair."), answer("c3", "Soon.")], vec![]);
    match go_with(&mut s, Mode::Free, 8, Calls::Required) {
        Outcome::Stuck(why) => assert!(why.contains("Soon."), "{why}"),
        other => panic!("{other:?}"),
    }
    let requests = s.script.requests.borrow();
    let told = requests[2].messages.last().unwrap();
    assert!(told["role"] == "tool" && told["content"].as_str().unwrap().contains("unfinished steps"), "{told}");
    drop(requests);
    verifies(&s, &roomy(), Mode::Free, Calls::Required);
}

/// A journal of before the rule: a header without it replays what nibux did then.
#[test]
fn without_the_rule_an_unfinished_plan_ends_as_it_did() {
    let old = Setup { repeat: RepeatRule { plan_held: false, refusals_stop: false, ..RepeatRule::NEW }, ..roomy() };
    let mut s = session("plan_old", vec![plan("c1", DOING), says("I will now repair calc.py.")], vec![]);
    assert_eq!(go_in(&mut s, Mode::Free, 8, Calls::Auto, old.clone()), Outcome::Done("I will now repair calc.py.".to_string()));
    verifies(&s, &old, Mode::Free, Calls::Auto);
}

/// Three turns of refused calls end the task, each call different: no repeat, and no thirty turns.
#[test]
fn turns_of_refused_calls_end_the_task_as_stuck() {
    let refused: Vec<_> = (0..30).map(|i| calls(&[(&format!("c{i}"), "shell", &format!("{{\"command\":\"echo {i} > a\"}}"))], Finish::ToolCalls)).collect();
    let mut s = session("refused", refused, vec![false; 30]);
    match go(&mut s, Mode::ValidateAll, 30) {
        Outcome::Stuck(why) => assert!(why.contains("3 turns in a row") && why.contains("echo 2 > a") && why.contains("does not allow"), "{why}"),
        other => panic!("{other:?}"),
    }
    assert_eq!(s.script.requests.borrow().len(), 3);
    assert!(s.tools.ran.is_empty());
    verifies(&s, &roomy(), Mode::ValidateAll, Calls::Auto);
}

/// Something learned between two refusals starts the count again; reading the same thing again does not.
#[test]
fn a_refusal_counts_again_from_the_last_thing_learned() {
    let write = |i: usize| calls(&[(&format!("w{i}"), "shell", &format!("{{\"command\":\"echo {i} > a\"}}"))], Finish::ToolCalls);
    let look = |i: usize, n: usize| calls(&[(&format!("l{i}"), "look", &format!("{{\"n\":{n}}}"))], Finish::ToolCalls);
    let rules = |s: &mut Session| go(s, Mode::Default, 30);
    let mut s = session("refused_learned", vec![write(0), write(1), look(0, 0), write(2), write(3), says("It cannot be done here.")], vec![false; 4]);
    assert_eq!(rules(&mut s), Outcome::Done("It cannot be done here.".to_string()));
    let mut s = session("refused_same", vec![look(0, 0), write(0), look(1, 0), write(1), look(2, 1), write(2), look(3, 1), write(3), look(4, 0), write(4)], vec![false; 5]);
    assert!(matches!(rules(&mut s), Outcome::Stuck(_)));
    assert_eq!(s.script.requests.borrow().len(), 10);
}

#[test]
fn a_session_that_keeps_no_plan_declares_no_plan_tool() {
    let mut s = session("no-plan", vec![calls(&[("c1", "plan", "{\"items\":[{\"text\":\"x\",\"status\":\"doing\"}]}")], Finish::ToolCalls), says("Done.")], vec![]);
    let setup = Setup { keeps_plan: false, ..roomy() };
    assert_eq!(go_in(&mut s, Mode::Free, 8, Calls::Auto, setup), Outcome::Done("Done.".to_string()));
    let names: Vec<String> = s.script.requests.borrow()[0].tools.iter().map(|t| t["function"]["name"].as_str().unwrap().to_string()).collect();
    assert_eq!(names, vec!["shell", "look"]);
    assert!(!kinds(&s).contains(&Kind::Plan), "a plan call is then a call to a tool that does not exist: the tool set answers it");
    assert_eq!(s.tools.ran.len(), 1);
}

/// A budget the first turn's result overflows: 20 + 5 counted, the result's bytes, 256 for the answer.
fn tight() -> Setup {
    Setup { budget_tokens: 300, ..roomy() }
}

#[test]
fn a_conversation_that_would_overflow_is_compacted_by_the_models_own_summary() {
    let mut s = session("compact", vec![calls(&[("c1", "look", "{}")], Finish::ToolCalls), says("Summary: looked, nothing found."), says("Done.")], vec![]);
    assert_eq!(go_in(&mut s, Mode::Free, 8, Calls::Required, tight()), Outcome::Failed(
        format!("a call was required and the turn is not one (the server returned text: \"Done.\"){NOT_FORCED}")), "the summary was not taken for a turn");
    assert_eq!(kinds(&s), vec![Kind::SessionStart, Kind::User, Kind::Request, Kind::Response, Kind::Permission, Kind::ToolResult,
                               Kind::Request, Kind::Compaction, Kind::Request, Kind::Response, Kind::Error]);
    let requests = s.script.requests.borrow();
    let summary_request = &requests[1];
    assert!(summary_request.tools.is_empty() && summary_request.tool_choice.is_none() && !summary_request.one_call_a_turn,
            "the summary is asked as text: no tool, no forced call, even in a session where calls are required");
    assert!(summary_request.messages.last().unwrap()["content"].as_str().unwrap().contains("summary of the work so far"));
    assert_eq!(summary_request.max_tokens, Some(300 - 20 - 256), "the summary has its own bound: the budget less the first request and one answer");
    let after = &requests[2];
    let roles: Vec<&str> = after.messages.iter().map(|m| m["role"].as_str().unwrap()).collect();
    assert_eq!(roles, vec!["system", "user"]);
    let start = after.messages[1]["content"].as_str().unwrap();
    assert!(start.starts_with("Do the task.") && start.contains("Summary: looked, nothing found."), "{start}");
    assert_eq!(after.tool_choice.as_deref(), Some("required"), "the task's requests are as before");
    let compaction = &Journal::read(s.journal.path()).unwrap()[7];
    assert_eq!((compaction.data["upto_seq"].as_u64(), compaction.data["usage"]["completion"].as_u64()), (Some(5), Some(3)));
    drop(requests);
    let report = verify(s.journal.path(), &Tools::default().specs(), &tight(), Mode::Free, Calls::Required, "m", LIMITS).unwrap();
    assert_eq!(report.first_difference, None, "a compacted session verifies: the recorded summary is fed back");
    let report = verify(s.journal.path(), &Tools::default().specs(), &roomy(), Mode::Free, Calls::Required, "m", LIMITS).unwrap();
    assert!(report.first_difference.is_some(), "under another budget the context decides otherwise, and verify says so");
}

#[test]
fn a_summary_that_is_cut_or_empty_ends_the_task_by_name() {
    let cut = Ok(Completion { content: "Summary: loo".to_string(), tool_calls: vec![], finish: Finish::Length, usage: None });
    let mut s = session("compact-cut", vec![calls(&[("c1", "look", "{}")], Finish::ToolCalls), cut], vec![]);
    match go_in(&mut s, Mode::Free, 8, Calls::Auto, tight()) {
        Outcome::Failed(why) => assert!(why.contains("summary was cut"), "{why}"),
        other => panic!("{other:?}"),
    }
    assert!(!kinds(&s).contains(&Kind::Compaction), "a summary that is not whole is not recorded as one");
    let mut s = session("compact-empty", vec![calls(&[("c1", "look", "{}")], Finish::ToolCalls), says("  ")], vec![]);
    match go_in(&mut s, Mode::Free, 8, Calls::Auto, tight()) {
        Outcome::Failed(why) => assert!(why.contains("summary was empty"), "{why}"),
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_session_of_several_messages_verifies_message_by_message() {
    let same = |i: usize| calls(&[(&format!("c{i}"), "look", "{}")], Finish::ToolCalls);
    let mut s = session("two-tasks", vec![same(0), same(1), same(2), calls(&[("d1", "shell", "{\"command\":\"ls\"}")], Finish::ToolCalls), says("Two files.")], vec![]);
    assert!(matches!(go(&mut s, Mode::Free, 8), Outcome::Stuck(_)), "the first message ends stuck");
    let setup = roomy();
    let mut parts = Parts { journal: &mut s.journal, transport: &s.script, tools: &mut s.tools, asker: &mut s.asker, setup, mode: Mode::Free, rules: Rules::none(),
                            model: "m".to_string(), limits: LIMITS, calls: Calls::Auto, cancel: Cancel::new(), accept_slow: false };
    assert_eq!(run("And now list the files.", &mut parts, &mut |_| {}), Outcome::Done("Two files.".to_string()), "the session goes on");
    assert_eq!(kinds(&s).iter().filter(|k| **k == Kind::User).count(), 2);
    let report = verify(s.journal.path(), &Tools::default().specs(), &roomy(), Mode::Free, Calls::Auto, "m", LIMITS).unwrap();
    assert_eq!(report.first_difference, None, "both messages are replayed, the stuck one's own error is not taken for an answer");
}

#[test]
fn a_call_to_a_tool_no_spec_declares_is_answered_by_the_runner_and_verify_feeds_that_answer_back_in_its_place() {
    let mut s = session("undeclared", vec![calls(&[("c1", "nope", "{}"), ("c2", "look", "{}")], Finish::ToolCalls),
                                           calls(&[("c3", "plan", "{\"goal\":\"g\",\"items\":[]}")], Finish::ToolCalls), says("Done.")], vec![]);
    assert_eq!(go(&mut s, Mode::Free, 8), Outcome::Done("Done.".to_string()));
    assert_eq!(s.tools.ran.iter().map(|(n, _)| n.as_str()).collect::<Vec<_>>(), ["nope", "look"], "the runner answers the undeclared call itself");
    let report = verify(s.journal.path(), &Tools::default().specs(), &roomy(), Mode::Free, Calls::Auto, "m", LIMITS).unwrap();
    assert_eq!(report.first_difference, None, "the undeclared call's answer is fed back in its place, not the next call's");
}

/// The shell of `Tools`, with the subject the real tools brick gives it: rules are matched on its `command`.
struct RuledTools(Tools);
impl ToolRunner for RuledTools {
    fn specs(&self) -> Vec<ToolSpecView> {
        let mut specs = self.0.specs();
        specs[0].subject = Some(("command".to_string(), nibux_permissions::SubjectKind::Command));
        specs
    }
    fn run(&mut self, name: &str, arguments: &Value) -> (String, bool) {
        self.0.run(name, arguments)
    }
}

#[test]
fn a_rule_decides_a_call_through_the_loop_and_a_replay_reads_the_rules_the_session_recorded() {
    let rules = Rules::parse(r#"{"rules": [{"tool": "shell", "pattern": "make*", "verdict": "allow"}]}"#, "/p/.nibux/rules.json").unwrap();
    let dir = project("rules");
    let mut journal = Journal::create(&dir, "s1", json!({"rules": rules.to_json()}), Redactor::none()).unwrap();
    let script = Script::new(vec![calls(&[("c1", "shell", r#"{"command": "make test"}"#)], Finish::ToolCalls), says("Built.")]);
    let mut tools = RuledTools(Tools::default());
    let mut asker = Answers(vec![], vec![]);
    let mut parts = Parts { journal: &mut journal, transport: &script, tools: &mut tools, asker: &mut asker, setup: roomy(),
                            mode: Mode::Default, rules, model: "m".to_string(), limits: LIMITS, calls: Calls::Auto, cancel: Cancel::new(), accept_slow: false };
    assert_eq!(run("Build it.", &mut parts, &mut |_| {}), Outcome::Done("Built.".to_string()));
    assert!(asker.1.is_empty(), "the rule allowed it: nobody was asked");
    assert_eq!(tools.0.ran.len(), 1, "the call ran");
    let recorded = Journal::read(journal.path()).unwrap();
    let permission = recorded.iter().find(|e| e.kind == Kind::Permission).unwrap();
    assert_eq!(permission.data["verdict"], "allow");
    assert!(permission.data["rule"].as_str().unwrap().starts_with("rule 0 of /p/.nibux/rules.json"), "{}", permission.data["rule"]);
    let specs = RuledTools(Tools::default()).specs();
    let report = verify(journal.path(), &specs, &roomy(), Mode::Default, Calls::Auto, "m", LIMITS).unwrap();
    assert_eq!(report.first_difference, None, "the replay decides with the recorded rules");
    // the same record without its rules: the replay would have asked, and the difference is found
    let text = fs::read_to_string(journal.path()).unwrap();
    let first_line_end = text.find('\n').unwrap();
    let stripped_header = text[..first_line_end].replace(r#""rules":["#, r#""none":["#);
    assert_ne!(stripped_header, text[..first_line_end], "the header held the rules");
    let other = dir.join(".nibux").join("sessions").join("norules.jsonl");
    fs::write(&other, format!("{stripped_header}{}", &text[first_line_end..])).unwrap();
    let report = verify(&other, &specs, &roomy(), Mode::Default, Calls::Auto, "m", LIMITS).unwrap();
    assert!(report.first_difference.is_some(), "without the recorded rules the replay departs");
}

#[test]
fn an_answer_without_a_word_or_a_call_is_told_once_and_the_task_goes_on() {
    let mut s = session("empty", vec![says(""), says("Fixed the mean and added variance.")], vec![]);
    assert_eq!(go(&mut s, Mode::Free, 8), Outcome::Done("Fixed the mean and added variance.".to_string()));
    let requests = s.script.requests.borrow();
    assert_eq!(requests.len(), 2, "the empty answer did not end the task");
    let notes = |r: &Request| r.messages.iter().filter(|m| m["content"] == nibux_context::events::EMPTY_NOTE).count();
    assert_eq!((notes(&requests[0]), notes(&requests[1])), (0, 1), "told once, after the empty answer");
    assert_eq!(requests[1].messages.last().unwrap()["role"], "user");
}

#[test]
fn a_second_answer_without_a_word_ends_the_task_with_its_empty_answer() {
    let mut s = session("empty2", vec![says(""), says("")], vec![]);
    assert_eq!(go(&mut s, Mode::Free, 8), Outcome::Done(String::new()));
    assert_eq!(s.script.requests.borrow().len(), 2);
    let report = verify(s.journal.path(), &Tools::default().specs(), &roomy(), Mode::Free, Calls::Auto, "m", LIMITS).unwrap();
    assert_eq!(report.first_difference, None, "the note is derived from the journal: a replay rebuilds it");
}

#[test]
fn each_turn_ends_with_its_number_its_tokens_and_whether_the_grammar_shaped_it() {
    let mut s = session("turns", vec![calls(&[("c1", "shell", "{}")], Finish::ToolCalls), says("Done.")], vec![]);
    let mut seen = Vec::new();
    let mut parts = Parts { journal: &mut s.journal, transport: &s.script, tools: &mut s.tools, asker: &mut s.asker, setup: roomy(),
                            mode: Mode::Free, rules: Rules::none(), model: "m".to_string(), limits: LIMITS, calls: Calls::Auto, cancel: Cancel::new(), accept_slow: false };
    run("Do it.", &mut parts, &mut |e| if let nibux_loop::LoopEvent::Turn { number, generated, shaped, .. } = e { seen.push((*number, *generated, *shaped)) });
    assert_eq!(seen, [(1, 5, false), (2, 3, false)], "the scripted answers generated 5 then 3 tokens");
    let mut r = session("turns-required", vec![calls(&[("c1", "answer", r#"{"text": "Done."}"#)], Finish::ToolCalls)], vec![]);
    let mut shaped = Vec::new();
    let mut parts = Parts { journal: &mut r.journal, transport: &r.script, tools: &mut r.tools, asker: &mut r.asker, setup: roomy(),
                            mode: Mode::Free, rules: Rules::none(), model: "m".to_string(), limits: LIMITS, calls: Calls::Required, cancel: Cancel::new(), accept_slow: false };
    run("Do it.", &mut parts, &mut |e| if let nibux_loop::LoopEvent::Turn { shaped: on, .. } = e { shaped.push(*on) });
    assert_eq!(shaped, [true], "under calls required the server's grammar shaped the turn");
}

/// What a failure says when the server did not force a required call (design page §32).
const NOT_FORCED: &str = ": the server did not force the call (tool_choice \"required\"); with this server, run with --calls auto";

#[test]
fn a_required_call_answered_with_text_names_the_server_and_the_way() {
    let mut s = session("notforced", vec![says("I did it.")], vec![]);
    assert_eq!(go_in(&mut s, Mode::Free, 8, Calls::Required, roomy()),
               Outcome::Failed(format!("a call was required and the turn is not one (the server returned text: \"I did it.\"){NOT_FORCED}")));
}

#[test]
fn a_required_call_cut_by_the_token_bound_without_any_call_names_the_server_and_the_way() {
    let cut = Ok(Completion { content: "I will now ".to_string(), tool_calls: vec![], finish: Finish::Length, usage: None });
    let mut s = session("notforcedcut", vec![cut], vec![]);
    match go_in(&mut s, Mode::Free, 8, Calls::Required, roomy()) {
        Outcome::Cut(why) => assert!(why.contains("256") && why.contains("a call was required and none came") && why.ends_with(NOT_FORCED), "{why}"),
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_cut_turn_in_auto_mode_or_with_a_call_says_nothing_of_forcing() {
    let text = Ok(Completion { content: "I will now ".to_string(), tool_calls: vec![], finish: Finish::Length, usage: None });
    let mut auto = session("cutauto", vec![text], vec![]);
    let Outcome::Cut(why) = go(&mut auto, Mode::Free, 8) else { panic!("a cut") };
    assert!(!why.contains("force"), "{why}");
    let mut call = session("cutcall", vec![calls(&[("c1", "shell", "{\"command\":\"ls")], Finish::Length)], vec![]);
    let Outcome::Cut(why) = go_in(&mut call, Mode::Free, 8, Calls::Required, roomy()) else { panic!("a cut") };
    assert!(!why.contains("force"), "a call came, cut: the server did force it: {why}");
}

/// The session's sampling goes with every request and, when it is not the reproducible one, its request
/// event records it, so a replay under another sampling departs from the record.
#[test]
fn a_sampling_other_than_the_reproducible_one_is_sent_recorded_and_replayed() {
    let mut s = session("sampling", vec![says("Done.")], vec![]);
    let setup = Setup { sampling: Sampling { temperature: 0.7, top_p: Some(0.9), thinking: None }, ..roomy() };
    go_in(&mut s, Mode::Free, 8, Calls::Auto, setup.clone());
    assert_eq!(s.script.requests.borrow()[0].sampling, setup.sampling);
    let request = Journal::read(s.journal.path()).unwrap().into_iter().find(|e| e.kind == Kind::Request).unwrap();
    assert_eq!(request.data["sampling"], json!({"temperature": 0.7, "top_p": 0.9}));
    let specs = Tools::default().specs();
    assert_eq!(verify(s.journal.path(), &specs, &setup, Mode::Free, Calls::Auto, "m", LIMITS).unwrap().first_difference, None);
    assert!(verify(s.journal.path(), &specs, &roomy(), Mode::Free, Calls::Auto, "m", LIMITS).unwrap().first_difference.is_some());
    let mut plain = session("reproducible", vec![says("Done.")], vec![]);
    go(&mut plain, Mode::Free, 8);
    let request = Journal::read(plain.journal.path()).unwrap().into_iter().find(|e| e.kind == Kind::Request).unwrap();
    assert!(request.data.get("sampling").is_none(), "a reproducible request is recorded as before sampling options existed: {}", request.data);
}
