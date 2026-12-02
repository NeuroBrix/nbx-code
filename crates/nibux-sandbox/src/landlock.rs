//! The Linux enforcer (design page §20): Landlock for files, seccomp for the network, no root and no helper. The
//! ruleset is built here in the parent (paths opened here); the child, between fork and exec, sets no_new_privs,
//! restricts itself with the ruleset and loads the seccomp program, then runs `/bin/sh -c`. Syscall numbers and
//! flags are the kernel's (include/uapi/linux/landlock.h; landlock_* are 444-446 on x86_64 and aarch64 alike).
use crate::plan::{allowed, Grant};
use crate::seccomp::{program, this_arch, Filter};
use crate::process::Hook;
use crate::{bwrap, Network, Policy};
use std::io;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::raw::{c_int, c_long, c_ulong};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

extern "C" {
    fn syscall(number: c_long, ...) -> c_long;
    fn prctl(option: c_int, arg2: c_ulong, arg3: c_ulong, arg4: c_ulong, arg5: c_ulong) -> c_int;
}

const CREATE_RULESET: c_long = 444;
const ADD_RULE: c_long = 445;
const RESTRICT_SELF: c_long = 446;
const CREATE_RULESET_VERSION: u32 = 1;
const RULE_PATH_BENEATH: c_int = 1;
const PR_SET_NO_NEW_PRIVS: c_int = 38;
const PR_SET_SECCOMP: c_int = 22;
const SECCOMP_MODE_FILTER: c_ulong = 2;
const O_PATH: i32 = 0o10_000_000;

const READ_FILE: u64 = 1 << 2;
const READ_DIR: u64 = 1 << 3;
const WRITE_FILE: u64 = 1 << 1;
/// remove dir/file, make char/dir/reg/sock/fifo/block/sym (bits 4-12): ABI 1.
const WRITE_TREE_ABI1: u64 = 0b1_1111_1111 << 4;
const REFER: u64 = 1 << 13;
const TRUNCATE: u64 = 1 << 14;
/// The rights a rule on a FILE (not a directory) may carry.
const FILE_RIGHTS: u64 = READ_FILE | WRITE_FILE | TRUNCATE;

#[repr(C)]
struct RulesetAttr {
    handled_access_fs: u64,
}

#[repr(C, packed)]
struct PathBeneath {
    allowed_access: u64,
    parent_fd: i32,
}

#[repr(C)]
struct SockFprog {
    len: u16,
    filter: *const Filter,
}

/// The Landlock ABI of this kernel; 0 when Landlock is absent or disabled.
pub(crate) fn abi() -> u32 {
    let v = unsafe { syscall(CREATE_RULESET, std::ptr::null::<RulesetAttr>(), 0usize, CREATE_RULESET_VERSION) };
    u32::try_from(v).unwrap_or(0)
}

fn write_rights(abi: u32) -> u64 {
    WRITE_FILE | WRITE_TREE_ABI1 | if abi >= 2 { REFER } else { 0 } | if abi >= 3 { TRUNCATE } else { 0 }
}

/// What each path is granted: reads everywhere but the secrets (and the home when the network is open), writes in
/// the scratch directory (this enforcer runs the read-only level only).
pub(crate) fn grants(policy: &Policy, scratch: &Path, abi: u32) -> Vec<(PathBuf, u64)> {
    let found = bwrap::gather(policy);
    let secrets: Vec<PathBuf> = found.home_secrets.iter().map(|(p, _)| p.clone()).chain(found.secret_files.iter().cloned()).collect();
    let mut no_read: Vec<PathBuf> = found.personal.iter().map(|(p, _)| p.clone()).chain(secrets.iter().cloned()).collect();
    if policy.network.reaches_out() {
        no_read.push(policy.home.clone());
    }
    let read = |g: Grant| if g == Grant::Tree { READ_FILE | READ_DIR } else { READ_DIR };
    let mut out: Vec<(PathBuf, u64)> = allowed(Path::new("/"), &no_read).into_iter().map(|(p, g)| (p, read(g))).collect();
    for folder in policy.reopened() {                       // the project and the opened folders, wherever they lie
        out.extend(allowed(&folder, &secrets).into_iter().map(|(p, g)| (p, read(g))));      // never a secret
    }
    out.push((scratch.to_path_buf(), READ_FILE | READ_DIR | write_rights(abi)));
    // Writes in the project are not granted here: Landlock cannot keep .git read-only inside a writable project,
    // so the project level runs under bubblewrap only (lib.rs refuses it here by name).
    out.extend(["/dev/null", "/dev/tty"].map(|d| (PathBuf::from(d), WRITE_FILE)));
    out
}

/// The ruleset, built in the parent from the grants; a path that cannot be opened is skipped (it does not exist).
fn ruleset(grants: &[(PathBuf, u64)], abi: u32) -> io::Result<OwnedFd> {
    let attr = RulesetAttr { handled_access_fs: READ_FILE | READ_DIR | write_rights(abi) };
    let fd = unsafe { syscall(CREATE_RULESET, &attr as *const RulesetAttr, std::mem::size_of::<RulesetAttr>(), 0u32) };
    if fd < 0 {
        return Err(io::Error::last_os_error());
    }
    let ruleset = unsafe { OwnedFd::from_raw_fd(fd as c_int) };
    for (path, rights) in grants {
        let Ok(file) = std::fs::OpenOptions::new().read(true).custom_flags(O_PATH).open(path) else { continue };
        let is_dir = file.metadata().map(|m| m.is_dir()).unwrap_or(false);
        let rights = if is_dir { *rights } else { *rights & FILE_RIGHTS };
        if rights == 0 {
            continue;
        }
        let rule = PathBeneath { allowed_access: rights, parent_fd: file.as_raw_fd() };
        let done = unsafe { syscall(ADD_RULE, ruleset.as_raw_fd(), RULE_PATH_BENEATH, &rule as *const PathBeneath, 0u32) };
        if done < 0 {
            return Err(io::Error::last_os_error());
        }
    }
    Ok(ruleset)
}


/// The argument list and the hook that confine `command` by `policy` on this kernel (ABI >= 1).
pub(crate) fn confine(command: &str, policy: &Policy, scratch: &Path, abi: u32) -> io::Result<(Vec<String>, Hook)> {
    let ruleset = ruleset(&grants(policy, scratch, abi), abi)?;
    let filters = match (policy.network, this_arch()) {
        (Network::Open | Network::Proxy, _) => Vec::new(),   // Proxy never reaches here: lib.rs refuses it
        (Network::Isolated, Some(arch)) => program(arch),
        (Network::Isolated, None) => return Err(io::Error::other("no network filter for this architecture: the command is not run")),
    };
    let hook: Hook = Box::new(move || {
        if unsafe { prctl(PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) } != 0 {
            return Err(io::Error::last_os_error());
        }
        if unsafe { syscall(RESTRICT_SELF, ruleset.as_raw_fd(), 0u32) } < 0 {
            return Err(io::Error::last_os_error());
        }
        if !filters.is_empty() {
            let prog = SockFprog { len: filters.len() as u16, filter: filters.as_ptr() };
            if unsafe { prctl(PR_SET_SECCOMP, SECCOMP_MODE_FILTER, &prog as *const SockFprog as c_ulong, 0, 0) } != 0 {
                return Err(io::Error::last_os_error());
            }
        }
        Ok(())
    });
    Ok((vec!["/bin/sh".to_string(), "-c".to_string(), command.to_string()], hook))
}

#[cfg(test)]
mod tests {
    //! The Landlock path itself (taken only where bubblewrap is missing, so the escape tests do not reach it on a
    //! machine that has bubblewrap): the person's folders, the project inside one, an opened folder, the secrets.
    use super::*;
    use crate::{process, Level};
    use std::fs;
    use std::time::Duration;

    fn read(policy: &Policy, scratch: &Path, file: &Path) -> bool {
        let (argv, hook) = confine(&format!("cat '{}'", file.display()), policy, scratch, abi()).expect("a ruleset");
        let env = [("PATH".to_string(), "/usr/bin:/bin".to_string())];
        let (code, _, _) = process::run(&argv, b"", &policy.project, &env, Duration::from_secs(20), Some(hook)).expect("run");
        code == 0
    }

    #[test]
    fn landlock_hides_the_persons_folders_keeps_the_project_and_an_opened_folder_never_shows_a_secret() {
        if abi() == 0 {
            eprintln!("no Landlock on this kernel: nothing to prove here");
            return;
        }
        let root = std::env::temp_dir().join(format!("nibux-landlock-{}", std::process::id()));
        let home = root.join("home");
        let project = home.join("Documents/work");
        let scratch = root.join("scratch");
        for d in [home.join("Downloads"), home.join(".ssh"), project.clone(), scratch.clone()] {
            fs::create_dir_all(d).unwrap();
        }
        let (planted, beside, notes, key) = (home.join("Downloads/planted.txt"), home.join("Documents/private.txt"),
                                             project.join("notes.txt"), home.join(".ssh/id_test"));
        for f in [&planted, &beside, &notes, &key] {
            fs::write(f, "x\n").unwrap();
        }
        let policy = Policy::new(&project, &home, Level::ReadOnly, Network::Isolated);
        assert!(read(&policy, &scratch, &notes), "the project inside Documents must be readable");
        assert!(!read(&policy, &scratch, &planted), "a personal folder was read under Landlock");
        assert!(!read(&policy, &scratch, &beside), "a file beside the project in Documents was read");
        let opened = policy.clone().with_opened(std::slice::from_ref(&home));
        assert!(read(&opened, &scratch, &planted), "an opened folder must be readable");
        assert!(!read(&opened, &scratch, &key), "an opened folder showed a secret");
        let _ = fs::remove_dir_all(&root);
    }

    /// The hole of a linked `.git` (a write through the link's target, or through a hard link of `.git/config`) is
    /// not Landlock's: it runs the read-only level only, where the project is not writable under any name.
    #[test]
    fn landlock_writes_nothing_through_a_linked_git_nor_a_hard_link_of_its_config() {
        if abi() == 0 {
            eprintln!("no Landlock on this kernel: nothing to prove here");
            return;
        }
        let root = std::env::temp_dir().join(format!("nibux-landlock-linked-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let (home, project, scratch) = (root.join("home"), root.join("home/work"), root.join("scratch"));
        for d in [project.join("real-git/hooks"), scratch.clone()] {
            fs::create_dir_all(d).unwrap();
        }
        std::os::unix::fs::symlink(project.join("real-git"), project.join(".git")).unwrap();
        fs::write(project.join("real-git/config"), "kept\n").unwrap();
        fs::hard_link(project.join("real-git/config"), project.join("cfg")).unwrap();
        let policy = Policy::new(&project, &home, Level::ReadOnly, Network::Isolated);
        let line = "echo planted > .git/hooks/pre-commit; echo planted > real-git/hooks/pre-commit; echo changed > cfg";
        let (argv, hook) = confine(line, &policy, &scratch, abi()).expect("a ruleset");
        let env = [("PATH".to_string(), "/usr/bin:/bin".to_string())];
        process::run(&argv, b"", &policy.project, &env, Duration::from_secs(20), Some(hook)).expect("run");
        assert!(!project.join("real-git/hooks/pre-commit").exists(), "a hook was written under Landlock");
        assert_eq!(fs::read_to_string(project.join("real-git/config")).unwrap(), "kept\n", "the config was changed under Landlock");
        let _ = fs::remove_dir_all(&root);
    }
}
