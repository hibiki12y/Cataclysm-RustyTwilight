//! Exercise both native activities and new sessions with the same pet.
//! An interrupt retains remaining work and never grants early morale.
use super::*;
use crt_core::{
    Direction::{East, South},
    WorldSnapshot,
};

fn game(s: &BnSave) -> World<'static> {
    let mut w = feeding::game(s);
    w.enable_native_pet_play().unwrap();
    w
}
fn state(w: &World<'_>) -> Value {
    serde_json::to_value(w.snapshot().unwrap()).unwrap()
}
fn copy(s: &BnSave, w: &World<'_>) -> World<'static> {
    let mut restored = game(s);
    restored
        .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(state(&restored), state(w));
    restored
}
fn job() -> Value {
    json!({"type":"ACT_PLAY_WITH_PET","actor":null,"monsters":[{"monster_at":[6,5,0]}],
 "str_values":["Labrador mutt: Cedar"],"moves_total":5000,"moves_left":4000})
}
fn native_job(paused: bool, job: Value) -> BnSave {
    let f = Files::new();
    let mut dog = armor::pet();
    dog["pet_bond_level"] = json!(1);
    feeding::effect(&mut dog, "ai_waiting", 40);
    feeding::effect(&mut dog, "pet_bonding", 28790);
    actors(&f, json!([dog]));
    edit_native(&f, "test.sav", |j| {
        j["levx"] = json!(-1);
        j["levy"] = json!(-1);
        if paused {
            j["player"]["backlog"] = json!([job]);
        } else {
            j["player"]["activity"] = job;
        }
    });
    f.load().unwrap()
}

/// A confirmed session grants a bond immediately. Stop after ten
/// seconds, restore, and compare completion against a second replay.
#[test]
fn pet_play_stops_without_morale_then_resumes_the_same_work() {
    let f = Files::new();
    actors(&f, json!([armor::pet()]));
    let s = f.load().unwrap();
    assert!(s.includes_native_pet_play());
    let mut w = game(&s);
    let before = state(&w);
    let info = w.pet_play_preview(East).unwrap();
    assert_eq!(
        (info.min_moves, info.max_moves, info.morale_bonus),
        (5000, 12500, 0)
    );
    assert!(w.play_with_pet_for(East, 0).is_err());
    assert!(w.play_with_pet(South).is_err());
    assert_eq!(state(&w), before);
    let report = w.play_with_pet_for(East, 10).unwrap();
    assert_eq!(
        (report.elapsed_moves, report.finished, report.morale_bonus),
        (1000, false, 0)
    );
    assert_eq!(report.remaining_moves, report.moves - 1000);
    let info = w.pet_play_preview(East).unwrap();
    assert_eq!(info.remaining_moves, Some(report.remaining_moves));
    assert!(info.paused);
    assert_eq!(
        info.waiting_seconds,
        u64::from(report.remaining_moves / 100)
    );
    assert_eq!(w.native_animal_following(&w.monsters()[0]), Some(false));
    let bond = w.pet_bond(&w.monsters()[0]).unwrap();
    assert_eq!((bond.bond_level, bond.bonding_seconds), (1, 28790));
    let mut replay = copy(&s, &w);
    let finish = w.play_with_pet(East).unwrap();
    assert!(finish.finished && (3..=10).contains(&finish.morale_bonus));
    assert_eq!(finish.moves, report.remaining_moves);
    assert_eq!(finish.elapsed_moves, report.remaining_moves);
    assert_eq!(finish, replay.play_with_pet(East).unwrap());
    assert_eq!(state(&replay), state(&w));
    let w = copy(&s, &w);
    assert_eq!(
        w.training().unwrap().effective_morale(),
        finish.morale_bonus as i16
    );
    assert_eq!(w.native_animal_following(&w.monsters()[0]), Some(true));
    assert_eq!(w.pet_play_preview(East).unwrap().remaining_moves, None);
}

/// A current, paused or repeatedly resumed BN activity points to one
/// animal. Replay just the missing 40 seconds and clear its waiting tag.
#[test]
fn pet_play_imports_active_backlog_and_repeated_partner_references() {
    for (paused, repeated) in [(false, false), (true, false), (false, true)] {
        let mut job = job();
        if repeated {
            job["monsters"] = json!([{"monster_at":[6,5,0]},{"monster_at":[6,5,0]}]);
            job["str_values"] = json!(["Cedar", "Cedar"]);
        }
        let s = native_job(paused, job);
        let mut w = copy(&s, &game(&s));
        let p = w.pet_play_preview(East).unwrap();
        assert_eq!(
            (p.paused, p.remaining_moves, p.waiting_seconds),
            (paused, Some(4000), 40)
        );
        let report = w.play_with_pet(East).unwrap();
        assert!(report.finished);
        assert_eq!(report.elapsed_moves, 4000);
        assert_eq!(w.pet_play_preview(East).unwrap().waiting_seconds, 0);
        if !paused {
            let b = w.pet_bond(&w.monsters()[0]).unwrap();
            assert_eq!((b.bond_level, b.bonding_seconds), (1, 28750));
        }
        copy(&s, &w);
    }
}

/// Use a slow survivor with low DEX. Each turn advances 77 moves of
/// work, so the last partial turn must still count as a calendar second.
#[test]
fn pet_play_rounds_progress_before_counting_the_remaining_turns() {
    let f = Files::new();
    actors(&f, json!([armor::pet()]));
    edit_native(&f, "test.sav", |j| {
        j["player"]["speed"] = json!(80);
        j["player"]["dex_max"] = json!(4);
    });
    let s = f.load().unwrap();
    let mut w = game(&s);
    let p = w.pet_play_preview(East).unwrap();
    assert_eq!(w.speed(), 80);
    assert_eq!((p.min_elapsed_moves, p.max_elapsed_moves), (6500, 16300));
    let a = w.play_with_pet_for(East, 10).unwrap();
    assert_eq!(a.remaining_moves, a.moves - 770);
    let b = copy(&s, &w).play_with_pet(East).unwrap();
    assert_eq!(b.elapsed_moves, a.remaining_moves.div_ceil(77) * 100);
}

/// Native play morale is independent of ordinary morale. Import a
/// measured five-point entry and verify the plateau and expiry boundary.
#[test]
fn pet_play_imports_timed_morale_and_rejects_invalid_native_entries() {
    for (age, points) in [(0, 5), (1500, 5), (1560, 4), (17940, 0), (18000, -1)] {
        let f = Files::new();
        actors(&f, json!([armor::pet()]));
        edit_native(&f, "test.sav", |j| {
            j["player"]["morale"] = json!([{"type":"morale_play_with_pet","subtype":{"subtype_type":"single"},"bonus":5,
        "duration":18000,"decay_start":1500,"age":age}]);
        });
        if points < 0 {
            assert!(f.load().is_err());
            continue;
        }
        let s = f.load().unwrap();
        let w = copy(&s, &game(&s));
        assert_eq!(i32::from(w.training().unwrap().pet_play_morale()), points);
        assert_eq!(w.training().unwrap().morale, 0);
    }
}

/// Keep the full source world when an optional BN activity cannot be
/// resolved. A forged CRT copy of a valid job must instead fail closed.
#[test]
fn pet_play_never_substitutes_another_partner_or_forged_timer() {
    let mut missing = job();
    missing["monsters"][0]["monster_at"] = json!([6, 4, 0]);
    let s = native_job(false, missing);
    assert_eq!(
        game(&s).pet_play_preview(East).unwrap().remaining_moves,
        None
    );
    let s = native_job(true, job());
    let mut fresh = game(&s);
    let before = state(&fresh);
    let mut previous = feeding::game(&s);
    assert!(previous
        .restore_snapshot(&fresh.snapshot().unwrap(), |_| unreachable!())
        .is_err());
    assert!(fresh
        .restore_snapshot(&previous.snapshot().unwrap(), |_| unreachable!())
        .is_err());
    let mut missing = before.clone();
    missing["zones"][0]["monsters"][0]["timers"]
        .as_object_mut()
        .unwrap()
        .remove("pet_play")
        .unwrap();
    let dropped: WorldSnapshot = serde_json::from_value(missing).unwrap();
    assert!(fresh
        .restore_snapshot(&dropped, |_| unreachable!())
        .is_err());
    assert_eq!(state(&fresh), before);
    for (key, value) in [
        ("remaining", json!(1)),
        ("paused", json!(false)),
        ("total", json!(4999)),
        ("remaining", json!(5001)),
        ("waiting_until", json!(u64::MAX)),
    ] {
        let mut raw = before.clone();
        raw["zones"][0]["monsters"][0]["timers"]["pet_play"][key] = value;
        let bad: WorldSnapshot = serde_json::from_value(raw).unwrap();
        assert!(fresh.restore_snapshot(&bad, |_| unreachable!()).is_err());
        assert_eq!(state(&fresh), before);
    }
}

/// BN applies temperament to each entry before combining their squares.
/// The old campaign retains its former baseline after the same import.
#[test]
fn pet_play_applies_temperament_to_each_entry_before_combining_morale() {
    for (trait_id, expected, legacy) in [("OPTIMISTIC", 11, 9), ("BADTEMPER", -6, -9)] {
        let f = Files::new();
        actors(&f, json!([armor::pet()]));
        edit_native(&f, "test.sav", |j| {
            j["player"]["traits"] = json!([trait_id]);
            j["player"]["morale"] = json!([{"type":"morale_play_with_pet","subtype":{"subtype_type":"single"},
                 "bonus":5,"duration":18000,"decay_start":1500,"age":0}]);
        });
        let s = f.load().unwrap();
        let w = copy(&s, &game(&s));
        assert_eq!(w.training().unwrap().effective_morale(), expected);
        // Before wave 2 the import held the same row in a field of its own.
        let mut old = serde_json::to_value(&s).unwrap();
        old["actors"].as_object_mut().unwrap().remove("ledger");
        rewind(&mut old, "0.208.0");
        old["actors"]["pet_play_morale"] = json!({"bonus":5,"age_minutes":0});
        let s = serde_json::from_value(old).unwrap();
        assert_eq!(
            feeding::game(&s).training().unwrap().effective_morale(),
            legacy
        );
        let w = copy(&s, &game(&s));
        assert_eq!(w.training().unwrap().effective_morale(), expected);
    }
}

/// A nearby threat interrupts after the first paid turn. The survivor
/// receives no morale, and the same pet retains the unfinished activity.
#[test]
fn pet_play_interrupts_when_a_nearby_enemy_requires_attention() {
    let f = Files::new();
    let mut dog = armor::pet();
    feeding::effect(&mut dog, "tied", 1);
    actors(
        &f,
        json!([dog,{"typeid":"mon_zombie","pos_abs":[-7,-6,0],"hp":41,"speed":1}]),
    );
    let s = f.load().unwrap();
    let mut w = game(&s);
    let result = w.play_with_pet(East).unwrap();
    assert!(!result.finished);
    assert_eq!((result.elapsed_moves, result.morale_bonus), (100, 0));
    let p = copy(&s, &w).pet_play_preview(East).unwrap();
    assert!(p.paused);
    assert_eq!(p.remaining_moves, Some(result.moves - 100));
}
