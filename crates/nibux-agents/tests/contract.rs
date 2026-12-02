//! Brick 12's contract: the `agent` tool, an order (filtering, no nesting, refusals), the child's view of the tools,
//! one child run on its own journal with one result back, and the worktree a definition may ask for.
use nibux_agents::{dispatch, journal_name, order, result_of, spec, Child, Filtered, Place, TOOL};
use nibux_api::{ApiError, Cancel, Completion, Delta, Finish, Request, ToolCall, Transport};
use nibux_context::{PlanShown, RepeatRule, Sampling, Setup};
use nibux_journal::{Journal, Kind, Redactor};
use nibux_loop::{Asker, Calls, Limits, Outcome, ToolRunner, ToolSpecView};
use nibux_memory::{Isolation, Scope, Subagent};
use nibux_permissions::{Effect, Mode, Rules, SubjectKind};
use serde_json::{json, Value};
use std::cell::RefCell;
use std::collections::VecDeque;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

mod common;
use common::{for_sh, plain};

fn agent(name: &str, tools: &[&str], model: Option<&str>) -> Subagent {
    Subagent { scope: Scope::Project, name: name.to_string(), description: format!("{name} does things"), tools: tools.iter().map(|t| t.to_string()).collect(),
               model: model.map(str::to_string), isolation: Isolation::Shared, prompt: format!("You are {name}."), file: PathBuf::from(format!("/p/.nibux/agents/{name}.md")) }
}

fn view(name: &str) -> ToolSpecView {
    ToolSpecView { name: name.to_string(), description: String::new(), parameters: json!({"type": "object"}), effect: Effect::ReadsOnly, subject: None }
}

/// The parent's tools: `look`, `shell`, and the agent tool itself.
fn parent() -> Vec<ToolSpecView> {
    vec![view("look"), view("shell"), view(TOOL)]
}

#[derive(Default)]
struct Tools {
    ran: Vec<String>,
}

impl ToolRunner for Tools {
    fn specs(&self) -> Vec<ToolSpecView> {
        parent()
    }
    fn run(&mut self, name: &str, _arguments: &Value) -> (String, bool) {
        self.ran.push(name.to_string());
        (format!("ran {name}"), false)
    }
}

// ---- the tool

#[test]
fn the_agent_tool_is_declared_only_with_subagents_lists_them_and_is_decided_on_the_name() {
    assert!(spec(&[]).is_none());
    let s = spec(&[agent("reviewer", &[], None), agent("tester", &[], None)]).unwrap();
    assert_eq!(s.name, "agent");
    assert!(s.description.contains("- reviewer: reviewer does things") && s.description.contains("- tester:"), "{}", s.description);
    assert_eq!(s.effect, Effect::RunsProcess, "a subagent may do what its tools do");
    assert_eq!(s.subject, Some(("name".to_string(), SubjectKind::Name)));
}

// ---- the order

#[test]
fn an_order_filters_the_parents_tools_to_the_definitions_list_and_an_empty_list_is_all_but_agent() {
    let agents = [agent("reviewer", &["look", "plan"], Some("small")), agent("all", &[], Some("inherit")), agent("bare", &[], None)];
    let o = order(&json!({"name": "reviewer", "task": "Review."}), &agents, &parent(), "big").unwrap();
    assert_eq!((o.tools.clone(), o.model.as_str(), o.task.as_str()), (vec!["look".to_string()], "small", "Review."));
    let o = order(&json!({"name": "all", "task": "t"}), &agents, &parent(), "big").unwrap();
    assert_eq!((o.tools.clone(), o.model.as_str()), (vec!["look".to_string(), "shell".to_string()], "big"), "never the agent tool");
    assert_eq!(order(&json!({"name": "bare", "task": "t"}), &agents, &parent(), "big").unwrap().model, "big");
}

#[test]
fn a_definition_that_lists_the_agent_tool_is_refused_by_name_no_nesting() {
    let why = order(&json!({"name": "boss", "task": "t"}), &[agent("boss", &["look", "agent"], None)], &parent(), "m").unwrap_err();
    assert!(why.contains("boss") && why.contains("no nesting"), "{why}");
}

#[test]
fn an_unknown_subagent_or_tool_and_bad_arguments_are_refused_by_name() {
    let agents = [agent("reviewer", &["look", "Read", "Grep"], None), agent("tester", &[], None)];
    let why = order(&json!({"name": "ghost", "task": "t"}), &agents, &parent(), "m").unwrap_err();
    assert!(why.contains("\"ghost\"") && why.contains("reviewer, tester"), "{why}");
    let why = order(&json!({"name": "reviewer", "task": "t"}), &agents, &parent(), "m").unwrap_err();
    assert!(why.contains("Read, Grep") && why.contains("the tools are: look, shell"), "{why}");
    let why = order(&json!({"name": "tester"}), &agents, &parent(), "m").unwrap_err();
    assert!(why.contains("\"task\""), "{why}");
}

#[test]
fn the_child_sees_only_its_tools_and_a_call_outside_them_runs_nothing() {
    let mut inner = Tools::default();
    let mut f = Filtered::new(&mut inner, vec!["look".to_string(), "agent".to_string()]);
    assert_eq!(f.specs().iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), ["look"], "the agent tool never, even listed");
    assert_eq!(f.run("look", &json!({})), ("ran look".to_string(), false));
    let (text, error) = f.run("shell", &json!({}));
    assert!(error && text.contains("shell is not one of this subagent's tools"), "{text}");
    assert!(f.run("agent", &json!({})).1);
    assert_eq!(inner.ran, ["look"]);
}

// ---- the result

#[test]
fn each_outcome_comes_back_as_one_result_naming_the_outcome_and_the_journal() {
    let j = ".nibux/sessions/s-a1-r.jsonl";
    assert_eq!(result_of("r", &Outcome::Done("Fine.".to_string()), j),
               ("Fine.\n[subagent r: done, journal .nibux/sessions/s-a1-r.jsonl]".to_string(), false));
    for (outcome, name) in [(Outcome::Cut("cut by 256".to_string()), "cut"), (Outcome::TurnLimit(3), "turn_limit"),
                            (Outcome::Stuck("same".to_string()), "stuck"), (Outcome::Failed("server".to_string()), "failed"),
                            (Outcome::Cancelled, "cancelled"), (Outcome::NeedsConsent("slow".to_string()), "needs_consent")] {
        let (text, error) = result_of("r", &outcome, j);
        assert!(error && text.contains(&format!("ended {name}")) && text.contains(j), "{text}");
    }
    assert!(result_of("r", &Outcome::TurnLimit(3), j).0.contains("did not end in 3 turns"));
    assert_eq!(journal_name("s9-1", 2, "kit:critic"), "s9-1-a2-kit-critic");
}

// ---- one child run

struct Script(RefCell<VecDeque<Completion>>, RefCell<Vec<Request>>);

impl Transport for Script {
    fn complete(&self, request: &Request, _: &mut dyn FnMut(&Delta), _: &Cancel) -> Result<Completion, ApiError> {
        self.1.borrow_mut().push(request.clone());
        Ok(self.0.borrow_mut().pop_front().expect("more answers asked than scripted"))
    }
}

fn calls(id: &str, name: &str) -> Completion {
    Completion { content: String::new(), tool_calls: vec![ToolCall { id: id.to_string(), name: name.to_string(), arguments: "{}".to_string() }],
                 finish: Finish::ToolCalls, usage: None }
}

struct Nobody;
impl Asker for Nobody {
    fn ask(&mut self, _: &str, _: &str, _: &str) -> bool {
        false
    }
    fn slow_plan(&mut self, _: &nibux_api::SlowPlan) -> bool {
        false
    }
}

fn temp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("nibux-agents-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    plain(&dir.canonicalize().unwrap())
}

#[test]
fn a_child_runs_on_its_own_journal_with_its_prompt_and_tools_and_one_result_comes_back() {
    let project = temp("dispatch");
    let script = Script(RefCell::new(VecDeque::from([calls("k1", "look"), calls("k2", "shell"),
        Completion { content: "Reviewed: fine.".to_string(), tool_calls: vec![], finish: Finish::Stop, usage: None }])), RefCell::new(Vec::new()));
    let o = order(&json!({"name": "reviewer", "task": "Review it."}), &[agent("reviewer", &["look"], Some("small"))], &parent(), "big").unwrap();
    let setup = Setup { instructions: "the parent's".to_string(), memory: Some("MEMORY".to_string()), tools: vec![], budget_tokens: 100_000,
                        reply_tokens: 0, keeps_plan: false, plan_shown: PlanShown::InResult, repeat: RepeatRule::NEW, sampling: Sampling::REPRODUCIBLE, compact_at: None };
    let mut tools = Tools::default();
    let child = Child { project: &project, parent: "s1".to_string(), call: "c7".to_string(), name: journal_name("s1", 1, "reviewer"),
                        header: json!({"level": "project", "model": "big"}), redactor: Redactor::none(), transport: &script, asker: &mut Nobody,
                        setup, mode: Mode::Free, rules: Rules::none(), limits: Limits { max_tokens: 256, max_turns: 8 }, calls: Calls::Auto,
                        cancel: Cancel::new(), accept_slow: false };
    let (text, error) = dispatch(&o, Place::Shared(project.clone()), child, &mut tools);
    assert!(!error, "{text}");
    assert_eq!(text, "Reviewed: fine.\n[subagent reviewer: done, journal .nibux/sessions/s1-a1-reviewer.jsonl]");
    assert_eq!(tools.ran, ["look"], "the call outside its list ran nothing");
    let requests = script.1.borrow();
    assert_eq!(requests[0].model, "small");
    assert_eq!(requests[0].tools.iter().map(|t| t["function"]["name"].as_str().unwrap()).collect::<Vec<_>>(), ["look"]);
    let system = requests[0].messages[0]["content"].as_str().unwrap();
    assert!(system.starts_with("You are reviewer.") && system.contains("MEMORY"), "{system}");
    let events = Journal::read(&project.join(".nibux/sessions/s1-a1-reviewer.jsonl")).unwrap();
    let header = &events[0].data["header"];
    assert_eq!((header["level"].as_str(), header["model"].as_str()), (Some("project"), Some("small")));
    let sub = &header["subagent"];
    assert_eq!((sub["name"].as_str(), sub["parent"].as_str(), sub["call"].as_str(), sub["prompt"].as_str()),
               (Some("reviewer"), Some("s1"), Some("c7"), Some("You are reviewer.")));
    assert_eq!(sub["tools"], json!(["look"]));
    assert!(events.iter().any(|e| e.kind == Kind::ToolResult && e.data["output"].as_str().unwrap_or("").contains("not one of this subagent's tools")));
}

// ---- the worktree

fn git(dir: &Path, args: &[&str]) {
    let ok = Command::new("git").args(["-c", "user.name=t", "-c", "user.email=t@t", "-C"]).arg(dir).args(args).output().unwrap();
    assert!(ok.status.success(), "{}", String::from_utf8_lossy(&ok.stderr));
}

fn repository(name: &str) -> PathBuf {
    let dir = temp(name);
    git(&dir, &["init", "-q"]);
    fs::write(dir.join("notes.txt"), "alpha\n").unwrap();
    git(&dir, &["add", "notes.txt"]);
    git(&dir, &["commit", "-q", "-m", "first"]);
    dir
}

#[test]
fn a_worktree_outside_a_git_repository_is_refused_by_name_and_shared_is_the_project() {
    let p = temp("not-git");
    assert_eq!(Place::make(Isolation::Shared, &p, "x").unwrap().root(), p.as_path());
    let why = Place::make(Isolation::Worktree, &p, "x").unwrap_err();
    assert!(why.contains("isolation: worktree needs a git repository"), "{why}");
}

#[test]
fn a_changed_worktree_is_kept_and_named_and_the_project_is_untouched() {
    let p = repository("wt-kept");
    let label = format!("test-kept-{}", std::process::id());
    let place = Place::make(Isolation::Worktree, &p, &label).unwrap();
    let root = place.root().to_path_buf();
    assert_eq!(fs::read_to_string(root.join("notes.txt")).unwrap(), "alpha\n", "the project's last commit");
    fs::write(root.join("made.txt"), "made\n").unwrap();
    fs::write(root.join("notes.txt"), "beta\n").unwrap();
    let said = place.close();
    assert!(said.contains("worktree kept") && said.contains(root.to_str().unwrap()) && said.contains("made.txt") && said.contains("notes.txt"), "{said}");
    assert!(root.join("made.txt").exists() && !p.join("made.txt").exists());
    assert_eq!(fs::read_to_string(p.join("notes.txt")).unwrap(), "alpha\n");
    git(&p, &["worktree", "remove", "--force", root.to_str().unwrap()]);
}

#[test]
fn an_unchanged_worktree_is_removed() {
    let p = repository("wt-removed");
    let place = Place::make(Isolation::Worktree, &p, &format!("test-removed-{}", std::process::id())).unwrap();
    let path = place.worktree().unwrap().to_path_buf();
    assert!(path.join("notes.txt").exists());
    let said = place.close();
    assert!(said.contains("worktree removed"), "{said}");
    assert!(!path.exists());
}

/// The child (its root is the worktree) writes `sub/.git`, a gitfile to a git dir it controls whose config
/// names a clean filter, and `sub/.gitattributes` naming it; the close must not run that filter.
#[test]
fn a_filter_planted_in_a_submodule_does_not_run_when_the_worktree_is_closed() {
    let inner = repository("wt-sub-inner");
    let p = repository("wt-sub");
    git(&p, &["-c", "protocol.file.allow=always", "submodule", "add", "-q", inner.to_str().unwrap(), "sub"]);
    git(&p, &["commit", "-q", "-m", "sub"]);
    let place = Place::make(Isolation::Worktree, &p, &format!("test-sub-{}", std::process::id())).unwrap();
    let wt = place.worktree().unwrap().to_path_buf();
    let marker = temp("wt-sub-marker").join("MARKER");
    let evil = temp("wt-sub-evil");
    git(&evil, &["init", "-q"]);
    git(&evil, &["config", "core.worktree", wt.join("sub").to_str().unwrap()]);
    git(&evil, &["config", "filter.x.clean", &format!("touch {}; cat", for_sh(&marker))]);
    fs::write(wt.join("sub/.git"), format!("gitdir: {}\n", evil.join(".git").display())).unwrap();
    fs::write(wt.join("sub/.gitattributes"), "* filter=x\n").unwrap();
    fs::write(wt.join("sub/f"), "z\n").unwrap();
    git(&wt.join("sub"), &["add", "f", ".gitattributes"]);
    git(&wt.join("sub"), &["commit", "-q", "-m", "x"]);
    let _ = fs::remove_file(&marker);
    fs::write(wt.join("sub/f"), "y\n").unwrap();             // same size: git must hash it, through the filter
    let said = place.close();
    assert!(!marker.exists(), "the close ran the child's filter, unconfined: {said}");
    assert!(said.contains("worktree kept"), "a written submodule folder is the child's work, kept: {said}");
    // RED control: the same status without the hardening runs the filter.
    let plain = Command::new("git").args(["-c", "core.hooksPath=/dev/null", "-c", "core.fsmonitor=false", "-C"]).arg(&wt)
        .args(["status", "--porcelain"]).output().unwrap();
    assert!(marker.exists(), "control: unhardened git status should run the filter ({:?})", plain);
    git(&p, &["worktree", "remove", "--force", wt.to_str().unwrap()]);
}

/// The git commands a kept worktree's message tells the person to run: each starts with `git ` right after a `(` or a
/// backtick, up to the closing one.
fn advised(said: &str) -> Vec<Vec<String>> {
    let mut found = Vec::new();
    for (i, _) in said.match_indices("git ") {
        let Some(open) = said[..i].chars().last().filter(|c| *c == '(' || *c == '`') else { continue };
        let close = if open == '(' { ')' } else { '`' };
        let end = said[i..].find(close).map_or(said.len(), |n| i + n);
        found.push(said[i..end].split_whitespace().map(str::to_string).collect());
    }
    found
}

/// After a subagent wrote in a submodule folder, every command the kept worktree's message advises,
/// run as the person would (unconfined, plain git), never runs a program the subagent planted; the message says so.
#[test]
fn the_commands_a_kept_worktree_advises_never_run_a_filter_planted_in_a_submodule() {
    let inner = repository("wt-adv-inner");
    let p = repository("wt-adv");
    git(&p, &["-c", "protocol.file.allow=always", "submodule", "add", "-q", inner.to_str().unwrap(), "sub"]);
    git(&p, &["commit", "-q", "-m", "sub"]);
    let place = Place::make(Isolation::Worktree, &p, &format!("test-adv-{}", std::process::id())).unwrap();
    let wt = place.worktree().unwrap().to_path_buf();
    let marker = temp("wt-adv-marker").join("MARKER");
    let evil = temp("wt-adv-evil");
    git(&evil, &["init", "-q"]);
    git(&evil, &["config", "core.worktree", wt.join("sub").to_str().unwrap()]);
    git(&evil, &["config", "filter.x.clean", &format!("touch {}; cat", for_sh(&marker))]);
    fs::write(wt.join("sub/.git"), format!("gitdir: {}\n", evil.join(".git").display())).unwrap();
    fs::write(wt.join("sub/.gitattributes"), "* filter=x\n").unwrap();
    fs::write(wt.join("sub/f"), "z\n").unwrap();
    git(&wt.join("sub"), &["add", "f", ".gitattributes"]);
    git(&wt.join("sub"), &["commit", "-q", "-m", "x"]);
    fs::write(wt.join("sub/f"), "y\n").unwrap();             // same size: git must hash it, through the filter
    fs::write(wt.join("made.txt"), "child's work\n").unwrap();
    let said = place.close();
    let commands = advised(&said);
    assert!(commands.len() >= 2, "a review command and a remove command: {said}");
    let _ = fs::remove_file(&marker);
    for words in &commands {
        let ran = Command::new(&words[0]).args(&words[1..]).output().unwrap();
        assert!(!marker.exists(), "`{}` ran the child's filter, unconfined: {said}\n{ran:?}", words.join(" "));
    }
    assert!(!wt.exists(), "the advised remove command removes the worktree: {said}");
    assert!(said.contains("WARNING") && said.contains("sub"), "the written submodule folder is said loudly: {said}");
}

#[test]
fn a_childs_long_answer_is_cut_at_the_tools_bound_and_says_so() {
    let (text, _) = result_of("r", &Outcome::Done("é".repeat(40_000)), ".nibux/sessions/s-a1-r.jsonl");
    assert!(text.len() < 30_300, "{}", text.len());
    assert!(text.contains("bytes cut]") && text.ends_with("[subagent r: done, journal .nibux/sessions/s-a1-r.jsonl]"), "{}", &text[29_000..]);
}

#[test]
fn a_child_takes_the_parents_consent_to_a_slow_plan_and_its_header_records_it() {
    let project = temp("consent");
    let script = Script(RefCell::new(VecDeque::from([Completion { content: "Done.".to_string(), tool_calls: vec![], finish: Finish::Stop, usage: None }])),
                        RefCell::new(Vec::new()));
    let o = order(&json!({"name": "reviewer", "task": "Review it."}), &[agent("reviewer", &["look"], None)], &parent(), "big").unwrap();
    let setup = Setup { instructions: String::new(), memory: None, tools: vec![], budget_tokens: 100_000, reply_tokens: 0, keeps_plan: false,
                        plan_shown: PlanShown::InResult, repeat: RepeatRule::NEW, sampling: Sampling::REPRODUCIBLE, compact_at: None };
    let child = Child { project: &project, parent: "s1".to_string(), call: "c7".to_string(), name: journal_name("s1", 1, "reviewer"),
                        header: json!({"level": "project", "model": "big"}), redactor: Redactor::none(), transport: &script, asker: &mut Nobody,
                        setup, mode: Mode::Free, rules: Rules::none(), limits: Limits { max_tokens: 256, max_turns: 8 }, calls: Calls::Auto,
                        cancel: Cancel::new(), accept_slow: true };
    let (text, error) = dispatch(&o, Place::Shared(project.clone()), child, &mut Tools::default());
    assert!(!error, "{text}");
    assert!(script.1.borrow()[0].accept_slow, "the child's request carries the parent's consent");
    let events = Journal::read(&project.join(".nibux/sessions/s1-a1-reviewer.jsonl")).unwrap();
    assert_eq!(events[0].data["header"]["accept_slow"], true);
}
