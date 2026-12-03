//! A server that will only run a very slow plan (CPU offload or the CPU alone on a machine with an accelerator, or an
//! estimate of an hour or more) waits for the person's consent: the loop asks once, resends the same request with the
//! consent, and the journal keeps both, so the consent holds for that model for the rest of the session and a replay
//! takes the same steps.
use nibux_api::{ApiError, Cancel, Completion, Delta, Finish, Request, SlowPlan, Transport, Usage};
use nibux_context::{PlanShown, RepeatRule, Sampling, Setup};
use nibux_journal::{Journal, Kind, Redactor};
use nibux_loop::{run, run_invoked, verify, Asker, Calls, Limits, Outcome, Parts, ToolRunner, ToolSpecView};
use nibux_permissions::{Mode, Rules};
use serde_json::{json, Value};
use std::cell::RefCell;
use std::collections::VecDeque;
use std::path::PathBuf;

const LIMITS: Limits = Limits { max_tokens: 256, max_turns: 8 };

struct Script {
    answers: RefCell<VecDeque<Result<Completion, ApiError>>>,
    requests: RefCell<Vec<Request>>,
}

impl Transport for Script {
    fn complete(&self, request: &Request, _on_delta: &mut dyn FnMut(&Delta), _cancel: &Cancel) -> Result<Completion, ApiError> {
        self.requests.borrow_mut().push(request.clone());
        self.answers.borrow_mut().pop_front().expect("the loop asked for more answers than the script holds")
    }
}

fn script(answers: Vec<Result<Completion, ApiError>>) -> Script {
    Script { answers: RefCell::new(answers.into()), requests: RefCell::new(Vec::new()) }
}

fn says(text: &str) -> Result<Completion, ApiError> {
    Ok(Completion { content: text.to_string(), tool_calls: vec![], finish: Finish::Stop, usage: Some(Usage { prompt_tokens: 10, completion_tokens: 3 }) })
}

fn slow() -> Result<Completion, ApiError> {
    let body = json!({"error": "slow_plan_consent_required", "model": "acme/big-32b", "strategy": "cpu_offload",
                      "strategy_label": "CPU offload (weights streamed from system RAM)", "estimate_s": 7200,
                      "estimate_display": "~2h 00m (~0.4 tok/s)", "estimate_rate": {"value": 0.4, "unit": "tok/s"},
                      "message": "Loading acme/big-32b requires CPU offload (estimated: ~2h 00m (~0.4 tok/s))."});
    Err(ApiError::SlowPlan(Box::new(SlowPlan { model: "acme/big-32b".to_string(),
                                      strategy_label: "CPU offload (weights streamed from system RAM)".to_string(),
                                      estimate_display: "~2h 00m (~0.4 tok/s)".to_string(),
                                      message: body["message"].as_str().unwrap().to_string(), body })))
}

struct NoTools;

impl ToolRunner for NoTools {
    fn specs(&self) -> Vec<ToolSpecView> {
        Vec::new()
    }
    fn run(&mut self, name: &str, _arguments: &Value) -> (String, bool) {
        panic!("no tool runs here, {name} was asked")
    }
}

/// Answers the consent question from a list (and remembers what it was shown); a tool question is not expected.
struct Consents(VecDeque<bool>, Vec<String>);

impl Asker for Consents {
    fn ask(&mut self, tool: &str, _arguments: &str, _rule: &str) -> bool {
        panic!("no tool call is decided here, {tool} was asked")
    }
    fn slow_plan(&mut self, plan: &SlowPlan) -> bool {
        self.1.push(format!("{} | {} | {}", plan.model, plan.strategy_label, plan.estimate_display));
        self.0.pop_front().expect("the person was asked more often than the test says")
    }
}

fn journal(name: &str, header: Value) -> Journal {
    let dir = std::env::temp_dir().join(format!("nibux-slow-{}-{}", name, std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    Journal::create(&dir, "s1", header, Redactor::none()).unwrap()
}

fn setup() -> Setup {
    Setup { instructions: "You are a coding agent.".to_string(), memory: None, tools: vec![], budget_tokens: 100_000, reply_tokens: 0,
            keeps_plan: false, plan_shown: PlanShown::InSystem, repeat: RepeatRule::NEW, sampling: Sampling::REPRODUCIBLE, compact_at: None }
}

fn task(journal: &mut Journal, script: &Script, asker: &mut Consents, accept_slow: bool, text: &str) -> Outcome {
    task_on("acme/big-32b", journal, script, asker, accept_slow, text)
}

fn task_on(model: &str, journal: &mut Journal, script: &Script, asker: &mut Consents, accept_slow: bool, text: &str) -> Outcome {
    let mut tools = NoTools;
    let mut parts = Parts { journal, transport: script, tools: &mut tools, asker, setup: setup(), mode: Mode::Free, rules: Rules::none(),
                            model: model.to_string(), limits: LIMITS, calls: Calls::Auto, cancel: Cancel::new(), accept_slow };
    run(text, &mut parts, &mut |_| {})
}

fn kinds(journal: &Journal) -> Vec<Kind> {
    Journal::read(journal.path()).unwrap().iter().map(|e| e.kind).collect()
}

fn replays(journal: &Journal) -> Option<String> {
    verify(journal.path(), &[], &setup(), Mode::Free, Calls::Auto, "acme/big-32b", LIMITS).unwrap().first_difference
}

fn path(journal: &Journal) -> PathBuf {
    journal.path().to_path_buf()
}

#[test]
fn a_yes_resends_the_same_request_once_with_the_consent_and_the_task_goes_on() {
    let mut j = journal("yes", json!({}));
    let s = script(vec![slow(), says("Done.")]);
    let mut asker = Consents(VecDeque::from([true]), vec![]);
    assert_eq!(task(&mut j, &s, &mut asker, false, "Do the task."), Outcome::Done("Done.".to_string()));
    assert_eq!(asker.1, vec!["acme/big-32b | CPU offload (weights streamed from system RAM) | ~2h 00m (~0.4 tok/s)"]);
    let sent = s.requests.borrow();
    assert_eq!((sent.len(), sent[0].accept_slow, sent[1].accept_slow), (2, false, true));
    assert_eq!(sent[0].messages, sent[1].messages, "the very same request is sent again");
    assert_eq!(kinds(&j), vec![Kind::SessionStart, Kind::User, Kind::Request, Kind::Error, Kind::Consent, Kind::Request, Kind::Response]);
    let events = Journal::read(&path(&j)).unwrap();
    assert_eq!(events[3].data["slow_plan"]["estimate_s"], 7200, "the server's words are kept whole");
    assert_eq!(events[4].data["answer"], true);
    assert_eq!(events[5].data["accept_slow"], true, "the record says the request carried the consent");
    assert!(events[2].data.get("accept_slow").is_none(), "a request without the consent records nothing new");
    assert_eq!(replays(&j), None);
}

#[test]
fn a_no_stops_the_task_with_the_estimate_and_the_way_to_consent_and_nothing_is_resent() {
    let mut j = journal("no", json!({}));
    let s = script(vec![slow()]);
    let mut asker = Consents(VecDeque::from([false]), vec![]);
    let Outcome::NeedsConsent(why) = task(&mut j, &s, &mut asker, false, "Do the task.") else { panic!("a no must stop the task by name") };
    assert!(why.contains("~2h 00m (~0.4 tok/s)") && why.contains("CPU offload"), "{why}");
    assert!(why.contains("--accept-slow"), "the words say how to consent: {why}");
    assert_eq!(s.requests.borrow().len(), 1);
    assert_eq!(kinds(&j), vec![Kind::SessionStart, Kind::User, Kind::Request, Kind::Error, Kind::Consent]);
    assert_eq!(replays(&j), None);
}

#[test]
fn a_refusal_names_the_engines_offload_and_says_no_estimate_when_the_server_has_none() {
    let plan = nibux_api::SlowPlan::from_body(json!({"error": "slow_plan_consent_required", "model": "ibm/granite-1b",
        "strategy": "zero3", "strategy_label": "CPU offload (weights streamed from system RAM)", "estimate_display": "unknown"})).unwrap();
    assert_eq!(nibux_loop::slow_plan_refused(&plan),
               "not started: ibm/granite-1b would run with CPU offload (weights streamed from system RAM), engine strategy zero3 \
                (no estimate from the server). This may take a very long time. Re-run with --accept-slow to proceed.");
}

#[test]
fn a_consent_given_once_holds_for_the_later_tasks_of_the_session() {
    let mut j = journal("holds", json!({}));
    let s = script(vec![slow(), says("One."), says("Two.")]);
    let mut asker = Consents(VecDeque::from([true]), vec![]);
    task(&mut j, &s, &mut asker, false, "First.");
    assert_eq!(task(&mut j, &s, &mut asker, false, "Second."), Outcome::Done("Two.".to_string()));
    assert!(s.requests.borrow()[2].accept_slow, "the second task's first request carries the consent");
    assert_eq!(asker.1.len(), 1, "the person is asked once");
    assert_eq!(replays(&j), None);
}

#[test]
fn a_consent_holds_for_its_model_only_and_another_model_asks_again() {
    let mut j = journal("per-model", json!({}));
    let s = script(vec![slow(), says("One."), slow()]);
    let mut asker = Consents(VecDeque::from([true, false]), vec![]);
    assert_eq!(task_on("acme/big-32b", &mut j, &s, &mut asker, false, "First."), Outcome::Done("One.".to_string()));
    let second = task_on("acme/other-70b", &mut j, &s, &mut asker, false, "Second.");
    assert!(matches!(second, Outcome::NeedsConsent(_)), "{second:?}");
    assert!(!s.requests.borrow()[2].accept_slow, "the yes for acme/big-32b does not travel with acme/other-70b");
    assert_eq!(asker.1.len(), 2, "the person is asked again for the other model");
    let events = Journal::read(&path(&j)).unwrap();
    let consents: Vec<_> = events.iter().filter(|e| e.kind == Kind::Consent).map(|e| e.data["model"].clone()).collect();
    assert_eq!(consents, [json!("acme/big-32b"), json!("acme/other-70b")], "each answer names the model it is for");
}

#[test]
fn a_consent_given_up_front_is_sent_from_the_first_request_and_a_second_refusal_ends_the_task_without_a_loop() {
    let mut j = journal("upfront", json!({"accept_slow": true}));
    let s = script(vec![slow()]);
    let mut asker = Consents(VecDeque::new(), vec![]);
    let Outcome::Failed(why) = task(&mut j, &s, &mut asker, true, "Do the task.") else { panic!("a refusal despite the consent fails") };
    assert!(why.contains("consent"), "{why}");
    assert!(s.requests.borrow()[0].accept_slow);
    assert!(asker.1.is_empty(), "nobody is asked when the consent was given before");
    assert_eq!(replays(&j), None, "the replay reads the up-front consent from the header");
}

#[test]
fn a_consent_given_when_a_session_is_continued_is_recorded_in_the_task_and_replays_from_there() {
    let mut j = journal("continued", json!({}));
    let s = script(vec![says("Done.")]);
    let mut asker = Consents(VecDeque::new(), vec![]);
    let mut tools = NoTools;
    let invoked = json!({"rules": [], "model": "acme/big-32b", "accept_slow": true});
    let mut parts = Parts { journal: &mut j, transport: &s, tools: &mut tools, asker: &mut asker, setup: setup(), mode: Mode::Free,
                            rules: Rules::none(), model: "acme/big-32b".to_string(), limits: LIMITS, calls: Calls::Auto,
                            cancel: Cancel::new(), accept_slow: true };
    assert_eq!(run_invoked("Do the task.", &invoked, &mut parts, &mut |_| {}), Outcome::Done("Done.".to_string()));
    assert!(s.requests.borrow()[0].accept_slow);
    assert_eq!(replays(&j), None, "the header says nothing; the task's event does");
}
