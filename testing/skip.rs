//! A test that cannot run on this machine says so BY NAME, where a CI job can read it: cargo hides a passing test's
//! output, so a skip said only on standard error is a silent skip in CI. Included by path by each test support module
//! that has a skip (`#[path]`), one copy of the rule.
use std::path::Path;

/// `test` does not run here: `need` is missing (`bubblewrap`; `lan`: an address of this machine that is not loopback),
/// `why` says it in words.
/// - Said on standard error.
/// - Written as one file in the folder `NIBUX_TEST_SKIPS` names (a CI job sets it, then lists the folder): every test
///   the job did not run is named in its log.
/// - When `NIBUX_REQUIRE` (comma-separated) lists `need`, the test FAILS instead: the job says it provides that need,
///   so a missing one is a broken job, never a skip.
pub fn skipped(test: &str, need: &str, why: &str) {
    eprintln!("skipped {test}: {why}");
    if std::env::var("NIBUX_REQUIRE").is_ok_and(|list| list.split(',').any(|n| n.trim() == need)) {
        panic!("{test} needs {need} ({why}), which this job says it provides (NIBUX_REQUIRE)");
    }
    if let Ok(dir) = std::env::var("NIBUX_TEST_SKIPS") {
        let _ = std::fs::create_dir_all(&dir);
        let _ = std::fs::write(Path::new(&dir).join(format!("{test}.txt")), format!("{test}: needs {need}: {why}\n"));
    }
}
