//! The user's home, from the user database — never from `$HOME` (a program can set a variable; design page 10.2).
use std::path::PathBuf;
#[cfg(unix)]
use std::process::Command;

/// The variable a person's environment names the home with: `HOME` on Unix, `USERPROFILE` on Windows.
#[cfg(unix)]
const VARIABLE: &str = "HOME";
#[cfg(windows)]
const VARIABLE: &str = "USERPROFILE";
#[cfg(not(any(unix, windows)))]
const VARIABLE: &str = "HOME";

/// The home the user database states for the user running nibux; refused by name when `$HOME` disagrees with it.
pub(crate) fn from_user_database() -> Result<PathBuf, String> {
    let stated = database_home()?;
    if let Some(variable) = std::env::var_os(VARIABLE) {
        let variable = PathBuf::from(variable);
        let same = variable.canonicalize().ok() == stated.canonicalize().ok() && variable.exists();
        if !same {
            return Err(format!(
                "{VARIABLE} is {} and the user database says {}: nibux takes the home from the user database and does \
                 not start under a {VARIABLE} that disagrees with it", variable.display(), stated.display()));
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

/// Windows: the profile folder the system registered for the account (`GetUserProfileDirectoryW` on this process's own
/// token reads the registry's profile list), not a variable the person's environment sets.
#[cfg(windows)]
fn database_home() -> Result<PathBuf, String> {
    use std::os::windows::ffi::OsStringExt;
    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
    use windows_sys::Win32::Security::TOKEN_QUERY;
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
    use windows_sys::Win32::UI::Shell::GetUserProfileDirectoryW;
    let mut token: HANDLE = std::ptr::null_mut();
    // SAFETY: this process's pseudo-handle, and a valid pointer for the token
    if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) } == 0 {
        return Err(format!("the user database could not be read (this process's token: {})", std::io::Error::last_os_error()));
    }
    let mut buffer = vec![0u16; 512];
    let mut size = buffer.len() as u32;
    // SAFETY: the token opened above, and a buffer of `size` u16
    let mut found = unsafe { GetUserProfileDirectoryW(token, buffer.as_mut_ptr(), &mut size) };
    if found == 0 && size as usize > buffer.len() {
        buffer.resize(size as usize, 0);
        // SAFETY: the same token, the buffer grown to the size the first call asked for
        found = unsafe { GetUserProfileDirectoryW(token, buffer.as_mut_ptr(), &mut size) };
    }
    let error = std::io::Error::last_os_error();
    // SAFETY: the handle OpenProcessToken gave, closed once
    unsafe { CloseHandle(token) };
    if found == 0 {
        return Err(format!("the user database could not be read (the account's profile folder: {error})"));
    }
    let length = buffer.iter().position(|&c| c == 0).unwrap_or(buffer.len());
    Ok(PathBuf::from(std::ffi::OsString::from_wide(&buffer[..length])))
}

#[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
fn database_home() -> Result<PathBuf, String> {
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
