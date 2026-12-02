//! A model's licence: shown with the model, accepted only by `yes` typed at a terminal; the acceptance is a value its
//! caller sends to the hub (nothing is sent here).
use nibux_hub::licence::{accept, Accepted};

const MODEL: &str = "org/some-model";
const LICENCE: &str = "some-licence-1.0";
const URL: &str = "https://hub.example/licences/some-licence";

/// (the verdict, what was shown) for `typed` at a terminal or not.
fn asked(typed: &str, terminal: bool) -> (Result<Accepted, String>, String) {
    let mut shown = Vec::new();
    let verdict = accept(MODEL, LICENCE, Some(URL), terminal, &mut typed.as_bytes(), &mut shown);
    (verdict, String::from_utf8(shown).unwrap())
}

#[test]
fn typed_yes_accepts_after_the_model_and_its_licence_are_shown_and_says_what_was_accepted() {
    for typed in ["yes\n", "  yes  \r\n", "yes"] {
        let (verdict, shown) = asked(typed, true);
        assert_eq!(verdict, Ok(Accepted { model: MODEL.to_string(), licence: LICENCE.to_string(), url: Some(URL.to_string()) }), "{typed:?}");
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

/// What a hub names is shown escaped: no control character reaches the screen, no invisible one reorders the address.
#[test]
fn what_a_hub_names_reaches_the_screen_escaped() {
    let mut shown = Vec::new();
    let _ = accept("org/m\u{1b}[2J", "l\u{7}", Some("https://hub.example/\u{202e}l"), true, &mut &b"no\n"[..], &mut shown);
    let shown = String::from_utf8(shown).unwrap();
    assert!(shown.contains("org/m\\x1b[2J") && shown.contains("l\\x07") && shown.contains("\\u{202e}"), "{shown:?}");
    assert!(!shown.contains('\u{1b}') && !shown.contains('\u{7}') && !shown.contains('\u{202e}'), "{shown:?}");
}

/// A licence the hub has no page for is said to have none, and can be accepted all the same.
#[test]
fn a_licence_without_a_page_is_said_to_have_none() {
    let mut shown = Vec::new();
    let verdict = accept(MODEL, LICENCE, None, true, &mut &b"yes\n"[..], &mut shown);
    assert_eq!(verdict, Ok(Accepted { model: MODEL.to_string(), licence: LICENCE.to_string(), url: None }));
    assert!(String::from_utf8(shown).unwrap().contains("no licence page"));
    let e = accept(MODEL, LICENCE, None, false, &mut &b"yes\n"[..], &mut Vec::new()).unwrap_err();
    assert!(e.contains("no licence page") && e.contains("terminal"), "{e}");
}
