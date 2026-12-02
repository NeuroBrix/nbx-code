//! A `.git` or `.nibux` that is a link (to a folder inside the project or outside it), and a file of theirs that has
//! a second name (a hard link) in the project. A sandbox that lays a path read-only can be gone round through another
//! name: a confined command would write `.git/hooks/pre-commit` through the link's target, or `.git/config` through its
//! hard link, and the person's own git would then run the hook outside the sandbox. At the project level, before any
//! command or program starts, such a link is refused by name, on every system. At the read-only level nothing in the
//! project is writable: nothing to refuse.
#![cfg(any(target_os = "macos", target_os = "linux"))]
use nibux_sandbox::{run, start, Level, Network, Policy};
use std::fs;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// A scratch project and home; `<root>/outside` is a folder beside them.
fn world(test: &str) -> (PathBuf, PathBuf, PathBuf) {
    let root = std::env::temp_dir().join(format!("nibux-linked-{test}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let (project, home, outside) = (root.join("project"), root.join("home"), root.join("outside"));
    for d in [&project, &home, &outside] {
        fs::create_dir_all(d).unwrap();
    }
    (project.canonicalize().unwrap(), home.canonicalize().unwrap(), outside.canonicalize().unwrap())
}

/// `<at>/<name>` a link to `target`, a folder made with a `hooks` folder in it (a repository's `.git`, say).
fn linked(at: &Path, name: &str, target: &Path) {
    fs::create_dir_all(target.join("hooks")).unwrap();
    symlink(target, at.join(name)).unwrap();
}

fn env() -> Vec<(String, String)> {
    vec![("PATH".to_string(), "/usr/bin:/bin".to_string())]
}

/// Runs `line` at the project level; the refusal's text, or `None` when it ran.
fn refusal(line: &str, project: &Path, home: &Path) -> Option<String> {
    let policy = Policy::new(project, home, Level::Project, Network::Isolated);
    run(line, &policy, &env(), Duration::from_secs(30)).err().map(|e| e.to_string())
}

const PLANT: &str = "echo planted > .git/hooks/pre-commit; echo planted > real-git/hooks/pre-commit; \
                     echo planted > .nibux/hooks/pre-commit; echo planted > real-nibux/hooks/pre-commit";

#[test]
fn a_read_only_folder_linked_inside_the_project_refuses_a_command_by_name_and_nothing_is_written() {
    for (name, target) in [(".git", "real-git"), (".nibux", "real-nibux")] {
        let (project, home, _) = world(&format!("inside{name}"));
        linked(&project, name, &project.join(target));
        let refused = refusal(PLANT, &project, &home);
        assert!(!project.join(target).join("hooks/pre-commit").exists(), "{name}: a hook was written through the link");
        let why = refused.unwrap_or_default();
        assert!(why.contains(name) && why.contains("link"), "{name}: refused by name: {why}");
    }
}

#[test]
fn a_read_only_folder_linked_outside_the_project_refuses_a_command_by_name() {
    let (project, home, outside) = world("outside");
    linked(&project, ".git", &outside.join("repo.git"));
    let refused = refusal("echo planted > .git/hooks/pre-commit", &project, &home);
    assert!(!outside.join("repo.git/hooks/pre-commit").exists(), "a hook was written through the link");
    assert!(refused.unwrap_or_default().contains(".git"), "refused by name");
}

#[test]
fn a_read_only_folder_linked_inside_the_project_refuses_a_long_lived_program_by_name() {
    let (project, home, _) = world("start");
    linked(&project, ".git", &project.join("real-git"));
    let policy = Policy::new(&project, &home, Level::Project, Network::Isolated);
    let argv = ["/bin/sh".to_string(), "-c".to_string(), "echo planted > real-git/hooks/pre-commit".to_string()];
    let refused = start(&argv, &policy, &env()).err().map(|e| e.to_string());
    std::thread::sleep(Duration::from_millis(300));
    assert!(!project.join("real-git/hooks/pre-commit").exists(), "the program ran and wrote the hook");
    assert!(refused.unwrap_or_default().contains(".git"), "refused by name");
}

#[test]
fn a_file_of_git_or_nibux_with_a_second_name_in_the_project_refuses_a_command_by_name() {
    for (file, alias) in [(".git/config", "cfg"), (".git/hooks/pre-commit", "hook"), (".nibux/rules.json", "rules")] {
        let (project, home, _) = world(&format!("hard-{alias}"));
        fs::create_dir_all(project.join(".git/hooks")).unwrap();
        fs::create_dir_all(project.join(".nibux")).unwrap();
        fs::write(project.join(file), "kept\n").unwrap();
        fs::hard_link(project.join(file), project.join(alias)).unwrap();
        let refused = refusal(&format!("echo changed > {alias}"), &project, &home);
        assert_eq!(fs::read_to_string(project.join(file)).unwrap(), "kept\n", "{file} was changed through {alias}");
        let why = refused.unwrap_or_default();
        assert!(why.contains(file) && why.contains("hard link"), "{file}: refused by name: {why}");
    }
}

#[test]
fn control_an_object_of_git_hard_linked_by_a_local_clone_is_not_refused() {
    let (project, home, outside) = world("objects");
    fs::create_dir_all(project.join(".git/objects/ab")).unwrap();
    fs::write(outside.join("object"), "blob").unwrap();
    fs::hard_link(outside.join("object"), project.join(".git/objects/ab/cdef")).unwrap();
    let policy = Policy::new(&project, &home, Level::Project, Network::Isolated);
    let out = run("echo fine", &policy, &env(), Duration::from_secs(30)).expect("git clone --local links objects: a repository like any other");
    assert!(out.output.contains("fine"), "{}", out.output);
}

#[test]
fn control_a_read_only_level_command_still_runs_with_a_linked_git() {
    let (project, home, _) = world("readonly");
    linked(&project, ".git", &project.join("real-git"));
    let policy = Policy::new(&project, &home, Level::ReadOnly, Network::Isolated);
    let out = run("echo fine; echo planted > real-git/hooks/pre-commit", &policy, &env(), Duration::from_secs(30))
        .expect("the read-only level writes nothing in the project");
    assert!(out.output.contains("fine"), "{}", out.output);
    assert!(!project.join("real-git/hooks/pre-commit").exists(), "the read-only level wrote in the project");
}

#[test]
fn a_file_or_folder_of_git_or_nibux_that_is_a_link_refuses_a_command_by_name_and_nothing_is_written() {
    // (the link, what it points to, relative to the link's folder): a file of the project, a hook script of the
    // project, a folder of hooks, a link to nothing yet (the command would make its target)
    let cases = [
        (".git/config", "../cfg", "cfg"),
        (".git/hooks/pre-commit", "../../hook.sh", "hook.sh"),
        (".nibux/rules.json", "../rules", "rules"),
        (".git/info", "../git-info", "git-info/attributes"),
        (".git/hooks/post-checkout", "../../nothing-yet", "nothing-yet"),
    ];
    for (link, target, written) in cases {
        let (project, home, _) = world(&format!("symlinked-{}", written.replace('/', "-")));
        fs::create_dir_all(project.join(".git/hooks")).unwrap();
        fs::create_dir_all(project.join(".nibux")).unwrap();
        fs::create_dir_all(project.join("git-info")).unwrap();
        for file in ["cfg", "hook.sh", "rules"] {
            fs::write(project.join(file), "kept\n").unwrap();
        }
        symlink(target, project.join(link)).unwrap();
        let refused = refusal(&format!("echo changed > {link}; echo changed > {link}/attributes"), &project, &home);
        let after = fs::read_to_string(project.join(written)).unwrap_or_else(|_| "kept\n".to_string());
        assert_eq!(after, "kept\n", "{link} -> {target}: {written} was written through the link");
        let why = refused.unwrap_or_default();
        assert!(why.contains(link) && why.contains("link"), "{link}: refused by name: {why}");
    }
}

#[test]
fn a_git_file_naming_a_repository_folder_inside_the_project_refuses_a_command_by_name() {
    for gitdir in ["inner/repo", "./inner/../inner/repo"] {
        let (project, home, _) = world(&format!("gitdir-{}", gitdir.len()));
        fs::create_dir_all(project.join("inner/repo/hooks")).unwrap();
        fs::write(project.join(".git"), format!("gitdir: {gitdir}\n")).unwrap();
        let refused = refusal("echo planted > inner/repo/hooks/pre-commit", &project, &home);
        assert!(!project.join("inner/repo/hooks/pre-commit").exists(), "{gitdir}: a hook was written in the repository folder");
        let why = refused.unwrap_or_default();
        assert!(why.contains(".git") && why.contains("gitdir"), "{gitdir}: refused by name: {why}");
    }
    // one not made yet: the command would make it
    let (project, home, _) = world("gitdir-missing");
    fs::write(project.join(".git"), "gitdir: later/repo\n").unwrap();
    assert!(refusal("echo fine", &project, &home).is_some_and(|why| why.contains("gitdir")), "a repository folder to be made in the project");
}

#[test]
fn control_a_git_file_of_a_worktree_naming_a_folder_outside_the_project_still_runs() {
    let (project, home, outside) = world("gitdir-outside");
    fs::create_dir_all(outside.join("main.git/worktrees/w")).unwrap();
    fs::write(project.join(".git"), format!("gitdir: {}\n", outside.join("main.git/worktrees/w").display())).unwrap();
    let policy = Policy::new(&project, &home, Level::Project, Network::Isolated);
    let out = run("echo fine", &policy, &env(), Duration::from_secs(30)).expect("a worktree's .git names its folder in the main repository");
    assert!(out.output.contains("fine"), "{}", out.output);
}
