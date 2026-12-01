//! The settings (lot L14, design page §36): `~/.nibux/settings.json` < `<project>/.nibux/settings.json` <
//! `<project>/.nibux/settings.local.json` < `NIBUX_<KEY>` < the command line; each value's origin in the header.
//! Each run has the test's own `~/.nibux` (`common`): the person's real files are never read or written.
#![cfg(any(target_os = "macos", target_os = "linux"))]
mod common;

use common::{header_of, model, session_of};
use serde_json::json;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

/// A project of its own, and its test `~/.nibux` (`user`), both empty.
fn project(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("nibux-settings-bin-{}-{}", name, std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    let _ = fs::remove_dir_all(dir.with_extension("user-nibux"));
    fs::create_dir_all(&dir).unwrap();
    fs::create_dir_all(dir.with_extension("user-nibux")).unwrap();
    dir.canonicalize().unwrap()
}

fn user(p: &Path) -> PathBuf {
    p.with_extension("user-nibux")
}

fn put(path: &Path, text: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

fn nibux(project: &Path) -> Command {
    let mut command = common::nibux_at_home(project, &user(project));
    command.env_remove("NIBUX_MODEL").env_remove("NIBUX_BASE_URL").env_remove("NIBUX_MAX_TURNS");
    command
}

fn said(out: &Output) -> String {
    format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr))
}

#[test]
fn the_layers_give_the_options_in_order_and_the_header_says_where_each_came_from() {
    if !common::bubblewrap("the_layers_give_the_options_in_order_and_the_header_says_where_each_came_from") {
        return;
    }
    let p = project("layers");
    let (url, bodies) = model(vec![json!({"content": "Done."}), json!({"content": "Done again."})]);
    put(&user(&p).join("settings.json"), &json!({"base_url": url, "model": "from-user", "max_turns": 5, "theme": "light"}).to_string());
    put(&p.join(".nibux/settings.json"), r#"{"model": "from-project", "approve": "free"}"#);
    put(&p.join(".nibux/settings.local.json"), r#"{"model": "from-local"}"#);
    let out = nibux(&p).args(["exec", "Do it.", "--trust-project", "--max-turns", "9"]).env("NIBUX_MAX_TURNS", "7").output().unwrap();
    assert_eq!(out.status.code(), Some(0), "{}", said(&out));
    assert_eq!(bodies.recv().unwrap()["model"], "from-local", "the local file beats the project's and the person's");
    let h = header_of(&session_of(&out));
    assert_eq!((h["model"].as_str(), h["approve"].as_str()), (Some("from-local"), Some("free")), "{h}");
    let origins = &h["settings"];
    assert!(origins["base_url"].as_str().is_some_and(|o| o.starts_with("user ") && o.ends_with(".nibux/settings.json")), "{origins}");
    assert_eq!(origins["approve"].as_str(), Some(format!("project {}", p.join(".nibux/settings.json").display()).as_str()), "{origins}");
    assert_eq!(origins["model"].as_str(), Some(format!("local {}", p.join(".nibux/settings.local.json").display()).as_str()), "{origins}");
    assert_eq!(origins["max_turns"], "flag --max-turns", "the command line beats the environment: {origins}");
    assert!(origins.get("level").is_none(), "a default has no origin: {origins}");
    let out = nibux(&p).args(["exec", "Do it.", "--trust-project"]).env("NIBUX_MODEL", "from-env").output().unwrap();
    assert_eq!(out.status.code(), Some(0), "{}", said(&out));
    assert_eq!(bodies.recv().unwrap()["model"], "from-env", "the environment beats every file");
    assert_eq!(header_of(&session_of(&out))["settings"]["model"], "env NIBUX_MODEL");
}

#[test]
fn a_project_settings_file_is_asked_about_first_and_says_what_it_can_do() {
    if !common::bubblewrap("a_project_settings_file_is_asked_about_first_and_says_what_it_can_do") {
        return;
    }
    let p = project("trusted");
    put(&p.join(".nibux/settings.json"), r#"{"approve": "free"}"#);
    let out = nibux(&p).args(["exec", "Do it.", "--base-url", "http://127.0.0.1:9/v1", "--model", "m"]).output().unwrap();
    assert_eq!(out.status.code(), Some(64), "{}", said(&out));
    assert!(said(&out).contains("settings.json: may change the server, the model, the proxy, and widen the approval mode"), "{}", said(&out));
}

#[test]
fn an_unknown_key_or_a_wrong_type_is_refused_by_name_with_its_file() {
    if !common::bubblewrap("an_unknown_key_or_a_wrong_type_is_refused_by_name_with_its_file") {
        return;
    }
    let p = project("refused");
    let file = user(&p).join("settings.json");
    for (text, named) in [(r#"{"modle": "m"}"#, "\"modle\""), (r#"{"max_tokens": "many"}"#, "max_tokens"),
                          (r#"{"approve": "yolo"}"#, "approve"), (r#"{"trust_project": true}"#, "\"trust_project\""), ("[1]", "an object")] {
        put(&file, text);
        let out = nibux(&p).args(["exec", "Do it.", "--base-url", "http://127.0.0.1:9/v1", "--model", "m"]).output().unwrap();
        assert_eq!(out.status.code(), Some(64), "{text}: {}", said(&out));
        assert!(said(&out).contains(".nibux/settings.json") && said(&out).contains(named), "{text}: {}", said(&out));
    }
    assert!(!p.join(".nibux").exists(), "a refused setting starts no session");
}
