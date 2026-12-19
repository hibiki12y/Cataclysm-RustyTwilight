//! ACT_STUDY_SPELL has already paid the spell XP on every native tick.
//! A second reward is due only for the skill when practice finishes.
use super::*;
use crt_core::NativeSpellPractice;

fn session(total: u32, left: u32, counters: Value) -> Value {
    let mut row = reading(left, 0);
    row["str_values"] = if total == 10_100 {
        json!(["gain_level", "study"])
    } else {
        json!(["", "study"])
    };
    row["moves_total"] = json!(total);
    row["values"] = counters;
    row
}

fn student(files: &Files, xp: u32, row: Value) {
    edit_native(files, "test.sav", |s| {
        let p = &mut s["player"];
        p["magic"]["spellbook"] = json!([{"id":"magic_missile","xp":xp}]);
        p["activity"] = row;
    });
}

/// Read every starting menu choice with no counter yet. A spell at zero
/// XP counts as known and a paused instructor remains independent.
#[test]
fn accepts_the_five_timed_choices_and_the_level_sentinel() {
    let files = both();
    for total in [180_000, 360_000, 720_000, 1_440_000, 2_880_000, 10_100] {
        student(&files, 0, session(total, total, json!([0, 0, 0])));
        let save = read(&files).unwrap();
        assert!(!omitted(&save), "{total}");
        assert!(save.native_lesson().unwrap().paused);
        assert_eq!(
            save.spell_study(),
            Some(&NativeSpellStudy {
                spell: "magic_missile".into(),
                required: total,
                remaining: total,
                turns: 0,
                practice: Some(NativeSpellPractice {
                    until_level: total == 10_100,
                    earned: 0,
                    levels: 0,
                    uncapped_xp: None,
                    last_report: None
                }),
            })
        );
    }
}

/// Replay the native 17th, 600th and last partial timed ticks and the
/// first level-seeking tick. The book must retain the XP already earned.
#[test]
fn preserves_incremental_xp_and_report_boundaries_on_reload() {
    let files = both();
    for (xp, total, left, turns, earned, last_report) in [
        (2, 180_000, 178_300, 17, 2, None),
        (93, 180_000, 120_000, 600, 93, Some(93)),
        (282, 180_000, 100, 1799, 282, Some(190)),
        (4861, 10_100, 1_000_000, 1, 0, None),
        (4862, 10_100, 1_000_000, 601, 1, Some(0)),
    ] {
        let mut values = vec![earned, 0, 0, turns];
        values.extend(last_report);
        student(&files, xp, session(total, left, json!(values)));
        let save = read(&files).unwrap();
        let bytes = serde_json::to_vec(&save).unwrap();
        let restored: BnSave = serde_json::from_slice(&bytes).unwrap();
        restored.validate().unwrap();
        assert_eq!(serde_json::to_vec(&restored).unwrap(), bytes);
        let study = restored.spell_study().unwrap();
        assert_eq!(
            (study.required, study.remaining, study.turns),
            (total, left, turns)
        );
        assert_eq!(
            study.practice,
            Some(NativeSpellPractice {
                until_level: total == 10_100,
                earned,
                levels: 0,
                uncapped_xp: None,
                last_report
            })
        );
        let world = opening(&restored).unwrap();
        assert_eq!(world.spell_progress("magic_missile").unwrap().xp, xp);
        assert_eq!(world.skill("spellcraft"), 0);
        assert_eq!(world.mana(), 613);
    }
}

/// Only a previously known spell may be practised. BN lets a timed
/// session cross the last threshold but cannot start a new one there.
#[test]
fn checks_level_changes_and_the_original_spell_cap() {
    let files = both();
    let cap = 173_588;
    for (xp, total, left, counts, accepted) in [
        (4881, 180_000, 178_300, json!([2, 1, 0, 17]), true),
        (4881, 180_000, 178_300, json!([2, 0, 0, 17]), false),
        (4881, 10_100, 1_000_000, json!([2, 1, 0, 17]), false),
        (cap, 180_000, 178_300, json!([1, 1, 0, 17]), true),
        (cap, 180_000, 180_000, json!([0, 0, 0]), false),
        (cap, 10_100, 10_100, json!([0, 0, 0]), false),
        (cap + 1, 180_000, 178_300, json!([2, 1, 0, 17]), true),
        (cap + 1, 180_000, 178_300, json!([1, 0, 0, 17]), false),
    ] {
        student(&files, xp, session(total, left, counts));
        let save = read(&files).unwrap();
        assert_eq!(save.spell_study().is_some(), accepted, "{xp} / {total}");
        assert_eq!(omitted(&save), !accepted);
        assert!(save.native_lesson().unwrap().paused);
        assert_eq!(
            opening(&save)
                .unwrap()
                .spell_progress("magic_missile")
                .unwrap()
                .xp,
            xp.min(cap)
        );
    }
}

/// An opposing trait would block acquiring the class. Practising a known
/// spell from an existing book does not attempt to acquire that class.
#[test]
fn practice_does_not_repeat_class_acquisition_checks() {
    let files = books(json!([]), json!([]));
    student(&files, 1, session(360_000, 359_900, json!([1, 0, 0, 1])));
    edit_native(&files, "test.sav", |s| {
        s["player"]["traits"] = json!(["KELVINIST"])
    });
    let data = custom_classes();
    let save = BnSave::load_world(&files.0.join("test.sav"), data).unwrap();
    assert_eq!(save.spell_study().unwrap().practice.unwrap().earned, 1);
    assert!(!open_with(&save, data).unwrap().has_mutation("MAGUS"));
}

/// Invalid counters can lose only the optional source activity. A report
/// must be present from tick 600 and equal the cumulative total at that tick.
#[test]
fn rejects_inconsistent_native_durations_reports_and_sentinels() {
    let files = both();
    for row in [
        session(180_100, 120_000, json!([93, 0, 0, 600, 93])),
        session(180_000, 120_000, json!([93, 0, 0, 600])),
        session(180_000, 120_000, json!([93, 0, 0, 600, 92])),
        session(180_000, 120_100, json!([93, 0, 0, 599, 93])),
        session(180_000, 119_900, json!([93, 0, 0, 601, 91])),
        session(180_000, 178_300, json!([18, 0, 0, 17])),
        session(180_000, 178_300, json!([1, 0, -1, 17])),
        session(10_100, 1_000_000, json!([0, 0, 0])),
        session(10_100, 10_000, json!([0, 0, 0, 1])),
    ] {
        student(&files, 93, row);
        let save = read(&files).unwrap();
        assert!(save.spell_study().is_none() && omitted(&save));
        assert!(save.native_lesson().unwrap().paused);
    }
}

/// Reject explicit nulls, missing counters and contradictory normalized
/// history. An absent practice object retains the original first-read shape.
#[test]
fn checkpoint_rejects_edited_practice_and_preserves_legacy_reads() {
    let files = both();
    let learn = serde_json::to_value(read(&files).unwrap()).unwrap();
    assert!(learn["spell_study"].get("practice").is_none());
    let legacy: BnSave = serde_json::from_value(learn.clone()).unwrap();
    legacy.validate().unwrap();
    assert_eq!(serde_json::to_value(legacy).unwrap(), learn);
    student(
        &files,
        93,
        session(180_000, 120_000, json!([93, 0, 0, 600, 93])),
    );
    let saved = serde_json::to_value(read(&files).unwrap()).unwrap();
    for malformed in [
        Value::Null,
        json!({"until_level":false,"earned":93,"levels":0,"last_report":null}),
        json!({"until_level":false,"earned":93,"last_report":93}),
        json!({"until_level":false,"earned":93,"levels":0,"last_report":93,"book":7}),
    ] {
        let mut row = saved.clone();
        row["spell_study"]["practice"] = malformed;
        assert!(serde_json::from_value::<BnSave>(row).is_err());
    }
    for (ptr, value) in [
        ("/spell_study/practice/until_level", json!(true)),
        ("/spell_study/practice/earned", json!(94)),
        ("/spell_study/practice/levels", json!(1)),
        ("/spell_study/practice/last_report", json!(94)),
        ("/spell_study/required", json!(180_001)),
        ("/spell_study/turns", json!(599)),
        ("/progress/spells", json!({})),
        ("/progress/spells/magic_missile", json!(92)),
    ] {
        let mut row = saved.clone();
        *row.pointer_mut(ptr).unwrap() = value;
        let forged: BnSave = serde_json::from_value(row).unwrap();
        assert!(forged.validate().is_err(), "{ptr}");
    }
}

/// Subtract the earned XP from BN's uncapped total. A different capped
/// spell or resident must still report lost XP, even with an active read.
#[test]
fn excess_xp_survives_only_on_a_valid_timed_activity() {
    const LIMITED: &str = "Spell experience limited to the maximum level.";
    let files = books(json!([]), json!([]));
    let row = session(180_000, 178_300, json!([2, 1, 0, 17]));
    student(&files, 173_589, row.clone());
    let save = read(&files).unwrap();
    assert!(!save.warnings().contains(LIMITED));
    let normalized = serde_json::to_value(&save).unwrap();
    assert_eq!(normalized["progress"]["spells"]["magic_missile"], 173_588);
    let restored: BnSave = serde_json::from_value(normalized.clone()).unwrap();
    restored.validate().unwrap();
    let practice = restored.spell_study().unwrap().practice.unwrap();
    assert_eq!(practice.uncapped_xp, Some(173_589));
    assert_eq!((practice.earned, practice.levels), (2, 1));
    assert_eq!(
        serde_json::to_vec(&restored).unwrap(),
        serde_json::to_vec(&save).unwrap()
    );

    for (field, value) in [
        ("until_level", json!(true)),
        ("earned", json!(1)),
        ("levels", json!(0)),
        ("uncapped_xp", json!(173_588)),
        ("uncapped_xp", json!(173_590)),
        ("uncapped_xp", json!(u32::MAX)),
    ] {
        let mut edited = normalized.clone();
        edited["spell_study"]["practice"][field] = value;
        let forged: BnSave = serde_json::from_value(edited).unwrap();
        assert!(forged.validate().is_err(), "{field}");
    }
    let mut invalid = normalized.clone();
    invalid["spell_study"]["practice"]["uncapped_xp"] = Value::Null;
    assert!(serde_json::from_value::<BnSave>(invalid).is_err());

    // A real level threshold may still be below this spell's maximum.
    let mut edited = normalized;
    edited["progress"]["spells"]["magic_missile"] = json!(4881);
    edited["spell_study"]["practice"]["uncapped_xp"] = json!(4882);
    let forged: BnSave = serde_json::from_value(edited).unwrap();
    let mut world = opening(&forged).unwrap();
    world.enable_spellbook_classes().unwrap();
    let before = bytes(&world);
    assert!(world.enable_native_spell_study(&forged).is_err());
    assert_eq!(bytes(&world), before);

    let extra = json!({"id":"phase_door","xp":i32::MAX});
    edit_native(&files, "test.sav", |s| {
        s["player"]["magic"]["spellbook"]
            .as_array_mut()
            .unwrap()
            .push(extra.clone())
    });
    let other = read(&files).unwrap();
    assert!(other.spell_study().is_some() && other.warnings().contains(LIMITED));
    student(&files, 173_589, row.clone());
    edit_native(&files, "o.-1.-1", |s| {
        s["npcs"][0]["magic"]["spellbook"] = json!([extra])
    });
    let resident = read(&files).unwrap();
    assert!(resident.spell_study().is_some() && resident.warnings().contains(LIMITED));
    edit_native(&files, "o.-1.-1", |s| {
        s["npcs"][0]["magic"]["spellbook"] = json!([])
    });
    student(&files, 173_590, row);
    let bad = read(&files).unwrap();
    assert!(bad.spell_study().is_none() && omitted(&bad));
    assert!(bad.warnings().contains(LIMITED));
}
