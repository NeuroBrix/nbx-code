//! Review finding M-b and open point 4: what the trust walk and the loaders read of a `.nibux/` is bounded. A FIFO (or any
//! file that is not a regular one) is refused by name and never waited on; a file larger than the bound, or a walk that
//! would read more than the bound in all (a `.nibux/x -> ..` link over a large project), is refused by name.
//! On Windows the link is a junction (`testing/symlink.rs`); the FIFO test is named there as not run: Windows has no
//! FIFO in its file system.
#[path = "../../../testing/symlink.rs"]
mod links;
#[cfg(windows)]
#[path = "../../../testing/skip.rs"]
mod skip;
use links::symlink;
use nibux_trust::{read_inside, Inventory};
use std::fs;
use std::path::PathBuf;
#[cfg(unix)]
use std::sync::mpsc;
#[cfg(unix)]
use std::time::Duration;

fn project(name: &str) -> PathBuf {
    let p = std::env::temp_dir().join(format!("nibux-trust-bounded-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&p);
    fs::create_dir_all(p.join(".nibux")).unwrap();
    p.canonicalize().unwrap()
}

#[cfg(unix)]
fn fifo(at: &std::path::Path) {
    let made = std::process::Command::new("mkfifo").arg(at).status().unwrap();
    assert!(made.success());
}

/// `f()` on its own thread: its answer within 10 s, or the test fails (a red never hangs the suite).
#[cfg(unix)]
fn within<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    let (sent, got) = mpsc::channel();
    std::thread::spawn(move || { let _ = sent.send(f()); });
    got.recv_timeout(Duration::from_secs(10)).expect("answered within 10 s, nothing waited on")
}

#[cfg(unix)]
#[test]
fn a_fifo_in_the_nibux_folder_is_refused_by_name_and_never_waited_on() {
    let p = project("fifo");
    fifo(&p.join(".nibux/hooks.json"));
    let q = p.clone();
    let walked = within(move || Inventory::of(&q).map(|_| ()));
    assert!(walked.as_ref().is_err_and(|why| why.contains("hooks.json") && why.contains("not a regular file")), "{walked:?}");
    let q = p.clone();
    let read = within(move || read_inside(&q, &q.join(".nibux/hooks.json")).map(|_| ()));
    assert!(read.as_ref().is_err_and(|why| why.contains("hooks.json") && why.contains("not a regular file")), "{read:?}");
}

/// Windows: a named pipe lives in its own namespace (`\\.\pipe\`), never in a folder, so no entry of `.nibux/` can make an
/// open wait; what is not a regular file is still refused by its handle.
#[cfg(windows)]
#[test]
fn a_fifo_in_the_nibux_folder_is_refused_by_name_and_never_waited_on() {
    skip::skipped("a_fifo_in_the_nibux_folder_is_refused_by_name_and_never_waited_on", "fifo",
                  "Windows has no FIFO in its file system (a named pipe is never an entry of a folder)");
}

#[test]
fn a_file_larger_than_the_bound_is_refused_by_name() {
    let p = project("large");
    fs::write(p.join(".nibux/rules.json"), vec![b' '; 17 * 1024 * 1024]).unwrap();
    let walked = Inventory::of(&p).map(|_| ());
    assert!(walked.as_ref().is_err_and(|why| why.contains("rules.json") && why.contains("larger than")), "{walked:?}");
    let read = read_inside(&p, &p.join(".nibux/rules.json")).map(|_| ());
    assert!(read.as_ref().is_err_and(|why| why.contains("rules.json") && why.contains("larger than")), "{read:?}");
}

#[test]
fn a_link_to_a_project_larger_than_the_walks_bound_is_refused_by_name() {
    let p = project("whole");
    for i in 0..5 {
        fs::write(p.join(format!("big{i}.bin")), vec![b'x'; 13 * 1024 * 1024]).unwrap();
    }
    symlink("..", p.join(".nibux/all")).unwrap();
    let walked = Inventory::of(&p).map(|_| ());
    assert!(walked.as_ref().is_err_and(|why| why.contains(".nibux") && why.contains("more than") && why.contains("MiB")), "{walked:?}");
    let _ = fs::remove_dir_all(&p);
}

#[test]
fn a_link_to_a_project_with_more_entries_than_the_walks_bound_is_refused_by_name() {
    let p = project("many");
    fs::create_dir_all(p.join("src")).unwrap();
    for i in 0..4100 {
        fs::write(p.join(format!("src/f{i}")), "").unwrap();
    }
    symlink("..", p.join(".nibux/all")).unwrap();
    let walked = Inventory::of(&p).map(|_| ());
    assert!(walked.as_ref().is_err_and(|why| why.contains(".nibux") && why.contains("more than") && why.contains("entries")), "{walked:?}");
    let _ = fs::remove_dir_all(&p);
}
