use super::*;

/// Reopen a native resident with real save field names. A high historical
/// level, experience, class rolls and unknown skills cannot add lessons.
#[test]
fn teacher_skills_use_only_the_saved_current_level() {
    let files = Files::new();
    let mut player: Value = serde_json::from_str(
        fs::read_to_string(files.0.join("test.sav"))
            .unwrap()
            .split_once('\n')
            .unwrap()
            .1,
    )
    .unwrap();
    player["player"]["skills"] = json!({
        "melee":{"level":2}, "survival":{"level":3}, "firstaid":{"level":1}
    });
    files.write("test.sav", player);
    outfit(&files, |npc| {
        npc["skills"] = json!({
            "melee":{"level":2,"highestlevel":6,"exercise":40},
            "survival":{"level":2}, "firstaid":{"level":12},
            "barter":1, "unknown_skill":5, "weapon":6, "throw":0
        })
    });
    let save = files.load().unwrap();
    let mut w = start(&save);
    assert!(w.teachable_skills(1).is_none());
    w.enable_teacher_skills(42).unwrap();
    let rows = w.teachable_skills(1).unwrap();
    assert_eq!(
        rows.iter()
            .map(|r| (r.id, r.student, r.teacher))
            .collect::<Vec<_>>(),
        [("barter", 0, 1), ("firstaid", 1, 12)]
    );
    let stored = serde_json::to_vec(&save).unwrap();
    let imported: BnSave = serde_json::from_slice(&stored).unwrap();
    let mut copy = start(&imported);
    copy.enable_teacher_skills(42).unwrap();
    copy.restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(copy.teachable_skills(1).unwrap(), rows);
    assert!(copy.teachable_skills(9).is_none());
}

/// Missing or empty lists stay empty even on a class that usually knows
/// firearms. Ill-formed skill objects must not silently grant lessons.
#[test]
fn teacher_skills_do_not_reroll_an_unrecorded_resident() {
    let files = Files::new();
    for empty in [false, true] {
        if empty {
            outfit(&files, |npc| npc["skills"] = json!({}));
        }
        let mut w = start(&files.load().unwrap());
        w.enable_teacher_skills(42).unwrap();
        assert_eq!(w.teachable_skills(1), Some(Vec::new()));
    }
    for bad in [
        json!([]),
        json!({"gun":{"highestlevel":5}}),
        json!({"melee":-1}),
        json!({"":2}),
        json!({"swimming":256}),
    ] {
        outfit(&files, |npc| npc["skills"] = bad);
        assert!(files.load().is_err());
    }
}
