//! The words of a call that was refused, in one place: who refuses writes them (the loop for the permissions, a tool for
//! the read-only level) and who counts refusals reads them back from the journal.

/// Why a write is refused at the read-only level (the sandbox refuses it, not the permissions).
pub const READ_ONLY: &str = "this session is at the read-only level: nothing in the project may be written";

/// What follows the output of a command the read-only level stopped.
pub const READ_ONLY_NOTE: &str = "\n[refused: this session is at the read-only level, nothing in the project may be written]";

/// What the model reads for a call that was refused.
pub fn refusal(tool: &str, why: &str) -> String {
    format!("{tool}: refused ({why}); nothing was run")
}

/// Whether a call's error result says that it was refused.
pub fn is_refusal(tool: &str, output: &str) -> bool {
    output.strip_prefix(tool).is_some_and(|rest| rest.starts_with(": refused (")) || output.ends_with(READ_ONLY_NOTE)
}

/// Whether a failed command's output is the operating system refusing it, on the last line said. One met on the way
/// is not its end: tests that fail for their own reason also say that their cache could not be written. (PowerShell says its error's
/// id on its last lines, wrapped).
pub fn sandbox_denied(output: &str) -> bool {
    let lines: Vec<&str> = output.lines().filter(|l| !l.trim().is_empty()).collect();
    let last = lines.last().copied().unwrap_or("");
    let powershells = lines[lines.len().saturating_sub(4)..].concat();
    ["Read-only file system", "Permission denied", "Operation not permitted", "Access is denied", "is denied."]
        .iter()
        .any(|words| last.contains(words))
        || powershells.contains("UnauthorizedAccess")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_refusal_is_read_back_and_an_ordinary_error_is_not_one() {
        assert!(is_refusal("edit", &refusal("edit", READ_ONLY)));
        assert!(is_refusal("shell", &format!("sh: cannot create a{READ_ONLY_NOTE}")));
        assert!(!is_refusal("shell", "ssh: connect to host h: Connection refused (111)"));
        assert!(!is_refusal("edit", "edit: no such file"));
    }

    #[test]
    fn a_denial_met_on_the_way_is_not_the_commands_end() {
        assert!(sandbox_denied("sh: 1: cannot create a: Permission denied\n"));
        assert!(sandbox_denied("OSError: [Errno 30] Read-only file system: 'a'\n"));
        assert!(!sandbox_denied("warning: could not create cache path: [Errno 30] Read-only file system\n1 failed, 1 warning\n"));
        assert!(sandbox_denied("Set-Content : Access to the path 'C:\\p\\a' is denied.\n    + CategoryInfo : PermissionDenied\n    \
                                + FullyQualifiedErrorId : GetContentWriterUnauthorizedAcc\nessError,Microsoft\n\n"));
        assert!(!sandbox_denied("grep: /root: Permission denied\n/etc/hosts:localhost\n"));
    }
}
