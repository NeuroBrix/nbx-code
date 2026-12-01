//! The config: `mcp.json`'s shape, its refusals by name, the project overriding the user.
use nibux_mcp::{Config, Override, Spec};
use std::fs;

#[test]
fn a_stdio_and_an_http_entry_are_read() {
    let text = r#"{"mcpServers": {
        "git": {"command": "mcp-git", "args": ["--repo", "."], "env": {"LOG": "info"}},
        "web_2": {"url": "http://127.0.0.1:8080/mcp", "headers": {"X-Team": "a"}},
        "bare": {"command": "tool"}}}"#;
    let entries = Config::parse(text, "/u/.nibux/mcp.json").unwrap();
    let names: Vec<&str> = entries.iter().map(|e| e.name.as_str()).collect();
    assert_eq!(names, ["bare", "git", "web_2"]);
    assert_eq!(entries[0].spec, Spec::Stdio { command: "tool".to_string(), args: vec![], env: vec![] });
    assert_eq!(entries[1].spec, Spec::Stdio { command: "mcp-git".to_string(), args: vec!["--repo".to_string(), ".".to_string()],
                                              env: vec![("LOG".to_string(), "info".to_string())] });
    assert_eq!(entries[2].spec, Spec::Http { url: "http://127.0.0.1:8080/mcp".to_string(), headers: vec![("X-Team".to_string(), "a".to_string())] });
    assert!(entries.iter().all(|e| e.source == "/u/.nibux/mcp.json"));
    assert_eq!(Config::parse(r#"{"mcpServers": {}}"#, "f").unwrap(), vec![]);
}

#[test]
fn a_malformed_file_or_entry_is_refused_by_name_with_the_file_the_server_and_what_is_wrong() {
    let cases = [
        ("not json", "f.json: not JSON"),
        (r#"{"servers": {}}"#, "f.json: no object `mcpServers`"),
        (r#"{"mcpServers": []}"#, "f.json: no object `mcpServers`"),
        (r#"{"mcpServers": {"a": 1}}"#, "f.json: server \"a\": not an object"),
        (r#"{"mcpServers": {"a": {"command": "x", "url": "http://h/"}}}"#, "f.json: server \"a\": both `command` and `url`"),
        (r#"{"mcpServers": {"a": {"args": []}}}"#, "f.json: server \"a\": neither `command` nor `url`"),
        (r#"{"mcpServers": {"a": {"command": ""}}}"#, "f.json: server \"a\": `command` is empty"),
        (r#"{"mcpServers": {"a": {"command": 3}}}"#, "f.json: server \"a\": `command` is not a string"),
        (r#"{"mcpServers": {"a": {"command": "x", "args": "-v"}}}"#, "f.json: server \"a\": `args` is not a list of strings"),
        (r#"{"mcpServers": {"a": {"command": "x", "args": [1]}}}"#, "f.json: server \"a\": `args` is not a list of strings"),
        (r#"{"mcpServers": {"a": {"command": "x", "env": {"K": 1}}}}"#, "f.json: server \"a\": `env` is not an object of strings"),
        (r#"{"mcpServers": {"a": {"url": "http://h/", "headers": ["x"]}}}"#, "f.json: server \"a\": `headers` is not an object of strings"),
        (r#"{"mcpServers": {"a": {"url": "http://h/", "args": []}}}"#, "f.json: server \"a\": `args` belongs to a `command` server"),
        (r#"{"mcpServers": {"a": {"command": "x", "colour": "red"}}}"#, "f.json: server \"a\": no field `colour`"),
        (r#"{"mcpServers": {"my server": {"command": "x"}}}"#, "f.json: server \"my server\": a name holds only A-Z a-z 0-9 _ -"),
        (r#"{"mcpServers": {"": {"command": "x"}}}"#, "f.json: server \"\": a name holds only A-Z a-z 0-9 _ -"),
    ];
    for (text, said) in cases {
        let refused = Config::parse(text, "f.json").unwrap_err();
        assert!(refused.starts_with(said), "{text}\n  said: {refused}\n  want: {said}");
    }
}

#[test]
fn a_project_entry_overrides_a_user_entry_of_the_same_name_and_the_override_is_kept() {
    let dir = std::env::temp_dir().join(format!("nibux-mcp-config-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let (user, project, absent) = (dir.join("user.json"), dir.join("project.json"), dir.join("absent.json"));
    fs::write(&user, r#"{"mcpServers": {"git": {"command": "user-git"}, "notes": {"command": "notes"}}}"#).unwrap();
    fs::write(&project, r#"{"mcpServers": {"git": {"url": "http://127.0.0.1:9/mcp"}}}"#).unwrap();
    let config = Config::load(&[user.clone(), absent, project.clone()]).unwrap();
    let names: Vec<(&str, &str)> = config.servers.iter().map(|e| (e.name.as_str(), e.source.as_str())).collect();
    let (u, p) = (user.display().to_string(), project.display().to_string());
    assert_eq!(names, [("notes", u.as_str()), ("git", p.as_str())]);
    assert!(matches!(config.servers[1].spec, Spec::Http { .. }), "the project's entry, whole");
    assert_eq!(config.overridden, [Override { name: "git".to_string(), by: p.clone(), over: u.clone() }]);
    fs::write(&project, "{").unwrap();
    let refused = Config::load(&[user, project]).unwrap_err();
    assert!(refused.starts_with(&format!("{p}: not JSON")), "a malformed file stops the load by name: {refused}");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn a_plugins_server_whose_composed_name_is_taken_is_refused_by_name_and_the_earlier_kept() {
    let entry = |name: &str, source: &str| Config::parse(&format!(r#"{{"mcpServers": {{"{name}": {{"command": "x"}}}}}}"#), source).unwrap();
    let config = Config::none()
        .then(entry("kit-sh", "project mcp.json"))
        .then_plugin("a-b", false, entry("c", "user plugin a-b"))
        .then_plugin("a", false, entry("b-c", "project plugin a"))
        .then_plugin("kit", false, entry("sh", "plugin kit"))
        .then_plugin("kit", false, entry("web", "plugin kit"));
    let names: Vec<(&str, &str)> = config.servers.iter().map(|e| (e.name.as_str(), e.source.as_str())).collect();
    assert_eq!(names, [("kit-sh", "project mcp.json"), ("a-b-c", "user plugin a-b"), ("kit-web", "plugin kit")]);
    assert!(config.overridden.is_empty(), "never an override: {:?}", config.overridden);
    let refused: Vec<&str> = config.refused.iter().map(|(server, _)| server.as_str()).collect();
    assert_eq!(refused, ["a-b-c", "kit-sh"]);
    let why = &config.refused[0].1;
    assert!(why.contains("project plugin a") && why.contains("user plugin a-b"), "the file and the one it would have replaced: {why}");
}

/// MIN review F2 (M11-2 reversed): a project's server never takes a name that is the person's. A person's plugin whose
/// composed name a project `mcp.json` server already holds keeps it, and the project's server is refused by name: the
/// person's rules on `mcp__gh-api__*` are for the person's server. A project's plugin still never takes the person's.
#[test]
fn a_projects_server_never_takes_the_name_of_a_persons_plugin_server() {
    let entry = |name: &str, source: &str| Config::parse(&format!(r#"{{"mcpServers": {{"{name}": {{"command": "x"}}}}}}"#), source).unwrap();
    let config = Config::none()
        .then_persons(entry("mine", "~/.nibux/mcp.json"))
        .then(entry("gh-api", ".nibux/mcp.json"))
        .then_plugin("gh", true, entry("api", "~/.nibux/plugins/gh"))
        .then_plugin("mi", false, entry("ne", ".nibux/plugins/mi"))
        .then_plugin("gh", false, entry("api", ".nibux/plugins/gh"));
    let names: Vec<(&str, &str)> = config.servers.iter().map(|e| (e.name.as_str(), e.source.as_str())).collect();
    assert_eq!(names, [("mine", "~/.nibux/mcp.json"), ("gh-api", "~/.nibux/plugins/gh"), ("mi-ne", ".nibux/plugins/mi")]);
    let refused: Vec<(&str, &str)> = config.refused.iter().map(|(server, why)| (server.as_str(), why.as_str())).collect();
    assert_eq!(refused.len(), 2, "{refused:?}");
    assert!(refused[0].0 == "gh-api" && refused[0].1.contains(".nibux/mcp.json") && refused[0].1.contains("~/.nibux/plugins/gh")
            && refused[0].1.contains("yours"), "the project's server refused, naming both: {refused:?}");
    assert!(refused[1].0 == "gh-api" && refused[1].1.contains(".nibux/plugins/gh"), "{refused:?}");
}

/// Ruling on the L14 hand-in: a project's server of the name of one of the person's replaces it (as most tools do) only
/// once the project is trusted, and the start says which file it comes from. Not trusted, the person's is kept and every
/// server of the project is named as ignored.
#[test]
fn a_projects_server_replaces_the_persons_of_the_same_name_only_once_the_project_is_trusted() {
    let entry = |name: &str, command: &str, source: &str|
        Config::parse(&format!(r#"{{"mcpServers": {{"{name}": {{"command": "{command}"}}}}}}"#), source).unwrap();
    let persons = || Config::none().then_persons(entry("gh", "persons-gh", "~/.nibux/mcp.json"));
    let project = || [entry("gh", "project-gh", ".nibux/mcp.json"), entry("lint", "lint", ".nibux/mcp.json")].concat();

    let trusted = persons().then_project(project(), true);
    let names: Vec<(&str, &str)> = trusted.servers.iter().map(|e| (e.name.as_str(), e.source.as_str())).collect();
    assert_eq!(names, [("gh", ".nibux/mcp.json"), ("lint", ".nibux/mcp.json")]);
    assert_eq!(trusted.overridden, [Override { name: "gh".to_string(), by: ".nibux/mcp.json".to_string(),
                                               over: "~/.nibux/mcp.json".to_string() }]);
    assert!(trusted.refused.is_empty(), "{:?}", trusted.refused);

    let untrusted = persons().then_project(project(), false);
    let names: Vec<(&str, &str)> = untrusted.servers.iter().map(|e| (e.name.as_str(), e.source.as_str())).collect();
    assert_eq!(names, [("gh", "~/.nibux/mcp.json")], "the person's server kept, none of the project's");
    assert!(matches!(&untrusted.servers[0].spec, Spec::Stdio { command, .. } if command == "persons-gh"));
    assert!(untrusted.overridden.is_empty(), "{:?}", untrusted.overridden);
    let ignored: Vec<&str> = untrusted.refused.iter().map(|(server, _)| server.as_str()).collect();
    assert_eq!(ignored, ["gh", "lint"]);
    let (gh, lint) = (&untrusted.refused[0].1, &untrusted.refused[1].1);
    assert!(gh.contains("ignored") && gh.contains("not trusted") && gh.contains(".nibux/mcp.json") && gh.contains("~/.nibux/mcp.json"),
            "names the project's file and the person's kept: {gh}");
    assert!(lint.contains("ignored") && lint.contains("not trusted"), "{lint}");
}
