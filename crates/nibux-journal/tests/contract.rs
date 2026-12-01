//! The journal's contract, from outside the crate.
use nibux_journal::{Event, Journal, JournalError, Kind, Redactor};
use serde_json::json;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

fn project(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("nibux-journal-{}-{}", name, std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn three(dir: &Path) -> PathBuf {
    let mut j = Journal::create(dir, "s1", json!({"nibux": "0.1.0"}), Redactor::none()).unwrap();
    assert_eq!(j.append(Kind::Request, json!({"n": 1})).unwrap(), 1);
    assert_eq!(j.append(Kind::Response, json!({"n": 2})).unwrap(), 2);
    j.path().to_path_buf()
}

#[test]
fn what_is_appended_is_read_back_in_order_with_its_sequence() {
    let dir = project("roundtrip");
    let path = three(&dir);
    let events: Vec<Event> = Journal::read(&path).unwrap();
    assert_eq!(events.iter().map(|e| e.seq).collect::<Vec<_>>(), vec![0, 1, 2]);
    assert_eq!(events[0].kind, Kind::SessionStart);
    assert_eq!(events[0].data["session"], "s1");
    assert_eq!(events[0].data["header"]["nibux"], "0.1.0");
    assert_eq!(events[2].data, json!({"n": 2}));
}

#[test]
fn the_directory_is_ignored_by_git_from_its_creation() {
    let dir = project("gitignore");
    three(&dir);
    assert_eq!(fs::read_to_string(dir.join(".nibux/.gitignore")).unwrap(), "sessions/\n*.local.*\nhistory\n",
               "the sessions, the local files and the chat's history: a team shares the rest (design pages §25, §19)");
}

#[test]
fn a_session_that_exists_is_never_created_over() {
    let dir = project("twice");
    three(&dir);
    let again = Journal::create(&dir, "s1", json!({}), Redactor::none());
    assert!(matches!(again, Err(JournalError::Exists(_))), "an existing journal must not be truncated");
    assert_eq!(Journal::read(&dir.join(".nibux/sessions/s1.jsonl")).unwrap().len(), 3);
}

#[test]
fn an_opened_journal_continues_the_sequence_and_never_rewrites_a_line() {
    let dir = project("continue");
    let path = three(&dir);
    let before = fs::read(&path).unwrap();
    let mut j = Journal::open(&path, Redactor::none()).unwrap();
    assert_eq!(j.append(Kind::ToolCall, json!({"tool": "shell"})).unwrap(), 3);
    let after = fs::read(&path).unwrap();
    assert_eq!(&after[..before.len()], &before[..], "the lines already written are byte for byte what they were");
}

#[test]
fn a_torn_last_line_is_refused_by_name_and_repaired_by_name() {
    let dir = project("torn");
    let path = three(&dir);
    let whole = fs::read(&path).unwrap();
    fs::OpenOptions::new().append(true).open(&path).unwrap().write_all(b"{\"seq\":3,\"t_ms\":1,\"kind\":\"requ").unwrap();
    match Journal::read(&path) {
        Err(JournalError::Torn { last_whole_seq, .. }) => assert_eq!(last_whole_seq, 2),
        other => panic!("a torn last line must be refused by name, got {other:?}"),
    }
    assert!(matches!(Journal::open(&path, Redactor::none()), Err(JournalError::Torn { .. })));
    assert_eq!(Journal::repair(&path).unwrap(), 2, "the repair says the last whole event's sequence number");
    let events = Journal::read(&path).unwrap();
    assert_eq!(events.len(), 4);
    assert_eq!(events[3].kind, Kind::Repair);
    assert_eq!(events[3].data["truncated_after_seq"], 2);
    assert_eq!(&fs::read(&path).unwrap()[..whole.len()], &whole[..], "the whole events are untouched");
}

/// The message names what really works: no `nibux resume --repair` exists (review finding: a command that is not there).
#[test]
fn a_torn_journal_says_how_to_continue_with_what_exists() {
    let dir = project("tornsaid");
    let path = three(&dir);
    let whole = fs::read(&path).unwrap().len();
    fs::OpenOptions::new().append(true).open(&path).unwrap().write_all(b"{\"seq\":3,\"t_").unwrap();
    let said = Journal::read(&path).unwrap_err().to_string();
    assert!(!said.contains("--repair") && !said.contains("nibux resume"), "no command that does not exist: {said}");
    assert!(said.contains("last line is torn") && said.contains("last whole event is 2"), "{said}");
    assert!(said.contains(&format!("head -c {whole} ")), "the copy without the torn line, by its bytes: {said}");
    assert!(said.contains("--resume") && said.contains("new session"), "the two ways on: {said}");
}

#[test]
fn a_whole_journal_has_nothing_to_repair() {
    let dir = project("norepair");
    let path = three(&dir);
    assert!(matches!(Journal::repair(&path), Err(JournalError::NothingToRepair)));
}

#[test]
fn a_broken_line_that_is_not_the_last_is_corruption_not_a_tear() {
    let dir = project("corrupt");
    let path = three(&dir);
    let text = fs::read_to_string(&path).unwrap();
    let mut lines: Vec<&str> = text.lines().collect();
    lines[1] = "{\"seq\":1,\"t_ms\":1,\"kind\":";
    fs::write(&path, lines.join("\n") + "\n").unwrap();
    assert!(matches!(Journal::read(&path), Err(JournalError::Corrupt { line: 2, .. })));
    assert!(matches!(Journal::repair(&path), Err(JournalError::Corrupt { line: 2, .. })), "a repair never cuts whole events away");
}

#[test]
fn a_sequence_that_does_not_count_up_is_corruption() {
    let dir = project("gap");
    let path = three(&dir);
    let text = fs::read_to_string(&path).unwrap().replace("\"seq\":2", "\"seq\":5");
    fs::write(&path, text).unwrap();
    assert!(matches!(Journal::read(&path), Err(JournalError::Corrupt { line: 3, .. })));
}

#[test]
fn a_fork_copies_the_events_up_to_a_point_and_names_its_parent() {
    let dir = project("fork");
    let path = three(&dir);
    let mut child = Journal::fork(&path, 1, "s2", Redactor::none()).unwrap();
    assert_eq!(child.append(Kind::Request, json!({"n": "other"})).unwrap(), 3);
    let events = Journal::read(child.path()).unwrap();
    assert_eq!(events.iter().map(|e| e.kind).collect::<Vec<_>>(),
               vec![Kind::SessionStart, Kind::Request, Kind::Fork, Kind::Request]);
    assert_eq!(events[2].data, json!({"parent": "s1", "at_seq": 1, "session": "s2"}));
    assert_eq!(Journal::read(&path).unwrap().len(), 3, "the parent is not touched");
    assert!(matches!(Journal::fork(&path, 9, "s3", Redactor::none()), Err(JournalError::NoSuchSeq(9))));
}

#[test]
fn the_value_of_a_stripped_variable_is_never_written() {
    let dir = project("redact");
    let redactor = Redactor::new(vec![("API_TOKEN".to_string(), "sk-live-12345678".to_string()),
                                      ("SHORT".to_string(), "ab".to_string())]);
    let mut j = Journal::create(&dir, "s1", json!({"note": "sk-live-12345678"}), redactor).unwrap();
    j.append(Kind::ToolResult, json!({"output": "token=sk-live-12345678 done", "nested": ["x sk-live-12345678"],
                                      "ab": "about"})).unwrap();
    let raw = fs::read_to_string(j.path()).unwrap();
    assert!(!raw.contains("sk-live-12345678"), "the secret's value reached the journal: {raw}");
    assert!(raw.contains("token=[redacted:API_TOKEN] done"));
    assert!(raw.contains("about"), "a value too short to be a secret is not hunted through the text");
}

#[test]
fn a_session_name_cannot_leave_the_sessions_directory() {
    let dir = project("name");
    for bad in ["../x", "a/b", "", ".", "a\\b"] {
        assert!(matches!(Journal::create(&dir, bad, json!({}), Redactor::none()), Err(JournalError::BadName(_))), "{bad:?}");
    }
}

/// Review finding M-a: nibux never writes its own files through a link. A `.nibux`, `.nibux/sessions` or `.nibux/.gitignore`
/// that is a link (even to nothing) is refused by name, and nothing is created where it points.
#[cfg(unix)]
#[test]
fn nibuxs_own_folder_files_are_never_written_through_a_link() {
    use std::os::unix::fs::symlink;
    for (case, at) in [("top", ".nibux"), ("sessions", ".nibux/sessions"), ("ignore", ".nibux/.gitignore")] {
        let p = project(&format!("own-{case}"));
        let outside = p.with_extension("outside");
        let _ = fs::remove_dir_all(&outside);
        fs::create_dir_all(&outside).unwrap();
        fs::create_dir_all(p.join(Path::new(at).parent().unwrap())).unwrap();
        let target = outside.join("made");
        symlink(&target, p.join(at)).unwrap();                 // a link to nothing yet
        let refused = Journal::make_dir(&p).err().map(|e| e.to_string()).unwrap_or_default();
        assert!(!target.exists(), "{at}: nibux created what the link points to, outside the project");
        assert!(refused.contains(at) && refused.contains("is a link"), "{at}: refused by name: {refused:?}");
        let create = Journal::create(&p, "s1", json!({}), Redactor::default());
        assert!(create.is_err() && !target.exists(), "{at}: a session's journal is not written through it either");
    }
}
