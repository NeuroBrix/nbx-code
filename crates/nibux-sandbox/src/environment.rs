//! The child's environment: the parent's, less the secrets, with the private temporary directory.
use crate::Policy;
use std::path::Path;

/// The variables every common tool reads for its proxy (design page §22).
const PROXY_VARS: [&str; 6] = ["HTTP_PROXY", "HTTPS_PROXY", "ALL_PROXY", "http_proxy", "https_proxy", "all_proxy"];

/// Variables as (name, value).
pub(crate) type Pairs = Vec<(String, String)>;

/// (the child's environment, the variables stripped from it).
pub(crate) fn for_child(parent: &[(String, String)], policy: &Policy, scratch: &Path) -> (Pairs, Pairs) {
    let (stripped, mut kept): (Vec<_>, Vec<_>) = parent.iter().cloned().partition(|(name, _)| policy.strips(name));
    kept.retain(|(name, _)| name != "TMPDIR");
    kept.push(("TMPDIR".to_string(), scratch.display().to_string()));
    #[cfg(windows)]
    let kept = with_system(kept, &crate::named::windows_named(scratch).display().to_string(),
                           &crate::windows::container_name(&policy.project, policy.level), &|name| std::env::var(name).ok());
    #[cfg(windows)]
    let mut kept = with_store_aliases(kept, &|folder| {
        std::fs::read_dir(folder).map(|entries| entries.filter_map(Result::ok).map(|e| e.file_name().to_string_lossy().into_owned()).collect())
            .unwrap_or_default()
    });
    // The person's own proxy settings never reach a command (they may carry credentials, and they name a way out the
    // sandbox does not grant): with the network isolated there is no way out; with the proxy, only nibux's local one.
    kept.retain(|(name, _)| !PROXY_VARS.contains(&name.as_str()) && name != "NO_PROXY" && name != "no_proxy");
    if let Some(place) = &policy.proxy {
        let url = format!("http://127.0.0.1:{}", place.port);
        kept.extend(PROXY_VARS.iter().map(|v| (v.to_string(), url.clone())));
    }
    (kept, stripped)
}

/// Windows: `kept` with the Store app aliases on its PATH named in `STORE_ALIASES` (`windows::shell::store_aliases`,
/// the alias folders listed by `listed` here, outside the container, which cannot list them), for the prologue to say
/// why such a name does not start and the way out. No alias on the PATH: the variable is not given; a value the
/// parent had is never passed on.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn with_store_aliases(mut kept: Pairs, listed: &dyn Fn(&str) -> Vec<String>) -> Pairs {
    use crate::windows::shell::{store_aliases, STORE_ALIASES};
    kept.retain(|(name, _)| !name.eq_ignore_ascii_case(STORE_ALIASES));
    let names = store_aliases(&kept, listed);
    if !names.is_empty() {
        kept.push((STORE_ALIASES.to_string(), names.join(";")));
    }
    kept
}

/// What a Windows program cannot start without, taken from nibux's own environment when the caller gave none:
/// - `SystemRoot`, `windir`: where Windows is - the loader, the .NET runtime PowerShell runs on and the sockets
///   library find their own files by them;
/// - `SystemDrive`: the drive `SystemRoot` is on, read by the same;
/// - `ComSpec`: the command interpreter a program asks for when it runs a batch file;
/// - `PATHEXT`: the endings PowerShell (and `cmd`) try for a program named without one.
///
/// They name places of the system, the same for every person of the machine: no secret is in them.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) const SYSTEM_VARS: [&str; 5] = ["SystemRoot", "windir", "SystemDrive", "ComSpec", "PATHEXT"];

/// Windows: `kept` as a process in the container `container` needs it.
/// - `LOCALAPPDATA` is the private directory `scratch`: Windows creates no process in an AppContainer without that
///   variable, and rewrites it, with `TEMP` and `TMP`, to folders under the value given (`shell::temporary`). The
///   person's own value never reaches the command: what it writes there is removed with the private directory.
/// - The temporary directory has its three names (`TEMP`, `TMP`, and `TMPDIR` as elsewhere), all that folder.
/// - The system's variables (`SYSTEM_VARS`) the caller did not give are added, as `own` has them.
///
/// Names are compared in any case, as Windows does.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn with_system(mut kept: Pairs, scratch: &str, container: &str, own: &dyn Fn(&str) -> Option<String>) -> Pairs {
    const TEMPORARY: [&str; 3] = ["TMPDIR", "TEMP", "TMP"];
    kept.retain(|(name, _)| !TEMPORARY.iter().any(|t| name.eq_ignore_ascii_case(t)) && !name.eq_ignore_ascii_case("LOCALAPPDATA"));
    let temporary = crate::windows::shell::temporary(scratch, container);
    kept.extend(TEMPORARY.iter().map(|t| (t.to_string(), temporary.clone())));
    kept.push(("LOCALAPPDATA".to_string(), scratch.to_string()));
    for name in SYSTEM_VARS {
        if !kept.iter().any(|(given, _)| given.eq_ignore_ascii_case(name)) {
            kept.extend(own(name).map(|value| (name.to_string(), value)));
        }
    }
    kept
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn on_windows_the_temporary_directory_has_its_three_names_and_the_systems_variables_are_added_when_missing() {
        let given = vec![("Path".to_string(), "p".to_string()), ("Temp".to_string(), "theirs".to_string()),
                         ("LocalAppData".to_string(), "theirs".to_string()), ("SYSTEMROOT".to_string(), "given".to_string())];
        let own = |name: &str| match name {
            "SystemRoot" => Some("ours".to_string()),
            "windir" => Some(r"C:\Windows".to_string()),
            _ => None,
        };
        let got = with_system(given, r"C:\scratch", "nibux.project.0123", &own);
        let value = |name: &str| got.iter().filter(|(n, _)| n.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str()).collect::<Vec<_>>();
        let temporary = r"C:\scratch\Packages\nibux.project.0123\AC\Temp";
        assert_eq!((value("TEMP"), value("TMP"), value("TMPDIR")), (vec![temporary], vec![temporary], vec![temporary]));
        assert_eq!(value("LOCALAPPDATA"), [r"C:\scratch"], "the private directory, never the person's own");
        assert_eq!(value("SystemRoot"), ["given"], "what the caller gave is kept, whatever its case");
        assert_eq!(value("windir"), [r"C:\Windows"], "a missing one comes from nibux's own environment");
        assert!(value("ComSpec").is_empty() && value("Path") == ["p"], "nothing is invented: {got:?}");
    }

    #[test]
    fn on_windows_the_store_aliases_on_the_path_are_named_for_the_prologue_and_a_parents_value_is_never_passed_on() {
        let store = r"C:\Users\me\AppData\Local\Microsoft\WindowsApps";
        let listed = |folder: &str| if folder == store { vec!["python.exe".to_string(), "py.exe".to_string()] } else { vec![] };
        let value = |got: &Pairs| got.iter().filter(|(n, _)| n == "NIBUX_STORE_ALIASES").map(|(_, v)| v.clone()).collect::<Vec<_>>();
        let given = vec![("Path".to_string(), format!(r"C:\tools;{store}")), ("nibux_store_aliases".to_string(), "planted".to_string())];
        let got = with_store_aliases(given, &listed);
        assert_eq!(value(&got), ["py;python"]);
        assert!(!got.iter().any(|(n, _)| n == "nibux_store_aliases"), "the parent's value is dropped: {got:?}");
        let none = with_store_aliases(vec![("Path".to_string(), r"C:\tools".to_string()), ("NIBUX_STORE_ALIASES".to_string(), "x".to_string())], &listed);
        assert!(value(&none).is_empty(), "no alias folder on the PATH: no variable: {none:?}");
    }
}
