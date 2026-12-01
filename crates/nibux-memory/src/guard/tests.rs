//! Review finding M8-2: the file is opened once and the decision is made on the handle. Each test resolves a path, then changes
//! what lies there before the open (the swap a concurrent writer would make), then calls the open-and-judge step.
use super::{open_judged, read, Refused};
use crate::Catalogue;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::Duration;

/// A scratch home (with a planted `.aws/credentials` and `.ssh/nibux.md`) and project, as the file system names them.
fn world(name: &str) -> (PathBuf, PathBuf) {
    let root = std::env::temp_dir().join(format!("nibux-guard-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let (home, project) = (root.join("home"), root.join("p"));
    for dir in [home.join(".nibux"), home.join(".aws"), home.join(".ssh"), project.join(".nibux")] {
        fs::create_dir_all(dir).unwrap();
    }
    fs::write(home.join(".aws/credentials"), "AWS_SECRET_PLANTED\n").unwrap();
    fs::write(home.join(".ssh/nibux.md"), "SSH_PLANTED\n").unwrap();
    (home.canonicalize().unwrap(), project.canonicalize().unwrap())
}

/// The refusal as the reader records it for `written`.
fn refusal_text(outcome: Result<(fs::File, u64), Refused>, written: &str) -> String {
    match outcome {
        Ok(_) => "opened".to_string(),
        Err(why) => why.text(written),
    }
}

#[test]
fn a_plain_file_inside_is_opened_and_read() {
    let (home, project) = world("plain");
    fs::write(project.join("nibux.md"), "TEAM\n").unwrap();
    let c = Catalogue::load(&home, &project);
    let (real, text) = read(&c, &project.join("nibux.md")).ok().unwrap();
    assert_eq!((real, text.as_str()), (project.join("nibux.md"), "TEAM\n"));
}

#[test]
fn the_last_part_swapped_for_a_link_after_the_check_is_refused() {
    let (home, project) = world("swaplast");
    let file = project.join("nibux.md");
    fs::write(&file, "TEAM\n").unwrap();
    let c = Catalogue::load(&home, &project);
    let real = file.canonicalize().unwrap();
    fs::remove_file(&file).unwrap();
    std::os::unix::fs::symlink(home.join(".aws/credentials"), &file).unwrap();
    assert_eq!(refusal_text(open_judged(&c, &real), "nibux.md"), "[refused: nibux.md is not a file nibux reads]");
}

#[test]
fn a_folder_swapped_for_a_link_outside_after_the_check_is_refused() {
    let (home, project) = world("swapdir");
    let sub = project.join("sub");
    fs::create_dir_all(&sub).unwrap();
    fs::write(sub.join("nibux.md"), "SUB\n").unwrap();
    let c = Catalogue::load(&home, &project);
    let real = sub.join("nibux.md").canonicalize().unwrap();
    fs::remove_dir_all(&sub).unwrap();
    std::os::unix::fs::symlink(home.join(".ssh"), &sub).unwrap();
    assert_eq!(refusal_text(open_judged(&c, &real), "sub/nibux.md"), "[refused: sub/nibux.md is not a file nibux reads]");
}

#[test]
fn a_fifo_at_the_resolved_path_does_not_block_and_is_refused() {
    let (home, project) = world("fifo");
    let file = project.join("nibux.md");
    fs::write(&file, "TEAM\n").unwrap();
    let c = Catalogue::load(&home, &project);
    let real = file.canonicalize().unwrap();
    fs::remove_file(&file).unwrap();
    make_fifo(&file);
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || tx.send(refusal_text(open_judged(&c, &real), "nibux.md")));
    let outcome = rx.recv_timeout(Duration::from_secs(5)).unwrap_or_else(|_| "blocked on the FIFO".to_string());
    assert_eq!(outcome, "[refused: nibux.md is not a file nibux reads]");
}

fn make_fifo(at: &Path) {
    use std::os::unix::ffi::OsStrExt;
    let name = std::ffi::CString::new(at.as_os_str().as_bytes()).unwrap();
    // SAFETY: `name` is a valid NUL-terminated path that outlives the call.
    assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);
}
