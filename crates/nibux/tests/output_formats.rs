//! `exec --output-format text|json|stream-json` (design page §36): `stream-json` the JSON lines (the default),
//! `text` the screen of `chat`, `json` ONE object at the end; `--view text|json` an alias. Each run has the test's own
//! `~/.nibux` (`common`).
mod common;

use common::{model, says};
use serde_json::{json, Value};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Output;

fn project(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("nibux-format-bin-{}-{}", name, std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    let _ = fs::remove_dir_all(dir.with_extension("user-nibux"));
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("notes.txt"), "alpha\n").unwrap();
    common::real(&dir)
}

fn exec(p: &Path, url: &str, more: &[&str]) -> Output {
    common::nibux_at_home(p, &p.with_extension("user-nibux")).args(["exec", "Do it.", "--base-url", url, "--model", "m"]).args(more).output().unwrap()
}

fn said(out: &Output) -> String {
    format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr))
}

fn read_call() -> Value {
    json!({"tool_calls": [{"index": 0, "id": "c1", "type": "function", "function": {"name": "read", "arguments": "{\"path\": \"notes.txt\"}"}}]})
}

#[test]
fn json_is_one_object_at_the_end_with_the_outcome_the_answer_the_session_the_usage_and_the_exit_code() {
    if !common::test_home("json_is_one_object_at_the_end_with_the_outcome_the_answer_the_session_the_usage_and_the_exit_code") {
        return;
    }
    let p = project("json");
    let (url, _) = model(vec![read_call(), says("It says alpha.")]);
    let out = exec(&p, &url, &["--output-format", "json"]);
    assert_eq!(out.status.code(), Some(0), "{}", said(&out));
    let stdout = String::from_utf8_lossy(&out.stdout).to_string();
    assert_eq!(stdout.lines().count(), 1, "one object: {stdout}");
    let end: Value = serde_json::from_str(stdout.trim()).unwrap();
    assert_eq!((end["outcome"].as_str(), end["answer"].as_str(), end["exit_code"].as_u64()), (Some("done"), Some("It says alpha."), Some(0)), "{end}");
    assert_eq!(end["usage"], json!({"prompt_tokens": 100, "completion_tokens": 20, "requests": 2}), "the totals the server counted: {end}");
    assert!(Path::new(end["session"].as_str().unwrap()).exists(), "{end}");
    assert_eq!(end["level"], "project");

    let out = exec(&p, "http://127.0.0.1:9/v1", &["--output-format", "json"]);
    assert_eq!(out.status.code(), Some(4), "{}", said(&out));
    let end: Value = serde_json::from_str(String::from_utf8_lossy(&out.stdout).trim()).unwrap();
    assert_eq!((end["outcome"].as_str(), end["exit_code"].as_u64()), (Some("failed"), Some(4)), "{end}");
    assert!(end["why"].as_str().unwrap().contains("could not be reached"), "{end}");
    assert_eq!(end["usage"], json!({"prompt_tokens": 0, "completion_tokens": 0, "requests": 0}), "{end}");
}

#[test]
fn stream_json_is_the_default_text_the_screen_and_view_an_alias() {
    if !common::test_home("stream_json_is_the_default_text_the_screen_and_view_an_alias") {
        return;
    }
    let p = project("formats");
    let lines = |out: &Output| String::from_utf8_lossy(&out.stdout).lines().map(|l| serde_json::from_str::<Value>(l).unwrap()).collect::<Vec<_>>();
    for flags in [vec![], vec!["--output-format", "stream-json"], vec!["--view", "json"]] {
        let (url, _) = model(vec![read_call(), says("It says alpha.")]);
        let out = exec(&p, &url, &flags);
        assert_eq!(out.status.code(), Some(0), "{flags:?}: {}", said(&out));
        let all = lines(&out);
        assert!(all.len() > 2 && all.iter().any(|e| e["event"] == "call"), "{flags:?}: JSON lines: {}", said(&out));
        assert_eq!(all.last().unwrap()["event"], "end", "{flags:?}");
    }
    for flags in [vec!["--output-format", "text"], vec!["--view", "text"]] {
        let (url, _) = model(vec![says("It says alpha.")]);
        let out = exec(&p, &url, &flags);
        assert_eq!(out.status.code(), Some(0), "{flags:?}: {}", said(&out));
        assert!(String::from_utf8_lossy(&out.stdout).starts_with("NBX Code"), "{flags:?}: the screen: {}", said(&out));
    }
    fs::create_dir_all(p.with_extension("user-nibux")).unwrap();
    fs::write(p.with_extension("user-nibux").join("settings.json"), r#"{"output_format": "json"}"#).unwrap();
    let (url, _) = model(vec![says("It says alpha.")]);
    let out = exec(&p, &url, &[]);
    assert_eq!(String::from_utf8_lossy(&out.stdout).lines().count(), 1, "the setting: {}", said(&out));
    let out = exec(&p, &url, &["--output-format", "yaml"]);
    assert_eq!(out.status.code(), Some(64), "{}", said(&out));
    assert!(said(&out).contains("--output-format") && said(&out).contains("stream-json"), "{}", said(&out));
}

/// A write nobody was there to allow: the model answered, the task is not done. Every format says it, with the option
/// that allows it; with that option the same task is done.
#[test]
fn a_refused_write_does_not_end_done_in_any_format_and_the_option_named_allows_it() {
    if !common::test_home("a_refused_write_does_not_end_done_in_any_format_and_the_option_named_allows_it") {
        return;
    }
    let p = project("refused");
    let write = || json!({"tool_calls": [{"index": 0, "id": "c1", "type": "function", "function": {
        "name": "create", "arguments": "{\"path\": \"hello.txt\", \"text\": \"hello\\n\"}"}}]});
    for format in ["text", "json", "stream-json"] {
        let (url, _) = model(vec![write(), write(), says("I wrote it.")]);
        let out = exec(&p, &url, &["--output-format", format]);
        assert_eq!(out.status.code(), Some(7), "{format}: {}", said(&out));
        assert!(!p.join("hello.txt").exists(), "{format}");
        let stdout = String::from_utf8_lossy(&out.stdout).to_string();
        assert!(stdout.contains("I wrote it.") && stdout.contains("create was refused"), "{format}: {stdout}");
        if format == "text" {
            assert!(stdout.contains("--approve edits would allow it"), "{stdout}");
            continue;
        }
        let end: Value = serde_json::from_str(stdout.lines().last().unwrap()).unwrap();
        assert_eq!((end["outcome"].as_str(), end["answer"].as_str()), (Some("refused"), Some("I wrote it.")), "{end}");
        assert_eq!(end["why"].as_str().unwrap().matches("--approve edits would allow it").count(), 1, "said once: {end}");
        assert!(format != "json" || end["exit_code"] == 7, "{end}");
    }
    let (url, _) = model(vec![write(), says("I wrote it.")]);
    let out = exec(&p, &url, &["--output-format", "json", "--approve", "edits"]);
    assert_eq!(out.status.code(), Some(0), "{}", said(&out));
    let end: Value = serde_json::from_str(String::from_utf8_lossy(&out.stdout).trim()).unwrap();
    assert!(end["outcome"] == "done" && end.get("why").is_none(), "{end}");
    assert!(p.join("hello.txt").exists());
}
