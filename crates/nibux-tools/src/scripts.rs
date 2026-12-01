//! Every script the tools give the sandbox, in the language of this system's shell: POSIX `sh` on Unix, Windows
//! PowerShell on Windows (the sandbox's driver runs it). One version per system, the same outputs: the callers read
//! them alike (a listing's `./path`, a search's `./path:line:text`, refusals on their own `find: ` / `grep: ` lines).

/// The exit code of a fresh write that found the file there (EEXIST's number): the writer says it, never a reading
/// of the shell's words (dash's "Directory nonexistent" once read as "exists").
pub(crate) const EXISTS: i32 = 17;

/// Printed by the shell tool's wrapper when the command ends, however it ends: where the shell stood.
pub(crate) const MARK: char = '\u{1f}';

/// The person's command line in the project, run from `$NIBUX_CWD`; the wrapper prints `MARK<dir>MARK` at the end.
#[cfg(unix)]
pub(crate) fn shell(command: &str) -> String {
    format!("trap 'printf \"\\n{MARK}%s{MARK}\" \"$PWD\"' EXIT\ncd -- \"$NIBUX_CWD\" || exit 97\n{command}\n")
}

/// Windows: the command's exit code is a program's own (`$LASTEXITCODE`), else 1 when PowerShell says it failed; the
/// directory is printed in a `finally`, which runs on `exit` too. Inside a `try` PowerShell stops the command at an
/// error that ends a statement (a refused redirection, a `throw`): the `catch` writes its words and fails the command.
/// Without it they were written after the directory, where the tool does not read, and the command ended with 0.
#[cfg(windows)]
pub(crate) fn shell(command: &str) -> String {
    format!("try {{ Set-Location -LiteralPath $env:NIBUX_CWD -ErrorAction Stop }} catch {{ exit 97 }}
$global:LASTEXITCODE = 0
$nibuxOk = $true
try {{
{command}
$nibuxOk = $?
}} catch {{
$nibuxOk = $false
[Console]::Error.WriteLine(($_ | Out-String).TrimEnd())
}} finally {{
[Console]::Out.Write(\"`n\" + [char]0x1f + (Get-Location).ProviderPath + [char]0x1f)
}}
if ($LASTEXITCODE) {{ exit $LASTEXITCODE }} elseif (-not $nibuxOk) {{ exit 1 }} else {{ exit 0 }}
")
}

/// The file `$NIBUX_EDIT_FILE`, its bytes as they are.
#[cfg(unix)]
pub(crate) const READ: &str = "cat -- \"$NIBUX_EDIT_FILE\"";
#[cfg(windows)]
pub(crate) const READ: &str = "trap { [Console]::Error.WriteLine($_.Exception.Message); exit 1 }
$b = [IO.File]::ReadAllBytes($env:NIBUX_EDIT_FILE)
$o = [Console]::OpenStandardOutput(); $o.Write($b, 0, $b.Length); $o.Flush()";

/// The standard input written to `$NIBUX_EDIT_FILE`, over what is there.
#[cfg(unix)]
pub(crate) const WRITE: &str = "cat > \"$NIBUX_EDIT_FILE\"";
#[cfg(windows)]
pub(crate) const WRITE: &str = "trap { [Console]::Error.WriteLine($_.Exception.Message); exit 1 }
$f = [IO.File]::Open($env:NIBUX_EDIT_FILE, [IO.FileMode]::Create, [IO.FileAccess]::Write)
[Console]::OpenStandardInput().CopyTo($f); $f.Close()";

/// The standard input written to `$NIBUX_EDIT_FILE`, only if there is no file there: exit `EXISTS` otherwise.
#[cfg(unix)]
pub(crate) fn create() -> String {
    format!("[ -e \"$NIBUX_EDIT_FILE\" ] && exit {EXISTS}; set -C; cat > \"$NIBUX_EDIT_FILE\"")
}
#[cfg(windows)]
pub(crate) fn create() -> String {
    format!("trap {{ [Console]::Error.WriteLine($_.Exception.Message); exit 1 }}
try {{ $f = [IO.File]::Open($env:NIBUX_EDIT_FILE, [IO.FileMode]::CreateNew, [IO.FileAccess]::Write) }}
catch [IO.IOException] {{ if (Test-Path -LiteralPath $env:NIBUX_EDIT_FILE) {{ exit {EXISTS} }}; throw }}
[Console]::OpenStandardInput().CopyTo($f); $f.Close()")
}

/// Every file of the project from its root (`$NIBUX_ROOT`), `./` before each; `.git` and `.nibux` at the root not
/// entered, links not followed.
#[cfg(unix)]
pub(crate) const LIST: &str = "cd -- \"$NIBUX_ROOT\" && find . \\( -path ./.git -o -path ./.nibux \\) -prune -o -type f -print";
#[cfg(windows)]
pub(crate) const LIST: &str = concat!(include_str!("scripts/walk.ps1"), "Walk $root $true");

/// Every line holding `$NIBUX_TEXT` as it is (case kept), `./path:line:text`, binary files passed over; exit 1 when
/// none.
#[cfg(unix)]
pub(crate) const GREP: &str = "cd -- \"$NIBUX_ROOT\" && grep -rnIF --exclude-dir=.git --exclude-dir=.nibux -e \"$NIBUX_TEXT\" .";
#[cfg(windows)]
pub(crate) const GREP: &str = concat!(include_str!("scripts/walk.ps1"), include_str!("scripts/grep.ps1"));
