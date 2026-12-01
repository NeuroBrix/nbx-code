//! What the next request contains, decided from the journal's events alone.
use nibux_context::{events, next_request, plan_tool, read_plan, standing_repeat, ContextError, Next, PlanShown, RepeatBy, RepeatRule, Repeat, RequestParts,
                    Sampling, Setup};
use nibux_journal::{Event, Kind};
use serde_json::{json, Value};

fn ev(seq: u64, kind: Kind, data: Value) -> Event {
    Event { seq, t_ms: 0, kind, data }
}

fn setup() -> Setup {
    Setup { instructions: "You are a coding agent.".to_string(), memory: None, tools: vec![json!({"type": "function", "function": {"name": "shell"}})],
            budget_tokens: 4096, reply_tokens: 256, keeps_plan: true, plan_shown: PlanShown::InSystem, repeat: RepeatRule::NEW, sampling: Sampling::REPRODUCIBLE, compact_at: None }
}

/// The task's next request (the test fails when the context asks for a compaction instead).
fn asked(events: &[Event], setup: &Setup) -> RequestParts {
    match next_request(events, setup).unwrap() {
        Next::Ask(parts) => parts,
        other => panic!("{other:?}"),
    }
}

fn session() -> Vec<Event> {
    vec![ev(0, Kind::SessionStart, json!({"session": "s1", "header": {}})),
         ev(1, Kind::User, events::user("Fix the failing test.")),
         ev(2, Kind::Request, json!({"n": 2})),
         ev(3, Kind::Response, events::response("I will look.", &[("call_1", "shell", "{\"command\":\"ls\"}")], Some((120, 9)))),
         ev(4, Kind::Permission, json!({"call": "call_1", "verdict": "allow"})),
         ev(5, Kind::ToolResult, events::tool_result("call_1", "a.txt\nb.txt", false)),
         ev(6, Kind::Response, events::response("Two files.", &[], Some((150, 4))))]
}

#[test]
fn the_messages_are_the_conversation_in_order_and_nothing_else() {
    let parts = asked(&session(), &setup());
    let roles: Vec<&str> = parts.messages.iter().map(|m| m["role"].as_str().unwrap()).collect();
    assert_eq!(roles, vec!["system", "user", "assistant", "tool", "assistant"]);
    assert_eq!(parts.messages[1]["content"], "Fix the failing test.");
    let call = &parts.messages[2]["tool_calls"][0];
    assert_eq!((call["id"].clone(), call["type"].clone()), (json!("call_1"), json!("function")));
    assert_eq!((call["function"]["name"].clone(), call["function"]["arguments"].clone()), (json!("shell"), json!("{\"command\":\"ls\"}")));
    assert_eq!((parts.messages[3]["tool_call_id"].clone(), parts.messages[3]["content"].clone()), (json!("call_1"), json!("a.txt\nb.txt")));
    assert!(parts.messages[4].get("tool_calls").is_none(), "an answer without calls carries no tool_calls field");
    assert_eq!(parts.tools, setup().tools);
}

#[test]
fn the_system_message_carries_the_instructions_the_project_memory_and_the_plan() {
    let mut s = setup();
    s.memory = Some("Run tests with `make check`.".to_string());
    let mut events_ = session();
    events_.push(ev(7, Kind::Plan, events::plan(&[("read the test", "done"), ("fix it", "doing"), ("run it", "pending")])));
    let system = asked(&events_, &s).messages[0]["content"].as_str().unwrap().to_string();
    assert!(system.starts_with("You are a coding agent."));
    assert!(system.contains("The instruction files (nibux.md") && !system.contains("NEUROBRIX.md") && system.contains("Run tests with `make check`."), "{system}");
    assert!(system.contains("[done] read the test") && system.contains("[doing] fix it") && system.contains("[pending] run it"), "{system}");
    let without = asked(&session(), &setup()).messages[0]["content"].as_str().unwrap().to_string();
    assert!(!without.contains("instruction files") && !without.contains("plan"), "nothing is said of a memory or a plan that does not exist: {without}");
}

#[test]
fn the_latest_plan_is_the_plan() {
    let mut events_ = session();
    events_.push(ev(7, Kind::Plan, events::plan(&[("a", "doing")])));
    events_.push(ev(8, Kind::Plan, events::plan(&[("a", "done"), ("b", "doing")])));
    let system = asked(&events_, &setup()).messages[0]["content"].as_str().unwrap().to_string();
    assert!(system.contains("[done] a") && system.contains("[doing] b") && !system.contains("[doing] a"), "{system}");
}

#[test]
fn a_plan_the_model_writes_is_read_or_refused_by_name() {
    assert_eq!(plan_tool()["function"]["name"], "plan");
    let good = read_plan(&json!({"items": [{"text": "one", "status": "doing"}, {"text": "two", "status": "pending"}]})).unwrap();
    assert_eq!(good, events::plan(&[("one", "doing"), ("two", "pending")]));
    let bad_status = read_plan(&json!({"items": [{"text": "one", "status": "started"}]})).unwrap_err();
    assert!(bad_status.contains("started") && bad_status.contains("pending, doing, done"), "{bad_status}");
    let two_doing = read_plan(&json!({"items": [{"text": "a", "status": "doing"}, {"text": "b", "status": "doing"}]})).unwrap_err();
    assert!(two_doing.contains("one item"), "{two_doing}");
    assert!(read_plan(&json!({"items": []})).is_err());
    assert!(read_plan(&json!({})).unwrap_err().contains("items"));
}

#[test]
fn compaction_is_due_by_arithmetic_on_what_the_server_counted() {
    let mut s = setup();
    s.budget_tokens = 154 + 256;                 // the last answer: 150 prompt + 4 completion; one answer: 256
    assert_eq!(asked(&session(), &s).messages.len(), 5, "exactly at the budget still fits");
    s.budget_tokens -= 1;
    match next_request(&session(), &s).unwrap() {
        Next::Compact { request, covers, summary_tokens } => {
            assert_eq!(summary_tokens, 409 - 120 - 256, "the budget, less the first request as the server counted it, less one answer");
            assert!(request.messages[5]["content"].as_str().unwrap().contains("within about 33 tokens"));
            assert_eq!(covers, 6, "the summary stands for every event so far");
            assert!(request.tools.is_empty(), "the summary is text: no tool is declared");
            assert_eq!(request.messages.len(), 6);
            assert_eq!(request.messages[5]["role"], "user");
            assert!(request.messages[5]["content"].as_str().unwrap().contains("summary of the work so far"));
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn what_was_added_since_the_last_answer_counts_in_bytes() {
    let mut events = session();
    events.truncate(4);                          // the answer that counted 120 + 9 asked for call_1
    events.push(ev(4, Kind::ToolResult, events::tool_result("call_1", &"x".repeat(1000), false)));
    let mut s = setup();
    s.budget_tokens = 129 + 256 + 900;           // the result's 1000 bytes are not counted by anybody yet
    assert!(matches!(next_request(&events, &s).unwrap(), Next::Compact { .. }));
    s.budget_tokens = 129 + 256 + 1100;
    assert!(matches!(next_request(&events, &s).unwrap(), Next::Ask(_)));
}

#[test]
fn a_first_request_is_never_a_compaction() {
    let events = vec![ev(0, Kind::SessionStart, json!({})), ev(1, Kind::User, events::user(&"long task ".repeat(200)))];
    let mut s = setup();
    s.budget_tokens = 300;                       // nothing was counted yet and there is nothing to summarise
    assert_eq!(asked(&events, &s).messages.len(), 2);
}

fn compacted() -> Vec<Event> {
    let mut events = session();
    events.push(ev(7, Kind::Request, json!({"purpose": "compaction"})));
    events.push(ev(8, Kind::Compaction, events::compaction("Listed the files: a.txt, b.txt. Next: open a.txt.", 6, Some((170, 20)))));
    events
}

#[test]
fn after_a_compaction_the_conversation_is_what_the_human_asked_then_the_summary_then_what_followed() {
    let mut s = setup();
    s.budget_tokens = 260;                       // nothing is counted yet for the new shape: sent without the check
    let parts = asked(&compacted(), &s);
    let roles: Vec<&str> = parts.messages.iter().map(|m| m["role"].as_str().unwrap()).collect();
    assert_eq!(roles, vec!["system", "user"]);
    let start = parts.messages[1]["content"].as_str().unwrap();
    assert!(start.starts_with("Fix the failing test."), "the human's words stay verbatim: {start}");
    assert!(start.contains("Next: open a.txt."));
    assert!(!start.contains("Two files."), "the old turns are not shown");
    assert_eq!(parts.tools, s.tools);
    let mut later = compacted();
    later.push(ev(9, Kind::Response, events::response("", &[("call_2", "shell", "{\"command\":\"cat a.txt\"}")], Some((90, 8)))));
    later.push(ev(10, Kind::ToolResult, events::tool_result("call_2", "hello", false)));
    s.budget_tokens = 4096;
    let roles: Vec<String> = asked(&later, &s).messages.iter().map(|m| m["role"].as_str().unwrap().to_string()).collect();
    assert_eq!(roles, vec!["system", "user", "assistant", "tool"]);
}

#[test]
fn a_conversation_whose_compacted_start_leaves_no_room_for_an_answer_is_refused_by_name() {
    let mut events = compacted();
    events.push(ev(9, Kind::Response, events::response("", &[("call_2", "shell", "{}")], Some((90, 8)))));
    events.push(ev(10, Kind::ToolResult, events::tool_result("call_2", &"y".repeat(500), false)));
    let mut s = setup();
    s.budget_tokens = 400;                       // 90 + 256 fits: what was added since can be compacted again
    assert!(matches!(next_request(&events, &s).unwrap(), Next::Compact { .. }));
    s.budget_tokens = 300;                       // 90 + 256 does not: compacting again would cut nothing
    match next_request(&events, &s) {
        Err(e @ ContextError::OverBudget { used: 346, budget: 300 }) => assert!(e.to_string().contains("--context-tokens"), "{e}"),
        other => panic!("{other:?}"),
    }
}

fn repeating(times: usize, last_output: &str) -> Vec<Event> {
    let mut events = vec![ev(0, Kind::SessionStart, json!({})), ev(1, Kind::User, events::user("Count the lines."))];
    for turn in 0..times {
        let id = format!("c{turn}");
        let output = if turn + 1 == times { last_output } else { "3 a.txt" };
        events.push(ev(events.len() as u64, Kind::Response, events::response("", &[(&id, "shell", "{\"command\":\"wc -l a.txt\"}")], Some((50, 5)))));
        events.push(ev(events.len() as u64, Kind::ToolResult, events::tool_result(&id, output, false)));
    }
    events
}

#[test]
fn the_same_call_with_the_same_result_is_told_the_second_time_and_stuck_the_third() {
    assert_eq!(standing_repeat(&repeating(1, "3 a.txt"), RepeatRule::NEW), Repeat::No);
    let twice = repeating(2, "3 a.txt");
    assert_eq!(standing_repeat(&twice, RepeatRule::NEW), Repeat::Told);
    let parts = asked(&twice, &setup());
    assert_eq!(parts.messages[3]["content"], "3 a.txt", "the first result is as it was");
    let second = parts.messages[5]["content"].as_str().unwrap();
    assert!(second.starts_with("3 a.txt\n[The same call gave the same result just before"), "{second}");
    match standing_repeat(&repeating(3, "3 a.txt"), RepeatRule::NEW) {
        Repeat::Stuck(why) => assert!(why.contains("3 times") && why.contains("wc -l a.txt"), "{why}"),
        other => panic!("{other:?}"),
    }
}

#[test]
fn the_same_call_with_another_result_is_not_a_repeat() {
    let changed = repeating(3, "4 a.txt");
    assert_eq!(standing_repeat(&changed, RepeatRule::NEW), Repeat::No);
    assert_eq!(asked(&changed, &setup()).messages[7]["content"], "4 a.txt");
    let mut asked_again = repeating(2, "3 a.txt");
    asked_again.push(ev(6, Kind::User, events::user("Again.")));
    assert_eq!(standing_repeat(&asked_again, RepeatRule::NEW), Repeat::No, "a new message of the human starts the count again");
}

#[test]
fn a_session_that_keeps_no_plan_shows_none() {
    let mut events = session();
    events.push(ev(7, Kind::Plan, events::plan(&[("look", "doing")])));
    let mut s = setup();
    assert!(asked(&events, &s).messages[0]["content"].as_str().unwrap().contains("Your current plan"));
    s.keeps_plan = false;
    assert!(!asked(&events, &s).messages[0]["content"].as_str().unwrap().contains("Your current plan"));
}

#[test]
fn a_tool_result_without_its_call_and_a_call_without_its_result_are_refused() {
    let mut orphan = session();
    orphan.push(ev(7, Kind::ToolResult, events::tool_result("call_9", "x", false)));
    assert!(matches!(next_request(&orphan, &setup()), Err(ContextError::Inconsistent(_))));
    let mut unanswered = session();
    unanswered.truncate(4);                      // the assistant asked for call_1 and no result follows
    unanswered.push(ev(4, Kind::User, events::user("and?")));
    assert!(matches!(next_request(&unanswered, &setup()), Err(ContextError::Inconsistent(_))));
    let mut pending = session();
    pending.truncate(4);                         // ...but a request built right after the calls is the loop's own mistake too
    assert!(matches!(next_request(&pending, &setup()), Err(ContextError::Inconsistent(_))));
}

#[test]
fn the_same_events_give_the_same_request() {
    assert_eq!(asked(&session(), &setup()), asked(&session(), &setup()));
}

#[test]
fn a_project_memory_longer_than_its_bound_is_cut_and_says_so() {
    let mut s = setup();
    s.memory = Some("x".repeat(100_000));
    let system = asked(&session(), &s).messages[0]["content"].as_str().unwrap().to_string();
    assert!(system.len() < 40_000 && system.contains("cut"), "{}", system.len());
}

/// A server keeps the conversation it has seen and computes only what a request appends. A system message that
/// changes rewrites the request's start, and the server computes the whole conversation again: on 2026-11-12 every
/// failing request of the ten tasks was the one right after a plan update (the plan was written into the system
/// message). With the plan in its tool's result, the system message is the same from one request to the next.
#[test]
fn with_the_plan_in_its_result_a_plan_update_leaves_the_requests_start_unchanged() {
    let mut s = setup();
    s.plan_shown = PlanShown::InResult;
    let mut events = session();
    let before = asked(&events, &s).messages[0].clone();
    events.push(ev(7, Kind::Plan, events::plan(&[("look", "doing")])));
    events.push(ev(8, Kind::Plan, events::plan(&[("look", "done"), ("fix", "doing")])));
    assert_eq!(asked(&events, &s).messages[0], before, "the system message does not move with the plan");
    s.plan_shown = PlanShown::InSystem;
    assert_ne!(asked(&events, &s).messages[0], before, "the old placement, kept for the sessions written with it");
}

/// A compaction rewrites the conversation anyway: the plan in force then is carried in the system message, so it
/// survives the summary, and stays there unchanged until the next compaction.
#[test]
fn with_the_plan_in_its_result_a_compaction_carries_the_plan_of_its_moment() {
    let mut s = setup();
    s.plan_shown = PlanShown::InResult;
    let mut events = session();
    events.push(ev(7, Kind::Plan, events::plan(&[("list the files", "doing")])));
    events.push(ev(8, Kind::Compaction, events::compaction("Listed the files: a.txt, b.txt.", 6, Some((170, 20)))));
    let system = asked(&events, &s).messages[0]["content"].as_str().unwrap().to_string();
    assert!(system.contains("list the files"), "{system}");
    events.push(ev(9, Kind::Plan, events::plan(&[("list the files", "done")])));
    assert_eq!(asked(&events, &s).messages[0]["content"].as_str().unwrap(), system, "a later update does not move it");
}

/// Calls by their arguments' JSON VALUE, not their spelling (found by the L8 compat run, 2026-11-30: vLLM passes on
/// the model's own spacing, and eight reads of one file, spaced five ways, came before the rule saw a repeat).
fn calls(arguments: &[&str], output: &str) -> Vec<Event> {
    let mut events = vec![ev(0, Kind::SessionStart, json!({})), ev(1, Kind::User, events::user("Read it."))];
    for (turn, a) in arguments.iter().enumerate() {
        let id = format!("c{turn}");
        events.push(ev(events.len() as u64, Kind::Response, events::response("", &[(&id, "read", a)], Some((50, 5)))));
        events.push(ev(events.len() as u64, Kind::ToolResult, events::tool_result(&id, output, false)));
    }
    events
}

#[test]
fn the_same_arguments_spaced_or_ordered_otherwise_are_the_same_call() {
    let spelled = ["{\"path\": \"notes.txt\", \"limit\": 5}", "{\n  \"path\": \"notes.txt\",\n  \"limit\": 5\n}\n", "{\"limit\":5,\"path\":\"notes.txt\"}"];
    assert_eq!(standing_repeat(&calls(&spelled[..2], "alpha"), RepeatRule::NEW), Repeat::Told);
    match standing_repeat(&calls(&spelled, "alpha"), RepeatRule::NEW) {
        Repeat::Stuck(why) => assert!(why.contains("3 times") && why.contains("notes.txt"), "{why}"),
        other => panic!("three spellings of one call must be stuck: {other:?}"),
    }
    assert_eq!(standing_repeat(&calls(&["{\"path\": \"notes.txt\"}", "{\"path\": \"other.txt\"}"], "alpha"), RepeatRule::NEW), Repeat::No,
               "another value is another call");
    assert_eq!(standing_repeat(&calls(&["not json", "not  json"], "alpha"), RepeatRule::NEW), Repeat::No, "arguments that are not JSON compare as written");
    assert_eq!(standing_repeat(&calls(&["not json", "not json"], "alpha"), RepeatRule::NEW), Repeat::Told);
    // a session recorded before the rule compared by value replays as it ran: its header says nothing, so `AsWritten`
    assert_eq!(standing_repeat(&calls(&spelled, "alpha"), RepeatRule { by: RepeatBy::AsWritten, ..RepeatRule::NEW }), Repeat::No);
}

/// Calls in the model's order, each `(tool, path, result)`, after one message of the human.
fn round(calls: &[(&str, &str, &str)]) -> Vec<Event> {
    let mut events = vec![ev(0, Kind::SessionStart, json!({})), ev(1, Kind::User, events::user("Make the test pass."))];
    for (turn, (tool, path, output)) in calls.iter().enumerate() {
        let id = format!("c{turn}");
        let arguments = json!({"path": path}).to_string();
        events.push(ev(events.len() as u64, Kind::Response, events::response("", &[(&id, tool, &arguments)], Some((50, 5)))));
        events.push(ev(events.len() as u64, Kind::ToolResult, events::tool_result(&id, output, false)));
    }
    events
}

/// Where the task stands after each of the calls, in order.
fn standings(calls: &[(&str, &str, &str)], rule: RepeatRule) -> Vec<Repeat> {
    (1..=calls.len()).map(|n| standing_repeat(&round(&calls[..n]), rule)).collect()
}

const READ: (&str, &str, &str) = ("read", "test_wc.py", "def test_count(): ...");
const REPLACE: (&str, &str, &str) = ("edit", "test_wc.py", "error: the old text is not in the file");
const CREATE: (&str, &str, &str) = ("write", "wc.py", "error: wc.py exists");

/// Seen while writing the docs (2026-12-01): a small model went `replace` → `read` → `create` for 30 turns, each with
/// the same result each time; the rule counted only the same call in a row and never fired.
#[test]
fn a_cycle_of_two_calls_is_told_at_its_second_lap_and_stuck_at_its_third() {
    let calls = [READ, REPLACE, READ, REPLACE, READ, REPLACE];
    let seen = standings(&calls, RepeatRule::NEW);
    assert_eq!(seen[..5], [Repeat::No, Repeat::No, Repeat::No, Repeat::Told, Repeat::Told]);
    match &seen[5] {
        Repeat::Stuck(why) => assert!(why.contains("2 calls 3 times") && why.contains("read") && why.contains("edit") && why.contains("test_wc.py"), "{why}"),
        other => panic!("{other:?}"),
    }
    let parts = asked(&round(&calls[..4]), &setup());
    assert_eq!(parts.messages[7]["content"], READ.2, "the third result is as it was");
    let fourth = parts.messages[9]["content"].as_str().unwrap();
    assert!(fourth.starts_with(&format!("{}\n[These last calls repeat the ones before them with the same results", REPLACE.2)), "{fourth}");
}

#[test]
fn a_cycle_of_three_calls_is_told_at_the_sixth_and_stuck_at_the_ninth() {
    let calls = [REPLACE, READ, CREATE, REPLACE, READ, CREATE, REPLACE, READ, CREATE];
    let seen = standings(&calls, RepeatRule::NEW);
    assert_eq!(seen[..8], [Repeat::No, Repeat::No, Repeat::No, Repeat::No, Repeat::No, Repeat::Told, Repeat::Told, Repeat::Told]);
    match &seen[8] {
        Repeat::Stuck(why) => assert!(why.contains("3 calls 3 times") && why.contains("write") && why.contains("wc.py"), "{why}"),
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_cycle_broken_by_another_result_is_not_a_repeat() {
    let changed = ("read", "test_wc.py", "def test_count(): assert wc('a') == 1");
    let calls = [READ, REPLACE, changed, REPLACE, READ, REPLACE];
    assert!(standings(&calls, RepeatRule::NEW).iter().all(|s| *s == Repeat::No), "{:?}", standings(&calls, RepeatRule::NEW));
}

/// A header written before cycles were caught (no `repeat_cycle`) is a rule of cycles of 1: the session replays as it ran.
#[test]
fn a_rule_of_cycles_of_one_does_not_catch_a_cycle_of_two() {
    let old = RepeatRule { longest_cycle: 1, ..RepeatRule::NEW };
    let calls = [READ, REPLACE, READ, REPLACE, READ, REPLACE];
    assert!(standings(&calls, old).iter().all(|s| *s == Repeat::No));
    assert!(!asked(&round(&calls), &Setup { repeat: old, ..setup() }).messages.iter().any(|m| m.to_string().contains("[These last calls")));
    assert_eq!(standings(&[READ, READ], old)[1], Repeat::Told, "the same call in a row is caught as before");
}

/// Lot L14: `compact_at` (a share of the window) compacts before the overflow; the summary's room is still the whole
/// window's; a compacted start already above the share is not compacted again in vain: the overflow rule then holds.
#[test]
fn compact_at_a_share_of_the_window_compacts_earlier_and_never_again_in_vain() {
    let mut s = setup();
    s.budget_tokens = 1000;                      // the last answer counted 150 + 4; one answer: 256; 410 in all
    s.compact_at = Some(50);
    assert!(matches!(next_request(&session(), &s).unwrap(), Next::Ask(_)), "410 is within 50% of 1000");
    s.compact_at = Some(40);
    match next_request(&session(), &s).unwrap() {
        Next::Compact { summary_tokens, .. } => assert_eq!(summary_tokens, 1000 - 120 - 256, "the summary's room is the window's"),
        other => panic!("410 is over 40% of 1000: {other:?}"),
    }
    let mut events = compacted();
    events.push(ev(9, Kind::Response, events::response("", &[("call_2", "shell", "{}")], Some((90, 8)))));
    events.push(ev(10, Kind::ToolResult, events::tool_result("call_2", &"y".repeat(500), false)));
    s.compact_at = Some(30);                     // the compacted start (90) and one answer (256) are above 300 already
    assert!(matches!(next_request(&events, &s).unwrap(), Next::Ask(_)), "compacting again would not bring it under 30%");
    s.budget_tokens = 800;                       // ... until the window itself overflows: today's rule
    assert!(matches!(next_request(&events, &s).unwrap(), Next::Compact { .. }));
}

#[test]
fn a_compaction_asked_now_is_the_same_request_saying_it_was_asked_and_nothing_to_compact_is_refused() {
    match nibux_context::compaction_now(&session(), &setup()).unwrap() {
        Next::Compact { request, covers, summary_tokens } => {
            let last = request.messages.last().unwrap()["content"].as_str().unwrap().to_string();
            assert!(last.starts_with("The person asked to compact the conversation now. Write the summary"), "{last}");
            assert_eq!((covers, summary_tokens, request.tools.len()), (6, 4096 - 120 - 256, 0));
        }
        other => panic!("{other:?}"),
    }
    let fresh = &session()[..2];
    assert_eq!(nibux_context::compaction_now(fresh, &setup()), Err(ContextError::NothingToCompact));
    assert!(ContextError::NothingToCompact.to_string().starts_with("nothing to compact"));
    let mut again = compacted();
    let last = again.last().unwrap().seq;
    again.push(ev(last + 1, Kind::User, events::user("Next.")));
    assert_eq!(nibux_context::compaction_now(&again, &setup()), Err(ContextError::NothingToCompact), "nothing answered since the last");
}

/// Review finding C1: the rule's longest cycle comes from a journal's header on replay; however large it is, the rule looks
/// no further than the calls made (a cycle longer than half of them cannot have gone round twice) and ends at once.
#[test]
fn a_huge_longest_cycle_looks_no_further_than_the_calls_made() {
    let (sent, got) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let huge = RepeatRule { longest_cycle: usize::MAX, ..RepeatRule::NEW };
        let seen = standings(&[READ, REPLACE, CREATE, READ], huge);
        let caught = standings(&[READ, REPLACE, READ, REPLACE], huge);
        let _ = sent.send((seen, caught));
    });
    let (seen, caught) = got.recv_timeout(std::time::Duration::from_secs(10)).expect("the rule ended within 10 s");
    assert!(seen.iter().all(|s| *s == Repeat::No), "{seen:?}");
    assert_eq!(caught[3], Repeat::Told, "a real cycle is still caught: {caught:?}");
}
