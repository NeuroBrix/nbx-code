//! The permission decisions of slice 1: three approval modes over a call's effect, and which level may be asked for.
use nibux_permissions::{decide, level_for, Effect, Mode, Verdict};
use nibux_sandbox::Level;

#[test]
fn each_mode_decides_each_effect_and_says_which_rule_decided() {
    let table = [
        (Mode::ValidateAll, Effect::ReadsOnly, Verdict::Ask), (Mode::ValidateAll, Effect::Writes, Verdict::Ask),
        (Mode::ValidateAll, Effect::RunsProcess, Verdict::Ask),
        (Mode::Default, Effect::ReadsOnly, Verdict::Allow), (Mode::Default, Effect::Writes, Verdict::Ask),
        (Mode::Default, Effect::RunsProcess, Verdict::Ask),
        (Mode::Free, Effect::ReadsOnly, Verdict::Allow), (Mode::Free, Effect::Writes, Verdict::Allow),
        (Mode::Free, Effect::RunsProcess, Verdict::Allow),
    ];
    for (mode, effect, verdict) in table {
        let d = decide(effect, mode);
        assert_eq!(d.verdict, verdict, "{mode:?} {effect:?}");
        assert!(d.rule.contains(mode.name()), "the decision names the rule that made it: {:?}", d.rule);
    }
}

#[test]
fn a_mode_is_read_from_its_name_or_refused_with_the_names() {
    assert_eq!(Mode::from_name("all").unwrap(), Mode::ValidateAll);
    assert_eq!(Mode::from_name("default").unwrap(), Mode::Default);
    assert_eq!(Mode::from_name("free").unwrap(), Mode::Free);
    let refusal = Mode::from_name("yolo").unwrap_err();
    assert!(refusal.contains("yolo") && refusal.contains("all, default, edits, free"), "{refusal}");
}

/// Lot L14: the mode `edits` (acceptEdits, auto_edit): a file write is allowed, a call that runs a process asks.
#[test]
fn the_edits_mode_allows_file_writes_and_asks_for_what_runs_a_process() {
    assert_eq!(Mode::from_name("edits").unwrap(), Mode::Edits);
    assert_eq!(Mode::Edits.name(), "edits");
    for (effect, verdict, said) in [(Effect::ReadsOnly, Verdict::Allow, "only reads"), (Effect::Writes, Verdict::Allow, "writes a file"),
                                    (Effect::RunsProcess, Verdict::Ask, "runs a process asks")] {
        let d = decide(effect, Mode::Edits);
        assert_eq!(d.verdict, verdict, "{effect:?}");
        assert!(d.rule.starts_with("mode edits: ") && d.rule.contains(said), "{effect:?}: {}", d.rule);
    }
}

#[test]
fn the_two_confined_levels_are_granted_by_name() {
    assert_eq!(level_for("read-only").unwrap(), Level::ReadOnly);
    assert_eq!(level_for("project").unwrap(), Level::Project);
}

#[test]
fn the_host_mode_is_refused_by_name_in_this_build() {
    for asked in ["host", "full"] {
        let refusal = level_for(asked).unwrap_err();
        assert!(refusal.contains("the host mode is not available in this build"), "{asked}: {refusal}");
    }
    let unknown = level_for("root").unwrap_err();
    assert!(unknown.contains("root") && unknown.contains("read-only, project"), "{unknown}");
    assert!(!unknown.contains("host"), "an unknown level's refusal does not advertise a mode this build does not have");
}

#[test]
fn no_manifest_of_the_workspace_names_the_host_mode_feature() {
    // Design page 9.3 (c) and 10.6: red if the feature appears in a default list or in ANY dependency declaration.
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().parent().unwrap().to_path_buf();
    let mut manifests = vec![root.join("Cargo.toml")];
    for entry in std::fs::read_dir(root.join("crates")).unwrap() {
        manifests.push(entry.unwrap().path().join("Cargo.toml"));
    }
    assert!(manifests.len() >= 4);
    for manifest in manifests {
        let text = std::fs::read_to_string(&manifest).unwrap();
        assert!(!text.contains("host-mode"), "{} names the host-mode feature", manifest.display());
    }
}
