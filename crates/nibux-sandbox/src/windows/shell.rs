//! What the Windows driver says to the system, as text: the PowerShell line of a one-shot command, a program's
//! command line, where a program is on the child's PATH, the environment block. No system call here: every rule is
//! tested on any system.

/// Run before every one-shot command: a PowerShell file the driver writes in the command's private directory, which
/// the command line dot-sources first (so the command's own lines count from 2, and its text stays short). What it
/// does, and why, is said in the file.
pub(crate) const PROLOGUE: &str = include_str!("prologue.ps1");

/// The most characters `CreateProcessW` takes as one command line (32 767 with its end).
pub(crate) const LONGEST_LINE: usize = 32_766;

/// Windows PowerShell 5.1 by its full path under `system_root` (no PATH lookup), running the prologue at `prologue`
/// then `script`. The script is ONE argument of `-Command`, quoted as any argument is. Not `-EncodedCommand`: given
/// an encoded command and piped outputs, PowerShell 5.1 writes its error stream as XML (`#< CLIXML`), whatever
/// `-OutputFormat` says (seen on both Windows runners).
///
/// The command's exit code is the script's `exit`, or 1 when its last statement failed, or 0: a program's own exit
/// code reaches the caller only if the script ends with `exit $LASTEXITCODE`.
pub(crate) fn powershell(system_root: &str, prologue: &str, script: &str) -> Vec<String> {
    let exe = format!(r"{}\System32\WindowsPowerShell\v1.0\powershell.exe", system_root.trim_end_matches('\\'));
    let text = format!(". '{}'\n{script}", prologue.replace('\'', "''"));
    [exe.as_str(), "-NoLogo", "-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-Command", &text].iter().map(|s| s.to_string()).collect()
}

/// One argument as the C runtime of the program will split it back: quoted when it holds a space or a quote, a
/// quote written `\"`, and the backslashes before a quote (or before the closing one) doubled.
fn argument(word: &str) -> String {
    if !word.is_empty() && !word.contains([' ', '\t', '\n', '\u{b}', '"']) {
        return word.to_string();
    }
    let mut out = String::from('"');
    let mut backslashes = 0;
    for c in word.chars() {
        match c {
            '\\' => backslashes += 1,
            '"' => {
                out.extend(std::iter::repeat_n('\\', 2 * backslashes + 1));
                backslashes = 0;
            }
            _ => {
                out.extend(std::iter::repeat_n('\\', backslashes));
                backslashes = 0;
            }
        }
        if c != '\\' {
            out.push(c);
        }
    }
    out.extend(std::iter::repeat_n('\\', 2 * backslashes));
    out.push('"');
    out
}

/// The command line of `argv`, refused by name when Windows cannot take it.
pub(crate) fn command_line(argv: &[String]) -> Result<String, String> {
    let line = argv.iter().map(|a| argument(a)).collect::<Vec<_>>().join(" ");
    let units = line.encode_utf16().count();
    if units > LONGEST_LINE {
        return Err(format!("the command is too long for one Windows command line ({units} characters once written for \
                            {}, the most is {LONGEST_LINE}): give its text by a file or on its standard input", argv[0]));
    }
    if line.contains('\0') {
        return Err("the command holds a NUL character, which a Windows command line cannot carry".to_string());
    }
    Ok(line)
}

/// The value of the variable `name` in `env`, its name compared as Windows does (any case).
pub(crate) fn variable<'a>(env: &'a [(String, String)], name: &str) -> Option<&'a str> {
    env.iter().rev().find(|(n, _)| n.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str())
}

/// The variable that tells a command's prologue which names on its PATH are Microsoft Store app aliases
/// (`store_aliases`): `;`-separated, lower case, without `.exe`.
pub(crate) const STORE_ALIASES: &str = "NIBUX_STORE_ALIASES";

/// Whether `folder` is where Windows keeps a person's App Execution Aliases, `%LOCALAPPDATA%\Microsoft\WindowsApps`:
/// the `python.exe`, `python3.exe`, `winget.exe`... a Microsoft Store install places there are links to a program
/// under `C:\Program Files\WindowsApps`, a folder only its package may give, which no sandboxed command reads (the
/// alias folder itself lies under the profile, closed as well). Any case, a trailing `\` or none.
pub(crate) fn is_store_alias_folder(folder: &str) -> bool {
    let folder = folder.trim_matches('"').trim_end_matches(['\\', '/']).to_ascii_lowercase().replace('/', "\\");
    folder.ends_with("\\microsoft\\windowsapps")
}

/// The names (lower case, without `.exe`) of the Store app aliases in the alias folders on the PATH of `env`, as
/// `listed(folder)` gives a folder's file names, read OUTSIDE the container (inside it the folder cannot be listed).
pub(crate) fn store_aliases(env: &[(String, String)], listed: &dyn Fn(&str) -> Vec<String>) -> Vec<String> {
    let mut names: Vec<String> = variable(env, "PATH").unwrap_or("").split(';').filter(|f| is_store_alias_folder(f))
        .flat_map(|folder| listed(folder.trim_matches('"').trim_end_matches(['\\', '/'])))
        .filter_map(|file| file.to_ascii_lowercase().strip_suffix(".exe").map(str::to_string))
        .collect();
    names.sort();
    names.dedup();
    names
}

/// Why a Store app alias `path` does not start in the sandbox, and the way out.
pub(crate) fn store_alias_refusal(path: &str) -> String {
    format!("{path} is a Microsoft Store app alias: the program it leads to, under C:\\Program Files\\WindowsApps, is \
             given only to its own package, and a sandboxed command cannot start it. Install the program for all users \
             (Python from python.org: \"Install for all users\", in C:\\Program Files), or for yourself and open its \
             folder: --read %LOCALAPPDATA%\\Programs\\Python")
}

/// Where `program` is, as the CHILD would find it: a path is taken as given (a relative one from `cwd`), a bare name
/// is looked for in the folders of the child's own PATH - never in the project by default, where a command could
/// have planted a program of that name. A name without an extension tries the child's PATHEXT. A batch file is
/// refused by name: Windows runs it through `cmd.exe`, whose own quoting rules the arguments would have to survive.
pub(crate) fn resolved(program: &str, env: &[(String, String)], cwd: &str, is_file: &dyn Fn(&str) -> bool) -> Result<String, String> {
    let name = program.rsplit(['\\', '/']).next().unwrap_or(program);
    let has_extension = name.rfind('.').is_some_and(|dot| dot > 0 && dot + 1 < name.len());
    let extensions: Vec<String> = if has_extension {
        vec![String::new()]
    } else {
        variable(env, "PATHEXT").unwrap_or(".COM;.EXE;.BAT;.CMD").split(';').filter(|e| e.starts_with('.')).map(str::to_string).collect()
    };
    let rooted = program.starts_with(['\\', '/']) || program.as_bytes().get(1) == Some(&b':');
    let folders: Vec<String> = if rooted {
        vec![String::new()]
    } else if program.contains(['\\', '/']) {
        vec![format!("{}\\", cwd.trim_end_matches('\\'))]
    } else {
        variable(env, "PATH").unwrap_or("").split(';').map(|f| f.trim_matches('"')).filter(|f| !f.is_empty())
            .map(|f| format!("{}\\", f.trim_end_matches('\\'))).collect()
    };
    let found = folders.iter().flat_map(|folder| extensions.iter().map(move |e| format!("{folder}{program}{e}"))).find(|p| is_file(p));
    match found {
        None => Err(format!("{program}: no such program on the PATH given to it")),
        Some(path) if [".bat", ".cmd"].iter().any(|e| path.to_ascii_lowercase().ends_with(e)) => Err(format!(
            "{path} is a batch file: Windows runs it through cmd.exe, which nibux does not do for it; start it as \
             cmd.exe /d /c … or start the program it calls")),
        Some(path) if path.rsplit_once('\\').is_some_and(|(folder, _)| is_store_alias_folder(folder)) => Err(store_alias_refusal(&path)),
        Some(path) => Ok(path),
    }
}

/// The environment block of `CreateProcessW` (UTF-16): `NAME=value` then a NUL for each, sorted by name as Windows
/// compares them, and a last NUL. Two names that differ only by case are one variable: the last given is kept. The
/// variables Windows itself keeps under a name starting with `=` (each drive's current folder, `=C:`; cmd's `=::` and
/// `=ExitCode`), which a process started from a shell inherits, are left out: they are not the person's, and they name
/// folders outside the project.
pub(crate) fn environment_block(env: &[(String, String)]) -> Result<Vec<u16>, String> {
    let mut vars: Vec<(String, &str, &str)> = Vec::new();
    for (name, value) in env.iter().filter(|(name, _)| !name.starts_with('=')) {
        if name.is_empty() || name.contains(['=', '\0']) || value.contains('\0') {
            return Err(format!("the variable {name:?} cannot be given to a Windows program (an empty name, a '=' or a NUL)"));
        }
        let key = name.to_uppercase();
        vars.retain(|(k, _, _)| *k != key);
        vars.push((key, name, value));
    }
    vars.sort_by(|a, b| a.0.cmp(&b.0));
    let mut block: Vec<u16> = vars.iter().flat_map(|(_, name, value)| format!("{name}={value}\0").encode_utf16().collect::<Vec<_>>()).collect();
    if block.is_empty() {
        block.push(0);
    }
    block.push(0);
    Ok(block)
}

/// The temporary directory of a process in the container `container` whose `LOCALAPPDATA` is `local`. Windows itself
/// rewrites three variables of a process it creates in an AppContainer: `LOCALAPPDATA` becomes
/// `<LOCALAPPDATA>\Packages\<container>\AC`, and `TEMP` and `TMP` its `Temp` folder (and it refuses to create the
/// process when no `LOCALAPPDATA` is given). So the private directory is given as `LOCALAPPDATA`, and this folder,
/// made in it beforehand, is where the three names of the temporary directory point.
pub(crate) fn temporary(local: &str, container: &str) -> String {
    format!(r"{}\Packages\{container}\AC\Temp", local.trim_end_matches('\\'))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pairs(items: &[(&str, &str)]) -> Vec<(String, String)> {
        items.iter().map(|(n, v)| (n.to_string(), v.to_string())).collect()
    }

    #[test]
    fn a_command_is_powershell_by_its_full_path_its_script_one_argument_after_the_prologue() {
        let argv = powershell(r"C:\Windows\", r"C:\it's\prologue.ps1", "echo \"hi\"");
        assert_eq!(argv[..7], [r"C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe", "-NoLogo", "-NoProfile", "-NonInteractive",
                               "-ExecutionPolicy", "Bypass", "-Command"]);
        assert_eq!(argv[7], ". 'C:\\it''s\\prologue.ps1'\necho \"hi\"", "the prologue first, on a line of its own, its path quoted for PowerShell");
        assert_eq!(argv.len(), 8);
        assert!(command_line(&argv).unwrap().ends_with("-Command \". 'C:\\it''s\\prologue.ps1'\necho \\\"hi\\\"\""), "{}", command_line(&argv).unwrap());
    }

    #[test]
    fn the_prologue_gives_utf8_the_modules_and_the_project_as_a_drive() {
        for part in ["[Console]::OutputEncoding = [Text.UTF8Encoding]::new($false)", "$env:PSModulePath = \"$PSHOME\\Modules\"",
                     "Import-Module Microsoft.PowerShell.Management, Microsoft.PowerShell.Utility",
                     "New-PSDrive -Name Project -PSProvider FileSystem -Root ([Environment]::CurrentDirectory)", "Set-Location -LiteralPath 'Project:\\'",
                     "function global:Set-Location", "function global:Remove-Item", "function global:Rename-Item", "function global:Move-Item"] {
            assert!(PROLOGUE.contains(part), "the prologue no longer has `{part}`");
        }
        assert!(PROLOGUE.is_ascii(), "read the same whatever the code page PowerShell takes a file without a mark to be in");
    }

    #[test]
    fn an_argument_is_quoted_as_the_c_runtime_splits_it_back() {
        let line = |words: &[&str]| command_line(&words.iter().map(|w| w.to_string()).collect::<Vec<_>>()).unwrap();
        assert_eq!(line(&["a.exe", "plain", r"C:\dir\file"]), r"a.exe plain C:\dir\file");
        assert_eq!(line(&["a.exe", "two words", ""]), r#"a.exe "two words" """#);
        assert_eq!(line(&["a.exe", r#"say "hi""#]), r#"a.exe "say \"hi\"""#);
        assert_eq!(line(&["a.exe", r"C:\my dir\"]), r#"a.exe "C:\my dir\\""#, "a last backslash must not escape the closing quote");
        assert_eq!(line(&["a.exe", r#"a\\"b"#]), r#"a.exe "a\\\\\"b""#);
        assert_eq!(line(&["a.exe", r"a\\b c"]), r#"a.exe "a\\b c""#, "backslashes not before a quote stay as they are");
    }

    #[test]
    fn a_line_too_long_for_windows_is_refused_by_name() {
        let said = command_line(&["p.exe".to_string(), "x".repeat(LONGEST_LINE)]).unwrap_err();
        assert!(said.contains("too long") && said.contains("32766"), "{said}");
    }

    #[test]
    fn a_program_is_found_on_the_childs_path_never_in_the_project_and_a_batch_file_is_refused() {
        let files = [r"C:\tools\node.exe", r"C:\tools\npx.cmd", r"C:\proj\bin\tool.exe", r"C:\proj\git.exe", r"D:\abs\x.exe"];
        let is_file = |p: &str| files.iter().any(|f| f.eq_ignore_ascii_case(p));      // as the file system there: any case
        let env = pairs(&[("Path", r"C:\empty;C:\tools\"), ("PATHEXT", ".COM;.EXE;.CMD")]);
        assert_eq!(resolved("node", &env, r"C:\proj", &is_file).unwrap(), r"C:\tools\node.EXE", "the ending as PATHEXT writes it");
        assert_eq!(resolved("node.exe", &env, r"C:\proj", &is_file).unwrap(), r"C:\tools\node.exe");
        assert_eq!(resolved(r"bin\tool", &env, r"C:\proj", &is_file).unwrap(), r"C:\proj\bin\tool.EXE", "a relative path, from the project");
        assert_eq!(resolved(r"D:\abs\x.exe", &env, r"C:\proj", &is_file).unwrap(), r"D:\abs\x.exe");
        assert!(resolved("git", &env, r"C:\proj", &is_file).unwrap_err().contains("no such program"), "the project is not on the PATH");
        assert!(resolved("npx", &env, r"C:\proj", &is_file).unwrap_err().contains("batch file"));
        assert!(resolved("node", &pairs(&[]), r"C:\proj", &is_file).is_err(), "no PATH given: nothing is found");
    }

    #[test]
    fn the_environment_block_is_sorted_and_one_name_whatever_its_case_is_one_variable() {
        let block = environment_block(&pairs(&[("b", "2"), ("Path", "old"), ("A", "1"), ("PATH", "new")])).unwrap();
        assert_eq!(String::from_utf16(&block).unwrap(), "A=1\0b=2\0PATH=new\0\0");
        assert_eq!(environment_block(&[]).unwrap(), [0, 0]);
        assert!(environment_block(&pairs(&[("A=B", "x")])).is_err() && environment_block(&pairs(&[("A", "x\0y")])).is_err());
    }

    /// A process started from a Windows shell holds hidden variables whose name starts with `=`: each drive's current
    /// folder (`=C:`), cmd's `=::` and `=ExitCode`. They are Windows' own, not the person's, and name folders outside
    /// the project: the child is given none of them, and starts.
    #[test]
    fn the_hidden_variables_of_a_windows_shell_are_left_out_and_the_child_starts() {
        let block = environment_block(&pairs(&[("=C:", r"C:\Users\me"), ("=::", r"::\"), ("=ExitCode", "00000000"), ("A", "1")])).unwrap();
        assert_eq!(String::from_utf16(&block).unwrap(), "A=1\0\0");
        assert!(environment_block(&pairs(&[("A=B", "x")])).is_err(), "a name with = inside it is still refused");
    }

    #[test]
    fn a_store_alias_folder_is_known_in_any_case_and_its_aliases_are_named_from_the_path() {
        for folder in [r"C:\Users\me\AppData\Local\Microsoft\WindowsApps", r"c:\users\me\appdata\local\microsoft\windowsapps\",
                       r#""C:\Users\me\AppData\Local\Microsoft\WindowsApps""#, "C:/Users/me/AppData/Local/Microsoft/WindowsApps"] {
            assert!(is_store_alias_folder(folder), "{folder}");
        }
        for folder in [r"C:\Program Files\WindowsApps", r"C:\Users\me\Microsoft\WindowsAppsX", r"C:\Python312", ""] {
            assert!(!is_store_alias_folder(folder), "{folder}");
        }
        let store = r"C:\Users\me\AppData\Local\Microsoft\WindowsApps";
        let listed = |folder: &str| if folder == store {
            vec!["python.exe".to_string(), "Python3.EXE".to_string(), "winget.exe".to_string(), "Backup".to_string()]
        } else {
            vec!["node.exe".to_string()]
        };
        let env = pairs(&[("Path", &format!(r"C:\tools;{store}\;C:\more;{store}"))]);
        assert_eq!(store_aliases(&env, &listed), ["python", "python3", "winget"], "lower case, no .exe, once each, files only");
        assert!(store_aliases(&pairs(&[("Path", r"C:\tools")]), &listed).is_empty(), "no alias folder on the PATH: none");
    }

    #[test]
    fn a_program_found_as_a_store_alias_is_refused_by_name_with_the_way_out() {
        let store = r"C:\Users\me\AppData\Local\Microsoft\WindowsApps";
        let files = [format!(r"{store}\python.exe"), r"C:\Python312\python.exe".to_string()];
        let is_file = |p: &str| files.iter().any(|f| f.eq_ignore_ascii_case(p));
        let said = resolved("python", &pairs(&[("Path", store), ("PATHEXT", ".EXE")]), r"C:\proj", &is_file).unwrap_err();
        assert!(said.contains("Microsoft Store app alias") && said.contains("--read") && said.contains(r"WindowsApps\python.EXE"), "{said}");
        let ahead = pairs(&[("Path", &format!(r"C:\Python312;{store}")), ("PATHEXT", ".EXE")]);
        assert_eq!(resolved("python", &ahead, r"C:\proj", &is_file).unwrap(), r"C:\Python312\python.EXE", "a real program ahead of the alias runs");
    }

    #[test]
    fn the_temporary_directory_is_where_windows_puts_a_containers() {
        assert_eq!(temporary(r"C:\s\", "nibux.project.0123"), r"C:\s\Packages\nibux.project.0123\AC\Temp");
    }

}
