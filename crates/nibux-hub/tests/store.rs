//! The token file `~/.nibux/hub.json`: the person's alone, never read nor written through a link.
use nibux_hub::store::{self, Stored};
use nibux_hub::{Account, Grant, Token};
use serde_json::json;
use std::path::PathBuf;

const TOKEN: &str = "nbxu_0123456789abcdef0123456789abcdef0123456789abcdef";

fn home(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("nibux-hub-store-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn login() -> Stored {
    let grant = Grant { token: Token::parse(TOKEN).unwrap(), expires_in: 2_592_000, scope: "models:read agent".to_string(),
                        account: Account { id: "acc-7".to_string(), display_name: "Ana".to_string() } };
    Stored::of("https://hub.example", grant, 1_764_547_200)
}

#[test]
fn a_login_is_written_then_read_back_and_removed() {
    let h = home("kept");
    assert_eq!(store::read(&h).unwrap(), None, "no file: not logged in");
    store::write(&h, &login()).unwrap();
    let back = store::read(&h).unwrap().unwrap();
    assert_eq!(back, login());
    assert_eq!((back.expires_at, store::day(back.expires_at)), (1_764_547_200 + 2_592_000, "2025-12-31".to_string()));
    let on_disk: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(store::file(&h)).unwrap()).unwrap();
    assert_eq!(on_disk["hub"], "https://hub.example");
    assert_eq!(on_disk["account"], json!({"id": "acc-7", "display_name": "Ana"}));
    assert_eq!(std::fs::read_dir(h.join(".nibux")).unwrap().count(), 1, "no file left beside it");
    assert!(store::remove(&h).unwrap());
    assert!(!store::remove(&h).unwrap(), "nothing to remove the second time");
    assert_eq!(store::read(&h).unwrap(), None);
}

#[cfg(unix)]
#[test]
fn the_file_is_the_persons_alone_mode_0600_even_when_it_replaces_a_wider_one() {
    use std::os::unix::fs::PermissionsExt;
    let h = home("mode");
    std::fs::create_dir_all(h.join(".nibux")).unwrap();
    std::fs::write(store::file(&h), "{}").unwrap();
    std::fs::set_permissions(store::file(&h), std::fs::Permissions::from_mode(0o644)).unwrap();
    store::write(&h, &login()).unwrap();
    let mode = std::fs::metadata(store::file(&h)).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o600, "{mode:o}");
}

#[cfg(unix)]
#[test]
fn a_link_at_the_files_place_is_refused_by_name_never_read_nor_written_through() {
    let h = home("link");
    let elsewhere = h.join("elsewhere.json");
    std::fs::write(&elsewhere, format!("{{\"hub\": \"https://hub.example\", \"token\": \"{TOKEN}\"}}")).unwrap();
    std::fs::create_dir_all(h.join(".nibux")).unwrap();
    std::os::unix::fs::symlink(&elsewhere, store::file(&h)).unwrap();
    for said in [store::read(&h).unwrap_err(), store::write(&h, &login()).unwrap_err(), store::remove(&h).unwrap_err()] {
        assert!(said.contains("~/.nibux/hub.json is a link"), "{said}");
    }
    assert!(std::fs::read_to_string(&elsewhere).unwrap().starts_with("{\"hub\""), "the link's target is untouched");
}

#[test]
fn a_folder_or_a_file_of_another_shape_at_its_place_is_refused_by_name() {
    let h = home("shape");
    std::fs::create_dir_all(store::file(&h)).unwrap();
    assert!(store::read(&h).unwrap_err().contains("not a regular file"));
    let h = home("json");
    std::fs::create_dir_all(h.join(".nibux")).unwrap();
    for (text, said) in [("not json", "not JSON"), ("{\"hub\": \"h\", \"token\": \"sk-1\"}", "no token of the hub"),
                         (&format!("{{\"token\": \"{TOKEN}\"}}"), "has no hub")] {
        std::fs::write(store::file(&h), text).unwrap();
        let e = store::read(&h).unwrap_err();
        assert!(e.contains(said) && e.contains("nibux login") && !e.contains(TOKEN), "{text}: {e}");
    }
}

#[test]
fn a_login_is_debugged_without_its_token_and_an_expiry_is_said_as_a_day() {
    let shown = format!("{:?}", login());
    assert!(shown.contains("nbxu_…cdef") && !shown.contains(TOKEN), "{shown}");
    assert_eq!(store::day(0), "1970-01-01");
    assert_eq!(store::day(1_709_208_000), "2024-02-29");
    assert_eq!(store::expiry_day(&json!("2026-12-31T10:00:00Z"), 0), "2026-12-31");
    assert_eq!(store::expiry_day(&json!(1_609_459_200u64), 0), "2021-01-01");
    assert_eq!(store::expiry_day(&serde_json::Value::Null, 1_609_459_200), "2021-01-01", "the stored expiry when the hub says none");
}
