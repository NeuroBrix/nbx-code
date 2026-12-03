//! What a request asks of the server beyond its messages (design page §36): the sampling, the reasoning
//! effort, when to compact. Each is set by a flag or a setting, recorded in the header, and replayed by `verify`; a
//! header without it (an older nibux's) is today's behaviour. Each run has the test's own `~/.nibux` (`common`).
mod common;

use common::{header_of, model, says, session_of, verified, verified_with, with_header};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn project(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("nibux-shape-bin-{}-{}", name, std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    let _ = fs::remove_dir_all(dir.with_extension("user-nibux"));
    fs::create_dir_all(&dir).unwrap();
    common::real(&dir)
}

fn nibux(project: &Path) -> Command {
    common::nibux_at_home(project, &project.with_extension("user-nibux"))
}

fn said(out: &Output) -> String {
    format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr))
}

fn exec(p: &Path, url: &str, more: &[&str]) -> Output {
    nibux(p).args(["exec", "Do it.", "--base-url", url, "--model", "m"]).args(more).output().unwrap()
}

#[test]
fn the_sampling_asked_is_sent_recorded_and_replayed_and_a_header_without_it_is_temperature_zero() {
    if !common::test_home("the_sampling_asked_is_sent_recorded_and_replayed_and_a_header_without_it_is_temperature_zero") {
        return;
    }
    let p = project("sampling");
    let (url, bodies) = model(vec![says("Done."), says("Done.")]);
    let out = exec(&p, &url, &["--temperature", "0.7", "--top-p", "0.9"]);
    assert_eq!(out.status.code(), Some(0), "{}", said(&out));
    let body = bodies.recv().unwrap();
    assert_eq!((body["temperature"].as_f64(), body["top_p"].as_f64()), (Some(0.7), Some(0.9)), "{body}");
    let journal = session_of(&out);
    let h = header_of(&journal);
    assert_eq!((h["temperature"].as_f64(), h["top_p"].as_f64()), (Some(0.7), Some(0.9)), "{h}");
    assert_eq!(verified(nibux(&p), &journal), Ok(()));
    let without = with_header(&journal, "without", |h| { h.remove("temperature"); h.remove("top_p"); });
    assert!(verified(nibux(&p), &without).is_err(), "verify takes the sampling from the header, not from today's default");

    let out = exec(&p, &url, &[]);
    assert_eq!(out.status.code(), Some(0), "{}", said(&out));
    let body = bodies.recv().unwrap();
    assert_eq!((body["temperature"].as_f64(), body.get("top_p")), (Some(0.0), None), "the default stays reproducible: {body}");
    let journal = session_of(&out);
    let old = with_header(&journal, "old", |h| { h.remove("temperature"); h.remove("top_p"); });
    assert_eq!(verified(nibux(&p), &old), Ok(()), "an older header replays as temperature 0, top_p unset");
}

#[test]
fn the_sampling_comes_from_a_setting_and_a_value_out_of_range_is_refused_by_name() {
    if !common::test_home("the_sampling_comes_from_a_setting_and_a_value_out_of_range_is_refused_by_name") {
        return;
    }
    let p = project("samplingset");
    fs::create_dir_all(p.with_extension("user-nibux")).unwrap();
    fs::write(p.with_extension("user-nibux").join("settings.json"), r#"{"temperature": 0.2, "top_p": 1}"#).unwrap();
    let (url, bodies) = model(vec![says("Done.")]);
    let out = exec(&p, &url, &[]);
    assert_eq!(out.status.code(), Some(0), "{}", said(&out));
    let body = bodies.recv().unwrap();
    assert_eq!((body["temperature"].as_f64(), body["top_p"].as_f64()), (Some(0.2), Some(1.0)), "{body}");
    for (flag, value) in [("--temperature", "3"), ("--temperature", "warm"), ("--top-p", "0"), ("--top-p", "1.5")] {
        let out = exec(&p, &url, &[flag, value]);
        assert_eq!(out.status.code(), Some(64), "{flag} {value}: {}", said(&out));
        assert!(said(&out).contains(flag), "{flag} {value}: {}", said(&out));
    }
}

/// What the model server says it is, as `/v1/models` says it.
fn models(owned_by: &str) -> serde_json::Value {
    serde_json::json!({"object": "list", "data": [{"id": "other", "owned_by": "someone"}, {"id": "m", "object": "model", "owned_by": owned_by}]})
}

#[test]
fn the_effort_is_sent_in_the_words_of_the_server_its_models_list_names_and_replayed() {
    if !common::test_home("the_effort_is_sent_in_the_words_of_the_server_its_models_list_names_and_replayed") {
        return;
    }
    let p = project("effort");
    for (owner, sent, param) in [("vllm", Some(("chat_template_kwargs", serde_json::json!({"enable_thinking": true}))), "chat_template_kwargs"),
                                 ("openai", Some(("reasoning_effort", serde_json::json!("high"))), "reasoning_effort"),
                                 ("neurobrix", None, "none")] {
        let (url, bodies) = common::model_with(vec![says("Done.")], models(owner));
        let out = exec(&p, &url, &["--effort", "high"]);
        assert_eq!(out.status.code(), Some(0), "{owner}: {}", said(&out));
        let body = bodies.recv().unwrap();
        match &sent {
            Some((key, value)) => assert_eq!(&body[key], value, "{owner}: {body}"),
            None => assert!(body.get("reasoning_effort").is_none() && body.get("chat_template_kwargs").is_none(), "{owner}: {body}"),
        }
        let other = if param == "reasoning_effort" { "chat_template_kwargs" } else { "reasoning_effort" };
        assert!(body.get(other).is_none(), "{owner}: one way only: {body}");
        let journal = session_of(&out);
        let h = header_of(&journal);
        assert_eq!((h["effort"].as_str(), h["effort_param"].as_str()), (Some("high"), Some(param)), "{owner}: {h}");
        assert_eq!(h["effort_param_from"].as_str(), Some(format!("owned_by {owner}").as_str()), "{owner}: {h}");
        if sent.is_none() {
            assert!(said(&out).contains("effort high is not sent"), "{owner}: said on screen: {}", said(&out));
        }
        assert_eq!(verified(nibux(&p), &journal), Ok(()), "{owner}");
        let without = with_header(&journal, "without", |h| { h.remove("effort"); h.remove("effort_param"); });
        assert_eq!(verified(nibux(&p), &without).is_err(), sent.is_some(), "{owner}: verify takes the effort from the header");
    }
}

#[test]
fn the_effort_param_setting_wins_over_the_server_and_server_sends_nothing() {
    if !common::test_home("the_effort_param_setting_wins_over_the_server_and_server_sends_nothing") {
        return;
    }
    let p = project("effortset");
    fs::create_dir_all(p.with_extension("user-nibux")).unwrap();
    fs::write(p.with_extension("user-nibux").join("settings.json"), r#"{"effort": "off", "effort_param": "reasoning_effort"}"#).unwrap();
    let (url, bodies) = common::model_with(vec![says("Done."), says("Done."), says("Done."), says("Done.")], models("vllm"));
    let out = exec(&p, &url, &[]);
    assert_eq!(out.status.code(), Some(0), "{}", said(&out));
    let body = bodies.recv().unwrap();
    assert_eq!((body["reasoning_effort"].as_str(), body.get("chat_template_kwargs")), (Some("none"), None), "{body}");
    assert_eq!(header_of(&session_of(&out))["effort_param_from"], "setting");
    let out = exec(&p, &url, &["--effort", "server"]);
    assert_eq!(out.status.code(), Some(0), "{}", said(&out));
    let body = bodies.recv().unwrap();
    assert!(body.get("reasoning_effort").is_none() && body.get("chat_template_kwargs").is_none(), "server: nothing sent: {body}");
    let journal = session_of(&out);
    assert_eq!(header_of(&journal)["effort"], "server");
    let old = with_header(&journal, "old", |h| { h.remove("effort"); h.remove("effort_param"); h.remove("effort_param_from"); });
    assert_eq!(verified(nibux(&p), &old), Ok(()), "an older header replays as effort server");
    // effort off in chat_template_kwargs' way: nothing is sent (a template without the key refuses it), and that is said
    let out = exec(&p, &url, &["--effort", "off", "--effort-param", "chat_template_kwargs"]);
    assert_eq!(out.status.code(), Some(0), "{}", said(&out));
    let body = bodies.recv().unwrap();
    assert!(body.get("reasoning_effort").is_none() && body.get("chat_template_kwargs").is_none(), "off: nothing sent: {body}");
    assert!(said(&out).contains("effort off is not sent"), "said on screen: {}", said(&out));
    // effort_param none: nothing is sent, and that is said
    let out = exec(&p, &url, &["--effort", "high", "--effort-param", "none"]);
    assert_eq!(out.status.code(), Some(0), "{}", said(&out));
    let body = bodies.recv().unwrap();
    assert!(body.get("reasoning_effort").is_none() && body.get("chat_template_kwargs").is_none(), "none: nothing sent: {body}");
    assert!(said(&out).contains("effort high is not sent: effort_param none (setting)"), "said on screen: {}", said(&out));
    assert_eq!(header_of(&session_of(&out))["effort_param"], "none");
    let out = exec(&p, &url, &["--effort", "max"]);
    assert_eq!(out.status.code(), Some(64), "{}", said(&out));
    assert!(said(&out).contains("--effort"), "{}", said(&out));
}

#[test]
fn compact_at_compacts_at_its_share_of_the_window_is_recorded_and_replayed() {
    if !common::test_home("compact_at_compacts_at_its_share_of_the_window_is_recorded_and_replayed") {
        return;
    }
    let p = project("compactat");
    fs::write(p.join("notes.txt"), "alpha\n").unwrap();
    let read = serde_json::json!({"tool_calls": [{"index": 0, "id": "c1", "type": "function",
                                                  "function": {"name": "read", "arguments": "{\"path\": \"notes.txt\"}"}}]});
    let (url, _bodies) = model(vec![read, says("Summary: read notes.txt."), says("Done.")]);
    let out = exec(&p, &url, &["--context-tokens", "2000", "--max-tokens", "100", "--compact-at", "10"]);
    assert_eq!(out.status.code(), Some(0), "{}", said(&out));
    assert!(String::from_utf8_lossy(&out.stdout).contains("\"event\":\"compacted\""), "compacted at 10% of 2000: {}", said(&out));
    let journal = session_of(&out);
    assert_eq!(header_of(&journal)["compact_at"], 10);
    let bounds = ["--context-tokens", "2000", "--max-tokens", "100"];       // verify takes these from its command line
    assert_eq!(verified_with(nibux(&p), &journal, &bounds), Ok(()));
    let old = with_header(&journal, "old", |h| { h.remove("compact_at"); });
    assert!(verified_with(nibux(&p), &old, &bounds).is_err(), "without compact_at the replay waits for the overflow: it departs");
    let (url, _bodies) = model(vec![says("Done.")]);
    let out = exec(&p, &url, &[]);
    assert_eq!(header_of(&session_of(&out))["compact_at"], "overflow", "the default is today's: on overflow");
    let old = with_header(&session_of(&out), "older", |h| { h.remove("compact_at"); });
    assert_eq!(verified(nibux(&p), &old), Ok(()), "an older header compacts on overflow");
    for bad in ["0", "101", "half"] {
        let out = exec(&p, &url, &["--compact-at", bad]);
        assert_eq!(out.status.code(), Some(64), "{bad}: {}", said(&out));
        assert!(said(&out).contains("--compact-at"), "{bad}: {}", said(&out));
    }
}

/// Design page §32: without `--calls`, the server's `/v1/models` decides. A model the server holds to a forced call
/// (`tool_choice` lists "required": its grammar shapes the call) runs required: Qwen2.5-Coder-7B-Instruct writes its call
/// as a fenced JSON block under `auto`, the same as the reference implementation, and so never acted. Any other server
/// runs auto; the setting always wins; the header records the mode and where it came from, and `verify` replays it.
#[test]
fn the_calls_mode_follows_what_the_server_holds_for_the_model_unless_set() {
    if !common::test_home("the_calls_mode_follows_what_the_server_holds_for_the_model_unless_set") {
        return;
    }
    let p = project("callsfrom");
    let held = |choices: serde_json::Value| serde_json::json!({"object": "list", "data": [
        {"id": "other", "owned_by": "x", "tool_choice": ["auto", "none", "required"]},
        {"id": "m", "object": "model", "owned_by": "x", "tool_choice": choices}]});
    let answer = serde_json::json!({"tool_calls": [{"index": 0, "id": "c1", "type": "function",
                                                    "function": {"name": "answer", "arguments": "{\"text\": \"Done.\"}"}}]});
    let cases: [(serde_json::Value, &[&str], Option<&str>, &str); 4] = [
        (serde_json::json!(["auto", "none", "required"]), &[], Some("required"), "server"),
        (serde_json::json!(["auto", "none"]), &[], None, "default (the server's /v1/models does not hold tool_choice required)"),
        (serde_json::Value::Null, &[], None, "default (the server's /v1/models does not hold tool_choice required)"),
        (serde_json::json!(["auto", "none", "required"]), &["--calls", "auto"], None, "setting"),
    ];
    for (choices, more, sent, from) in cases {
        let first = if sent.is_some() { answer.clone() } else { says("Done.") };
        let (url, bodies) = common::model_with(vec![first], held(choices.clone()));
        let out = exec(&p, &url, more);
        assert_eq!(out.status.code(), Some(0), "{choices} {more:?}: {}", said(&out));
        let body = bodies.recv().unwrap();
        assert_eq!(body["tool_choice"].as_str(), sent, "{choices} {more:?}: {body}");
        let journal = session_of(&out);
        let h = header_of(&journal);
        assert_eq!((h["calls"].as_str(), h["calls_from"].as_str()), (Some(sent.unwrap_or("auto")), Some(from)), "{choices}: {h}");
        assert_eq!(verified(nibux(&p), &journal), Ok(()), "{choices} {more:?}: verify takes the mode from the header");
    }
}
