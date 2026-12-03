//! The screen a person reads (design page §19), read as strings: plain text for the layout, the dark theme for colour.
use nibux_loop::{LoopEvent, Outcome};
use nibux_view::{code_line, language, visible_width, Lang, Narrative, Role, Screen, Theme, Weight};

fn plain() -> Screen {
    Screen::new(Theme::plain(), 60)
}

fn call(s: &mut Screen, tool: &str, arguments: &str) -> String {
    s.event(&LoopEvent::Calling { tool: tool.to_string(), arguments: arguments.to_string() })
}

fn result(s: &mut Screen, output: &str, is_error: bool) -> String {
    s.event(&LoopEvent::Result { tool: String::new(), is_error, output: output.to_string() })
}

#[test]
fn each_lane_has_its_gutter() {
    let mut s = plain();
    assert!(s.banner("Qwen3-Coder", "127.0.0.1:8765", "project").starts_with("NBX Code\nQwen3-Coder · server 127.0.0.1:8765 · sandbox project"));
    assert_eq!(s.prompt(), "› ");
    assert!(s.request("Fix the cart.").starts_with("›  Fix the cart."));
    assert_eq!(s.event(&LoopEvent::Text("I will run the tests.\n".into())), "● I will run the tests.\n");
    assert_eq!(call(&mut s, "shell", r#"{"command": "python3 -m unittest"}"#), "▸ shell  python3 -m unittest\n");
    assert_eq!(result(&mut s, "OK", false), "│ OK\n");
    assert_eq!(call(&mut s, "read", r#"{"path": "cart.py"}"#), "▸ read  cart.py\n");
    assert_eq!(call(&mut s, "insert", r#"{"path": "a.py", "after_line": 3, "text": "x"}"#), "▸ insert  a.py  after line 3\n");
    assert!(s.question("shell", r#"{"command": "make"}"#, "a call that runs a process asks").starts_with("? allow shell  make\n"));
}

#[test]
fn the_request_is_a_band_the_full_width() {
    let s = Screen::new(Theme::dark(), 60);
    let band = s.request("Fix the cart.");
    assert_eq!(visible_width(band.trim_end_matches('\n')), 60, "{band:?}");
    assert!(band.contains("\x1b[48;2;"), "a background band");
    assert!(band.contains(";1m"), "the request is bold");
}

#[test]
fn the_agents_markdown_is_rendered_and_wrapped_behind_its_gutter() {
    let mut n = Narrative::new(Theme::plain(), 30);
    assert_eq!(n.push("The fix: use `self.subtotal()` and **round** it.\n"),
               "● The fix: use self.subtotal()\n  and round it.\n");
    assert_eq!(n.push("## Cause\n- the percentage was\n  subtracted\n"), "  Cause\n  - the percentage was\n  subtracted\n");
    assert_eq!(n.push("half a li"), "", "a line is drawn only when its end arrives");
    assert_eq!(n.finish(), "  half a li\n");
    assert_eq!(n.push("next\n"), "● next\n", "a new block has its mark again");
    let mut coloured = Narrative::new(Theme::dark(), 80);
    let drawn = coloured.push("use `total` here\n");
    assert!(drawn.contains("\x1b[38;2;255;166;87;3mtotal\x1b[0m") && !drawn.contains('`'), "inline code: italic, code colour, no backticks: {drawn:?}");
}

#[test]
fn a_fence_and_a_file_read_are_numbered_highlighted_code() {
    let mut n = Narrative::new(Theme::plain(), 40);
    assert_eq!(n.push("```python\nx = 1  # one\n```\n"), format!("●   1 x = 1  # one{}\n", " ".repeat(22)));
    let mut s = plain();
    call(&mut s, "read", r#"{"path": "cart.py"}"#);
    let file = result(&mut s, "1\tdef total(x):\n2\t    return x - 10\n", false);
    assert_eq!(file, format!("│   1 def total(x):{}\n│   2     return x - 10{}\n", " ".repeat(41), " ".repeat(37)));
    let mut d = Screen::new(Theme::dark(), 60);
    call(&mut d, "read", r#"{"path": "cart.py"}"#);
    assert!(result(&mut d, "1\tdef total(x):", false).contains(";1mdef\x1b[0m"), "a keyword is coloured and bold");
}

#[test]
fn the_tokenizer_knows_keywords_strings_comments_and_numbers() {
    assert_eq!(language("src/main.rs"), Some(Lang::Rust));
    assert_eq!(language("bash"), Some(Lang::Shell));
    assert_eq!(language("notes.txt"), None);
    let t = Theme::dark();
    let painted = |text: &str, role: Role, italic: bool| t.paint(role, Weight { bold: role == Role::Keyword, italic }, text);
    let py = code_line("return \"# no\" # yes 42", Some(Lang::Python), t);
    assert!(py.contains(&painted("return", Role::Keyword, false)), "{py:?}");
    assert!(py.contains(&painted("\"# no\"", Role::Str, false)), "a # inside a string is the string's: {py:?}");
    assert!(py.contains(&painted("# yes 42", Role::Comment, true)), "{py:?}");
    let rs = code_line("let n = 3_000; // count", Some(Lang::Rust), t);
    assert!(rs.contains(&painted("3_000", Role::Number, false)) && rs.contains(&painted("// count", Role::Comment, true)), "{rs:?}");
    assert_eq!(code_line("anything", None, Theme::plain()), "anything", "plain: not a character changed");
}

#[test]
fn an_edit_is_drawn_as_a_diff_and_a_question_shows_it_before_the_answer() {
    let hunk = "replaced in cart.py at line 2:\n  1 │ def total(x):\n- 2 │     return x - 10\n+ 2 │     return x * 0.9";
    let mut s = plain();
    call(&mut s, "replace", r#"{"path": "cart.py", "old": "x - 10", "new": "x * 0.9"}"#);
    assert_eq!(result(&mut s, hunk, false), format!("│ replaced in cart.py at line 2:\n│   1 │ def total(x):\n│ - 2 │     return x - 10{}\n│ + 2 │     return x * 0.9{}\n", " ".repeat(35), " ".repeat(34)));
    let mut asked = plain();
    call(&mut asked, "replace", r#"{"path": "cart.py", "old": "x - 10", "new": "x * 0.9"}"#);
    let q = asked.question("replace", r#"{"path": "cart.py", "old": "x - 10", "new": "x * 0.9"}"#, "a call that writes asks");
    assert!(q.starts_with("? allow replace  cart.py\n  - x - 10") && q.contains("  + x * 0.9") && q.ends_with("(a call that writes asks) [y/N] "), "{q:?}");
    assert_eq!(result(&mut asked, hunk, false), "│ replaced in cart.py at line 2:\n", "after the question: where it landed, not the diff twice");
    let mut d = Screen::new(Theme::dark(), 60);
    call(&mut d, "replace", "{}");
    let drawn = result(&mut d, hunk, false);
    assert!(drawn.contains("\x1b[48;2;56;22;26m") && drawn.contains("\x1b[48;2;18;45;30m"), "red and green bands: {drawn:?}");
}

#[test]
fn a_turn_ends_with_a_rule_and_the_grammar_mark_when_it_shaped_the_call() {
    let mut s = plain();
    let rule = s.event(&LoopEvent::Turn { number: 3, seconds: 9.0, writing: 4.0, generated: 24, shaped: true });
    assert!(rule.starts_with("── turn 3 · 9.0 s · 6.0 tok/s · grammar ✓ ──") && rule.chars().count() == 61, "the speed is the writing's, not the turn's: {rule:?}");
    assert!(!s.event(&LoopEvent::Turn { number: 1, seconds: 1.0, writing: 1.0, generated: 0, shaped: false }).contains("grammar"));
    let quick = s.event(&LoopEvent::Turn { number: 2, seconds: 0.04, writing: 0.04, generated: 60, shaped: false });
    assert!(quick.starts_with("── turn 2 · 0.0 s ──"), "no speed from a turn too short to time: {quick:?}");
    let few = s.event(&LoopEvent::Turn { number: 4, seconds: 2.0, writing: 2.0, generated: 6, shaped: true });
    assert!(few.starts_with("── turn 4 · 2.0 s · grammar ✓ ──"), "no speed from a handful of tokens: {few:?}");
}

#[test]
fn output_is_folded_and_an_error_is_red() {
    let mut s = plain();
    call(&mut s, "shell", r#"{"command": "seq 20"}"#);
    let folded = result(&mut s, &(1..=20).map(|i| i.to_string()).collect::<Vec<_>>().join("\n"), false);
    assert!(folded.ends_with("│ 8\n│ … 12 more lines\n"), "{folded}");
    let mut d = Screen::new(Theme::dark(), 60);
    call(&mut d, "shell", "{}");
    assert!(result(&mut d, "boom", true).contains("\x1b[38;2;248;81;73m"), "an error in the error colour");
}

#[test]
fn plain_has_no_escape_and_light_differs_from_dark_in_colours_only() {
    let draw = |theme: Theme| {
        let mut s = Screen::new(theme, 60);
        let mut out = s.banner("m", "127.0.0.1:8765", "project") + &s.request("Fix it.");
        out += &s.event(&LoopEvent::Text("Use `x`.\n".into()));
        out += &call(&mut s, "read", r#"{"path": "a.py"}"#);
        out += &result(&mut s, "1\tdef f(): return 1", false);
        out
    };
    assert!(!draw(Theme::plain()).contains('\x1b'), "NO_COLOR and a non-terminal: no escape sequence");
    let strip = |t: String| -> String {
        let mut out = String::new();
        let mut esc = false;
        for c in t.chars() {
            match (esc, c) {
                (false, '\x1b') => esc = true,
                (true, 'm') => esc = false,
                (true, _) => {}
                _ => out.push(c),
            }
        }
        out
    };
    assert_ne!(draw(Theme::dark()), draw(Theme::light()));
    assert_eq!(strip(draw(Theme::dark())), strip(draw(Theme::light())), "the same text in both themes");
    assert_eq!(strip(draw(Theme::dark())), draw(Theme::plain()), "plain is the coloured text less its colours");
}

#[test]
fn an_answer_already_streamed_is_not_said_twice_and_a_stop_is_said() {
    let mut s = plain();
    s.event(&LoopEvent::Text("Done.\n".into()));
    assert_eq!(s.ended(&Outcome::Done("Done.".into())), "");
    assert_eq!(s.ended(&Outcome::Done("Fixed.".into())), "● Fixed.\n", "not streamed: said once");
    assert_eq!(s.ended(&Outcome::TurnLimit(6)), "✗ stopped: the task did not end in 6 turns\n");
}

#[test]
fn a_very_slow_plan_is_asked_with_the_model_the_plan_and_the_estimate_and_no_is_the_default() {
    let mut s = plain();
    let q = s.slow_plan_question("acme/big-32b", "CPU offload (weights streamed from system RAM)", "estimated ~2h 00m (~0.4 tok/s)");
    assert_eq!(q, "? very slow plan  acme/big-32b\n  CPU offload (weights streamed from system RAM), estimated ~2h 00m (~0.4 tok/s)\n  \
                   This may take a very long time.\n  Continue? [y/N]: ");
    let stopped = s.ended(&Outcome::NeedsConsent("not started: acme/big-32b would run with CPU offload".to_string()));
    assert!(stopped.contains("stopped: not started: acme/big-32b"), "{stopped}");
}
