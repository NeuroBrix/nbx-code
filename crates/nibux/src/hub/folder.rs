//! Where `nibux models get` writes a model's file. The person's folder when they name one (`--download-folder`, the
//! setting `download_folder`, theirs only); else the engine's store, the folder where `neurobrix import` keeps the
//! containers it downloads itself: `neurobrix list` then shows the file and `neurobrix clean --store` frees it, and
//! `neurobrix import --container` installs it from there without a copy - one copy of a file of many gigabytes, in the
//! place the engine already looks after, never in a project.
//!
//! The store is found in the order the engine documents (its `core/paths.py`): `NEUROBRIX_STORE`; else
//! `NEUROBRIX_HOME`'s `store`; else `~/.neurobrix/config/paths.json`'s `store`, else its `home`'s `store`; else
//! `~/.neurobrix/store`. A folder named or configured that does not exist is refused by name and never created (a mount
//! that is not mounted must not fill the local disk); the store inside a home, and the default, are created, as the
//! engine creates them. The engine kept its paths in `~/.neurobrix/paths.json` before it had a `config` folder, and
//! moves that file into `config/` the first time it starts after its upgrade: while only the old file is there, the
//! store is refused by name with that way out (the default would put a file of many gigabytes on the local disk, not
//! on the folder the old file names); when both are there, `config/` is the engine's and the old file is ignored. Nothing in this folder ever comes from the hub: the file's name is checked apart
//! (`nibux_hub::container::plain_file_name`).
use crate::args::Options;
use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// The most bytes of `paths.json` read.
const MOST_PATHS: u64 = 64 * 1024;

/// The folder `models get` writes to, refused by name when it cannot be one.
pub(super) fn folder(options: &Options, home: &Path) -> Result<PathBuf, String> {
    if let Some(folder) = &options.download_folder {
        let said_by = options.origins.get("download_folder").cloned().unwrap_or_else(|| "download_folder".to_string());
        return existing(folder, &said_by);
    }
    store(&|name| std::env::var_os(name), home)
}

/// The engine's store, as the engine finds it: `variable` reads the environment, `home` is the person's.
fn store(variable: &dyn Fn(&str) -> Option<OsString>, home: &Path) -> Result<PathBuf, String> {
    let set = |name: &str| variable(name).filter(|v| !v.is_empty()).map(|v| expanded(&PathBuf::from(v), home));
    if let Some(store) = set("NEUROBRIX_STORE") {
        return existing(&store, "NEUROBRIX_STORE");
    }
    if let Some(engine_home) = set("NEUROBRIX_HOME") {
        return created(&existing(&engine_home, "NEUROBRIX_HOME")?.join("store"));
    }
    let file = home.join(".neurobrix").join("config").join("paths.json");
    let before = home.join(".neurobrix").join("paths.json");
    if !file.exists() && before.exists() {
        return Err(format!("{} is where the engine kept its paths before its configuration folder; it now reads {}, and \
                            moves the file there the first time it starts: run any neurobrix command once (for example \
                            `neurobrix info`), then this one again", before.display(), file.display()));
    }
    let configured = configured(&file)?;
    let said_by = |key: &str| format!("{}'s {key}", file.display());
    if let Some(store) = configured.get("store") {
        return existing(&expanded(store, home), &said_by("store"));
    }
    if let Some(engine_home) = configured.get("home") {
        return created(&existing(&expanded(engine_home, home), &said_by("home"))?.join("store"));
    }
    created(&home.join(".neurobrix").join("store"))
}

/// `~/.neurobrix/config/paths.json`'s `store` and `home` (none when the file is absent); a file that is not a JSON object is
/// refused by name, as the engine refuses it.
fn configured(file: &Path) -> Result<std::collections::BTreeMap<&'static str, PathBuf>, String> {
    let text = match std::fs::metadata(file) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Default::default()),
        Err(e) => return Err(format!("{}: {e}", file.display())),
        Ok(meta) if meta.len() > MOST_PATHS => return Err(format!("{} is larger than {} KiB: not the engine's paths", file.display(), MOST_PATHS >> 10)),
        Ok(_) => std::fs::read_to_string(file).map_err(|e| format!("{}: {e}", file.display()))?,
    };
    let v: serde_json::Value = serde_json::from_str(&text).map_err(|e| format!("{} is not JSON ({e}): the engine's paths cannot be read", file.display()))?;
    let object = v.as_object().ok_or_else(|| format!("{} is not a JSON object: the engine's paths cannot be read", file.display()))?;
    Ok(["store", "home"].into_iter()
        .filter_map(|key| object.get(key).and_then(|v| v.as_str()).filter(|s| !s.is_empty()).map(|s| (key, PathBuf::from(s)))).collect())
}

/// `~` and `~/…` read as the person's home, as the engine reads them.
fn expanded(path: &Path, home: &Path) -> PathBuf {
    match path.strip_prefix("~") {
        Ok(rest) => home.join(rest),
        Err(_) => path.to_path_buf(),
    }
}

/// `folder` when it is an existing folder; `said_by` names who named it.
fn existing(folder: &Path, said_by: &str) -> Result<PathBuf, String> {
    match std::fs::metadata(folder) {
        Ok(meta) if meta.is_dir() => Ok(folder.to_path_buf()),
        Ok(_) => Err(format!("{said_by} names {}, which is not a folder", folder.display())),
        Err(_) => Err(format!("{said_by} names {}, which does not exist: nibux does not create it (a typo, or a mount that is \
                               not mounted); create it, or name another", folder.display())),
    }
}

/// The store the engine would create, created.
fn created(folder: &Path) -> Result<PathBuf, String> {
    std::fs::create_dir_all(folder).map_err(|e| format!("the engine's store {} could not be created: {e}", folder.display()))?;
    Ok(folder.to_path_buf())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("nibux-store-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn with<'a>(vars: &'a [(&'a str, &'a Path)]) -> impl Fn(&str) -> Option<OsString> + 'a {
        move |name| vars.iter().find(|(n, _)| *n == name).map(|(_, v)| v.as_os_str().to_os_string())
    }

    #[test]
    fn the_store_is_found_as_the_engine_finds_it() {
        let home = dir("home");
        assert_eq!(store(&with(&[]), &home).unwrap(), home.join(".neurobrix/store"), "the default, created");
        assert!(home.join(".neurobrix/store").is_dir());
        let (mine, engine_home) = (dir("mine"), dir("engine-home"));
        assert_eq!(store(&with(&[("NEUROBRIX_STORE", &mine), ("NEUROBRIX_HOME", &engine_home)]), &home).unwrap(), mine);
        assert_eq!(store(&with(&[("NEUROBRIX_HOME", &engine_home)]), &home).unwrap(), engine_home.join("store"));
        std::fs::create_dir_all(home.join(".neurobrix/config")).unwrap();
        std::fs::write(home.join(".neurobrix/config/paths.json"), serde_json::json!({"home": engine_home, "cache": "/x"}).to_string()).unwrap();
        assert_eq!(store(&with(&[]), &home).unwrap(), engine_home.join("store"), "config/paths.json's home");
        std::fs::write(home.join(".neurobrix/config/paths.json"), r#"{"store": "~/kept"}"#).unwrap();
        std::fs::create_dir_all(home.join("kept")).unwrap();
        assert_eq!(store(&with(&[]), &home).unwrap(), home.join("kept"), "config/paths.json's store, ~ read as the home");
    }

    #[test]
    fn the_paths_file_of_an_engine_not_started_since_its_upgrade_is_refused_by_name() {
        let home = dir("before-config");
        // joined part by part, as the code builds them: a path written with `/` displays with `/` on Windows
        let (before, file) = (home.join(".neurobrix").join("paths.json"), home.join(".neurobrix").join("config").join("paths.json"));
        let mount = dir("before-config-mount");
        std::fs::create_dir_all(home.join(".neurobrix")).unwrap();
        std::fs::write(&before, serde_json::json!({"store": mount}).to_string()).unwrap();
        let e = store(&with(&[]), &home).unwrap_err();
        assert!(e.contains(&before.display().to_string()) && e.contains(&file.display().to_string()), "{e}");
        assert!(e.contains("neurobrix info"), "{e}");
        assert!(!home.join(".neurobrix/store").exists(), "the default store is not created in its place");
        let kept = dir("before-config-kept");
        std::fs::create_dir_all(home.join(".neurobrix/config")).unwrap();
        std::fs::write(&file, serde_json::json!({"store": kept}).to_string()).unwrap();
        assert_eq!(store(&with(&[]), &home).unwrap(), kept, "both there: config/ is the engine's, the old file ignored");
    }

    #[test]
    fn a_configured_folder_that_does_not_exist_or_a_broken_paths_file_is_refused_by_name() {
        let home = dir("refused");
        let gone = home.join("unmounted");
        let e = store(&with(&[("NEUROBRIX_STORE", &gone)]), &home).unwrap_err();
        assert!(e.starts_with("NEUROBRIX_STORE names") && e.contains("does not exist"), "{e}");
        assert!(!gone.exists(), "never created");
        std::fs::create_dir_all(home.join(".neurobrix/config")).unwrap();
        std::fs::write(home.join(".neurobrix/config/paths.json"), "[1]").unwrap();
        assert!(store(&with(&[]), &home).unwrap_err().contains("not a JSON object"));
    }
}
