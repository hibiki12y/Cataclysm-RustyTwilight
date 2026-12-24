//! Hostile monsters keep negative moves, unsupported effects stay as dormant
//! records with remaining time from the world clock, and warnings tell kept
//! effects apart from dropped ones.
use super::*;

const KEPT: &str = "Some unsupported monster effects are kept without their behaviour.";
const OMITTED: &str = "Unsupported monster effects were omitted.";

fn effect(id: &str, bp: &str, duration: i32, intensity: u16, permanent: bool) -> Value {
    json!({
        "eff_type": id,
        "bp": bp,
        "duration": duration,
        "intensity": intensity,
        "permanent": permanent,
    })
}

fn with_monster(effects: Value, moves: i32, remainder: u16) -> Files {
    let files = Files::new();
    edit_native(&files, "test.sav", |body| {
        body["active_monsters"] = json!([{
            "typeid": "mon_zombie",
            "pos_abs": [-6, -7, 0],
            "hp": 80,
            "moves": moves,
            "move_credit_remainder": remainder,
            "effects": effects,
        }]);
    });
    files
}

fn dormant_ids(w: &World<'_>) -> Vec<(String, String, u16, Option<u32>)> {
    w.monster_dormant_effects(&w.monsters()[0])
        .map(|e| {
            (
                e.id.to_owned(),
                e.part.to_owned(),
                e.intensity,
                e.remaining_seconds,
            )
        })
        .collect()
}

/// What: a hostile zombie without a gun keeps negative moves and waits until
/// it pays them off at its speed. Why: BN saves move debt for every monster,
/// not only guns or pets. How: start at -350 moves (speed 70) and verify the
/// zombie stands still for five turns and moves after paying the debt.
#[test]
fn hostile_monster_without_gun_keeps_move_debt_and_waits() {
    let files = with_monster(json!({}), -350, 0);
    let save = files.load().unwrap();
    assert!(!save
        .warnings()
        .contains("Negative moves of non-friendly monsters were omitted."));
    let mut w = tactical(&save);
    let start_pos = w.monsters()[0].position;
    assert_eq!(w.monsters()[0].move_debt_hundredths(), 35_000);
    let mut copy = tactical(&save);
    copy.restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(copy.monsters()[0].move_debt_hundredths(), 35_000);
    // At speed 70, 5 seconds earn 350 moves — the debt hits zero with no step.
    w.advance_time(500).unwrap();
    copy.advance_time(500).unwrap();
    assert_eq!(w.monsters()[0].move_debt_hundredths(), 0);
    assert_eq!(w.monsters()[0].position, start_pos);
    assert_eq!(
        serde_json::to_value(w.snapshot().unwrap()).unwrap(),
        serde_json::to_value(copy.snapshot().unwrap()).unwrap()
    );
}

/// What: unsupported effects with real BN ids are preserved with remaining
/// seconds derived from `elapsed_moves`; unknown ids are omitted with a
/// separate warning. Why: players and saves must keep unsupported timers
/// without confusing them with dropped ones. How: import `dazed`, permanent
/// `beartrap`, `zapped`, and an unknown id, then tick 10 seconds.
#[test]
fn dormant_effects_keep_time_and_separate_kept_from_omitted_warnings() {
    let effects = json!({
        "dazed": {"12": effect("dazed", "num_bp", 40, 2, false)},
        "beartrap": {"12": effect("beartrap", "num_bp", 60, 1, true)},
        "zapped": {"12": effect("zapped", "num_bp", 9, 1, false)},
        "no_such_effect": {"12": effect("no_such_effect", "num_bp", 12, 1, false)},
    });
    let files = with_monster(effects, 0, 0);
    let save = files.load().unwrap();
    assert!(save.warnings().contains(KEPT));
    assert!(save.warnings().contains(OMITTED));
    let mut w = tactical(&save);
    assert_eq!(
        dormant_ids(&w),
        [
            ("beartrap".into(), "num_bp".into(), 1, None),
            ("dazed".into(), "num_bp".into(), 2, Some(40)),
            ("zapped".into(), "num_bp".into(), 1, Some(9)),
        ]
    );
    let mut copy = tactical(&save);
    copy.restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(dormant_ids(&copy), dormant_ids(&w));
    w.advance_time(1000).unwrap();
    assert_eq!(
        dormant_ids(&w),
        [
            ("beartrap".into(), "num_bp".into(), 1, None),
            ("dazed".into(), "num_bp".into(), 2, Some(30)),
        ]
    );
}

/// What: the six `combat-conditions` effects keep only their permanent forms
/// in the dormant list. Why: non-permanent forms already belong to live
/// rules and must not be duplicated. How: import non-permanent and permanent
/// forms of `blind`, `deaf`, `paralyzepoison`, `slimed`, `corroding`, `tied`.
#[test]
fn ruled_conditions_enter_dormant_list_only_when_permanent() {
    let timed = json!({
        "blind": {"12": effect("blind", "num_bp", 10, 1, false)},
        "deaf": {"12": effect("deaf", "num_bp", 10, 1, false)},
        "paralyzepoison": {"12": effect("paralyzepoison", "num_bp", 10, 1, false)},
        "slimed": {"12": effect("slimed", "num_bp", 10, 1, false)},
        "corroding": {"12": effect("corroding", "num_bp", 10, 1, false)},
        "tied": {"12": effect("tied", "num_bp", 10, 1, false)},
    });
    let save = with_monster(timed, 0, 0).load().unwrap();
    assert!(!save.warnings().contains(KEPT));
    assert!(dormant_ids(&start(&save)).is_empty());

    let permanent = json!({
        "blind": {"12": effect("blind", "num_bp", 10, 1, true)},
        "deaf": {"12": effect("deaf", "num_bp", 10, 1, true)},
        "paralyzepoison": {"12": effect("paralyzepoison", "num_bp", 10, 1, true)},
        "slimed": {"12": effect("slimed", "num_bp", 10, 1, true)},
        "corroding": {"12": effect("corroding", "num_bp", 10, 1, true)},
        "tied": {"12": effect("tied", "num_bp", 10, 1, true)},
    });
    let save = with_monster(permanent, 0, 0).load().unwrap();
    assert!(save.warnings().contains(KEPT));
    assert!(!save.warnings().contains(OMITTED));
    let ids: Vec<_> = dormant_ids(&start(&save))
        .into_iter()
        .map(|(id, _, _, left)| (id, left))
        .collect();
    assert_eq!(
        ids,
        [
            ("blind".into(), None),
            ("corroding".into(), None),
            ("deaf".into(), None),
            ("paralyzepoison".into(), None),
            ("slimed".into(), None),
            ("tied".into(), None),
        ]
    );
}

/// What: empty dormant lists are omitted, older waves reject dormant records,
/// and invalid/non-permanent ruled entries fail `validate()`. Why: released
/// saves must stay unchanged and forged imports must be refused. How: round
/// trip an empty import, tamper with a normalized save, and rewind to `0.209.0`.
#[test]
fn dormant_list_is_omitted_when_empty_and_validated_on_load() {
    let clean = with_monster(json!({}), 0, 0).load().unwrap();
    let json = serde_json::to_value(&clean).unwrap();
    assert!(json["nearby"]["actors"]["states"][0]
        .get("dormant")
        .is_none());

    let files = with_monster(
        json!({"dazed": {"12": effect("dazed", "num_bp", 20, 1, false)}}),
        0,
        0,
    );
    let save = files.load().unwrap();
    let mut bad_wave = serde_json::to_value(&save).unwrap();
    bad_wave["wave"] = json!(crt_core::Wave::of_release("0.209.0").unwrap());
    assert!(serde_json::from_value::<BnSave>(bad_wave)
        .unwrap()
        .validate()
        .is_err());

    let mut bad_ruled = serde_json::to_value(&save).unwrap();
    bad_ruled["nearby"]["actors"]["states"][0]["dormant"] = json!([
        {"id": "blind", "part": "num_bp", "intensity": 1, "seconds": 10}
    ]);
    assert!(serde_json::from_value::<BnSave>(bad_ruled)
        .unwrap()
        .validate()
        .is_err());

    let mut unsorted = serde_json::to_value(&save).unwrap();
    unsorted["nearby"]["actors"]["states"][0]["dormant"] = json!([
        {"id": "zapped", "part": "num_bp", "intensity": 1, "seconds": 5},
        {"id": "dazed", "part": "num_bp", "intensity": 1, "seconds": 5},
    ]);
    assert!(serde_json::from_value::<BnSave>(unsorted)
        .unwrap()
        .validate()
        .is_err());
}
