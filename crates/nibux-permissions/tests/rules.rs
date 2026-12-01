//! The fine rules of slice 2 (design page §15): patterns, the most restrictive rule, the mode `all`, chained
//! commands, malformed files, and the record a replay reads.
use nibux_permissions::{decide_call, glob, Call, Effect, Mode, Rules, Subject, Verdict};

fn rules(text: &str, source: &str) -> Rules {
    Rules::parse(text, source).unwrap()
}

fn shell(line: &str) -> Call<'_> {
    Call { tool: "shell", subject: Subject::Command(line), effect: Effect::RunsProcess }
}

const TESTS_ALLOWED: &str = r#"{"rules": [{"tool": "shell", "pattern": "python3 -m unittest*", "verdict": "allow"}]}"#;

#[test]
fn a_pattern_is_literal_but_for_its_stars_and_matches_the_whole_subject() {
    assert!(glob("python3 -m unittest", "python3 -m unittest"));
    assert!(!glob("python3 -m unittest", "python3 -m unittest test_x"), "no star: the whole subject, not a prefix");
    assert!(glob("python3 -m unittest*", "python3 -m unittest test_x"));
    assert!(glob("*.py", "src/cart.py") && !glob("*.py", "src/cart.pyc"));
    assert!(glob("src/*/x.rs", "src/a/b/x.rs") && !glob("src/*/x.rs", "lib/a/x.rs"));
    assert!(glob("*", "") && glob("a*b*c", "abc") && !glob("a*b*c", "acb"));
    assert!(!glob("python3 -m unittest.*", "python3 -m unittestX"), "a dot is a dot");
}

#[test]
fn an_allow_rule_runs_the_tests_without_asking_and_the_mode_decides_the_rest() {
    let r = rules(TESTS_ALLOWED, "/p/.nibux/rules.json");
    let d = decide_call(shell("python3 -m unittest"), &r, Mode::Default);
    assert_eq!(d.verdict, Verdict::Allow);
    assert!(d.rule.contains("rule 0 of /p/.nibux/rules.json") && d.rule.contains("allow"), "{}", d.rule);
    let other = decide_call(shell("rm -rf build"), &r, Mode::Default);
    assert_eq!(other.verdict, Verdict::Ask);
    assert!(other.rule.starts_with("mode default"), "{}", other.rule);
}

#[test]
fn the_most_restrictive_matching_rule_wins_whichever_file_holds_it() {
    let user = rules(r#"{"rules": [{"tool": "shell", "pattern": "git *", "verdict": "deny"}]}"#, "user");
    let project = rules(r#"{"rules": [{"tool": "shell", "pattern": "git status", "verdict": "allow"},
                                      {"tool": "shell", "pattern": "git diff*", "verdict": "ask"}]}"#, "project");
    let both = user.clone().then(project.clone());
    assert_eq!(decide_call(shell("git status"), &both, Mode::Free).verdict, Verdict::Deny, "deny beats allow");
    let reversed = project.then(user);
    assert_eq!(decide_call(shell("git status"), &reversed, Mode::Free).verdict, Verdict::Deny, "order does not matter");
    let asked = rules(r#"{"rules": [{"tool": "shell", "pattern": "make*", "verdict": "allow"},
                                    {"tool": "shell", "pattern": "make install", "verdict": "ask"}]}"#, "p");
    assert_eq!(decide_call(shell("make install"), &asked, Mode::Free).verdict, Verdict::Ask, "ask beats allow");
}

#[test]
fn in_mode_all_an_allow_rule_does_not_apply_and_a_deny_rule_does() {
    let r = rules(r#"{"rules": [{"tool": "shell", "pattern": "python3 -m unittest*", "verdict": "allow"},
                                {"tool": "shell", "pattern": "curl*", "verdict": "deny"}]}"#, "p");
    assert_eq!(decide_call(shell("python3 -m unittest"), &r, Mode::ValidateAll).verdict, Verdict::Ask);
    assert_eq!(decide_call(shell("curl example.org"), &r, Mode::ValidateAll).verdict, Verdict::Deny);
}

#[test]
fn a_chained_command_is_never_allowed_by_a_rule_and_is_denied_by_any_of_its_parts() {
    let r = rules(TESTS_ALLOWED, "p");
    for line in ["python3 -m unittest; curl x", "python3 -m unittest && rm -rf .", "python3 -m unittest | sh",
                 "python3 -m unittest `id`", "python3 -m unittest $(id)", "python3 -m unittest > out",
                 "python3 -m unittest\nrm x", "python3 -m unittest || true"] {
        assert_eq!(decide_call(shell(line), &r, Mode::Default).verdict, Verdict::Ask, "{line:?} falls to the mode");
    }
    let deny = rules(r#"{"rules": [{"tool": "shell", "pattern": "git push*", "verdict": "deny"}]}"#, "p");
    for line in ["git push", "make && git push origin", "true; git push", "echo $(git push)"] {
        assert_eq!(decide_call(shell(line), &deny, Mode::Free).verdict, Verdict::Deny, "{line:?}");
    }
}

#[test]
fn a_path_rule_matches_the_edit_tools_path_and_a_tool_without_subject_only_star() {
    let r = rules(r#"{"rules": [{"tool": "edit", "pattern": "secrets/*", "verdict": "deny"},
                                {"tool": "plan", "pattern": "*", "verdict": "allow"}]}"#, "p");
    let edit = |path| Call { tool: "edit", subject: Subject::Path(path), effect: Effect::Writes };
    assert_eq!(decide_call(edit("secrets/key.txt"), &r, Mode::Free).verdict, Verdict::Deny);
    assert_eq!(decide_call(edit("./secrets/key.txt"), &r, Mode::Free).verdict, Verdict::Deny, "./ is the same path");
    assert_eq!(decide_call(edit("src/key.txt"), &r, Mode::Free).verdict, Verdict::Allow);
    let plan = Call { tool: "plan", subject: Subject::None, effect: Effect::Writes };
    assert_eq!(decide_call(plan, &r, Mode::Default).verdict, Verdict::Allow);
    assert_eq!(decide_call(shell("python3 -m unittest"), &r, Mode::Default).verdict, Verdict::Ask, "another tool's rule");
}

#[test]
fn a_malformed_file_is_refused_with_its_source_the_index_and_what_is_wrong() {
    let cases = [
        ("not json", "not JSON"),
        (r#"{"allow": []}"#, "no list `rules`"),
        (r#"{"rules": [{"tool": "shell", "pattern": "a", "verdict": "allow"}, {"tool": "shell", "verdict": "allow"}]}"#,
         "rule 1 has no string `pattern`"),
        (r#"{"rules": [{"tool": "shell", "pattern": "a", "verdict": "maybe"}]}"#, "rule 0: no verdict \"maybe\""),
    ];
    for (text, said) in cases {
        let refusal = Rules::parse(text, "/home/u/.nibux/rules.json").unwrap_err();
        assert!(refusal.starts_with("/home/u/.nibux/rules.json") && refusal.contains(said), "{refusal}");
    }
}

#[test]
fn the_rules_recorded_in_a_journal_come_back_the_same_and_an_old_journal_has_none() {
    let r = rules(TESTS_ALLOWED, "/p/.nibux/rules.json").then(rules(r#"{"rules": [{"tool": "edit", "pattern": "*", "verdict": "ask"}]}"#, "u"));
    assert_eq!(Rules::from_json(&r.to_json()).unwrap(), r);
    assert_eq!(Rules::from_json(&serde_json::Value::Null).unwrap(), Rules::none());
}

#[test]
fn a_name_subject_is_matched_whole_by_the_pattern_and_star_names_every_one() {
    let agent = |name| Call { tool: "agent", subject: Subject::Name(name), effect: Effect::RunsProcess };
    let r = rules(r#"{"rules": [{"tool": "agent", "pattern": "reviewer", "verdict": "allow"},
                                {"tool": "agent", "pattern": "deploy*", "verdict": "deny"}]}"#, "p");
    assert_eq!(decide_call(agent("reviewer"), &r, Mode::Default).verdict, Verdict::Allow);
    assert_eq!(decide_call(agent("reviewer-2"), &r, Mode::Default).verdict, Verdict::Ask, "the whole name, not a prefix");
    assert_eq!(decide_call(agent("deploy-prod"), &r, Mode::Free).verdict, Verdict::Deny);
    let all = rules(r#"{"rules": [{"tool": "agent", "pattern": "*", "verdict": "allow"}]}"#, "p");
    assert_eq!(decide_call(agent("kit:critic"), &all, Mode::Default).verdict, Verdict::Allow);
}

/// Lot L14: under `edits` the rules decide first, as under `default`: a deny rule still refuses a file write, an allow
/// rule still runs its command.
#[test]
fn under_the_edits_mode_the_rules_still_decide_first() {
    let r = rules(r#"{"rules": [{"tool": "replace", "pattern": "*.lock", "verdict": "deny"},
                               {"tool": "shell", "pattern": "python3 -m unittest*", "verdict": "allow"}]}"#, "rules");
    let write = |path| Call { tool: "replace", subject: Subject::Path(path), effect: Effect::Writes };
    assert_eq!(decide_call(write("Cargo.lock"), &r, Mode::Edits).verdict, Verdict::Deny);
    assert_eq!(decide_call(write("src/a.rs"), &r, Mode::Edits).verdict, Verdict::Allow);
    assert_eq!(decide_call(shell("python3 -m unittest"), &r, Mode::Edits).verdict, Verdict::Allow);
    assert_eq!(decide_call(shell("make"), &r, Mode::Edits).verdict, Verdict::Ask);
}
