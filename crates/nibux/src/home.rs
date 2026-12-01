//! The user's home, from the user database — never from `$HOME` (a program can set a variable; design page 10.2).
use std::path::PathBuf;
use std::process::Command;

/// The home the user database states for the user running nibux; refused by name when `$HOME` disagrees with it.
pub(crate) fn from_user_database() -> Result<PathBuf, String> {
    let stated = database_home()?;
    if let Some(variable) = std::env::var_os("HOME") {
        let variable = PathBuf::from(variable);
        let same = variable.canonicalize().ok() == stated.canonicalize().ok() && variable.exists();
        if !same {
            return Err(format!(
                "HOME is {} and the user database says {}: nibux takes the home from the user database and does not \
                 start under a HOME that disagrees with it", variable.display(), stated.display()));
        }
    }
    Ok(stated)
}

/// macOS: `id -P` prints the user's database entry, the home its ninth field.
#[cfg(target_os = "macos")]
fn database_home() -> Result<PathBuf, String> {
    let out = Command::new("/usr/bin/id").arg("-P").env_clear().output().map_err(|e| format!("the user database could not be read: {e}"))?;
    let entry = String::from_utf8_lossy(&out.stdout);
    entry.trim().split(':').nth(8).filter(|home| home.starts_with('/')).map(PathBuf::from)
        .ok_or_else(|| format!("the user database's entry has no home: {:?}", entry.trim()))
}

/// Linux: `id -u` gives the uid, `getent passwd <uid>` its database entry, the home its sixth field (design page §20).
#[cfg(target_os = "linux")]
fn database_home() -> Result<PathBuf, String> {
    let uid = Command::new("/usr/bin/id").arg("-u").env_clear().output().map_err(|e| format!("the user id could not be read: {e}"))?;
    let uid = String::from_utf8_lossy(&uid.stdout).trim().to_string();
    let getent = ["/usr/bin/getent", "/bin/getent"].into_iter().find(|p| std::path::Path::new(p).exists())
        .ok_or("getent is not installed: nibux reads the home from the user database and cannot here")?;
    let out = Command::new(getent).args(["passwd", &uid]).env_clear().output().map_err(|e| format!("the user database could not be read: {e}"))?;
    home_of_passwd_entry(&String::from_utf8_lossy(&out.stdout))
}

/// The home of a `passwd` entry (`name:x:uid:gid:gecos:home:shell`): its sixth field, an absolute path.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub(crate) fn home_of_passwd_entry(entry: &str) -> Result<PathBuf, String> {
    entry.trim().split(':').nth(5).filter(|home| home.starts_with('/')).map(PathBuf::from)
        .ok_or_else(|| format!("the user database's entry has no home: {:?}", entry.trim()))
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
fn database_home() -> Result<PathBuf, String> {
    let _ = Command::new("true");
    Err(format!("this build reads the user database on macOS and Linux only (running on {})", std::env::consts::OS))
}

#[cfg(test)]
mod tests {
    use super::home_of_passwd_entry;
    use std::path::PathBuf;

    /// Every system nibux is built for reads the person's home from the system's own record of the account.
    #[test]
    fn the_home_is_read_from_the_system_on_every_system() {
        let home = super::from_user_database().unwrap();
        assert!(home.is_absolute() && home.is_dir(), "{}", home.display());
    }

    #[test]
    fn the_home_is_the_sixth_field_of_a_passwd_entry() {
        assert_eq!(home_of_passwd_entry("ana:x:1000:1000:Ana,,,:/home/ana:/bin/bash\n").unwrap(), PathBuf::from("/home/ana"));
        assert!(home_of_passwd_entry("ana:x:1000:1000:Ana:relative:/bin/sh").is_err(), "not an absolute path");
        assert!(home_of_passwd_entry("").is_err(), "no entry: refused by name");
    }
}
