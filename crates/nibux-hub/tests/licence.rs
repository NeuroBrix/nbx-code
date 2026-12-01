//! A model's licence: shown with the model, accepted only by `yes` typed at a terminal; the acceptance is a value its
//! caller sends to the hub (nothing is sent here).
use nibux_hub::licence::{accept, Accepted};

const MODEL: &str = "org/some-model";
const LICENCE: &str = "some-licence-1.0";
const URL: &str = "https://hub.example/licences/some-licence";

/// (the verdict, what was shown) for `typed` at a terminal or not.
fn asked(typed: &str, terminal: bool) -> (Result<Accepted, String>, String) {
    let mut shown = Vec::new();
    let verdict = accept(MODEL, LICENCE, URL, terminal, &mut typed.as_bytes(), &mut shown);
    (verdict, String::from_utf8(shown).unwrap())
}

#[test]
fn typed_yes_accepts_after_the_model_and_its_licence_are_shown_and_says_what_was_accepted() {
    for typed in ["yes\n", "  yes  \r\n", "yes"] {
        let (verdict, shown) = asked(typed, true);
        assert_eq!(verdict, Ok(Accepted { model: MODEL.to_string(), licence: LICENCE.to_string(), url: URL.to_string() }), "{typed:?}");
        assert!(shown.contains(MODEL) && shown.contains(LICENCE) && shown.contains(URL) && shown.contains("type yes"), "{shown}");
    }
}

#[test]
fn anything_else_typed_refuses_by_name() {
    for typed in ["no\n", "y\n", "YES\n", "Yes\n", "yes please\n", "\n", ""] {
        let e = asked(typed, true).0.unwrap_err();
        assert!(e.contains(MODEL) && e.contains(LICENCE) && e.contains("not accepted"), "{typed:?}: {e}");
    }
}

#[test]
fn without_a_terminal_nobody_is_asked_and_it_refuses_by_name() {
    let (verdict, shown) = asked("yes\n", false);
    let e = verdict.unwrap_err();
    assert!(e.contains(MODEL) && e.contains(URL) && e.contains("terminal"), "{e}");
    assert!(shown.is_empty(), "nothing asked: {shown}");
}

#[test]
fn what_a_hub_names_reaches_the_screen_without_its_control_characters() {
    let mut shown = Vec::new();
    let _ = accept("org/m\u{1b}[2J", "l\u{7}", "https://hub.example/l", true, &mut &b"no\n"[..], &mut shown);
    let shown = String::from_utf8(shown).unwrap();
    assert!(shown.contains("org/m[2J") && !shown.contains('\u{1b}') && !shown.contains('\u{7}'), "{shown:?}");
}
