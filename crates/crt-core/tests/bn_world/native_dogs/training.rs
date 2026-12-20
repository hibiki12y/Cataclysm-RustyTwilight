//! Train an imported companion, preserving its identity and actual health.
use super::*;
use crt_core::{
    Direction::{East, South},
    WorldSnapshot,
};

fn game(s: &BnSave) -> World<'static> {
    let mut w = feeding::game(s);
    w.enable_native_pet_play().unwrap();
    w.enable_native_pet_training().unwrap();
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
fn ready() -> Value {
    let mut dog = armor::pet();
    feeding::effect(&mut dog, "well_fed", 86400);
    dog
}
fn saved(dog: Value, skill: u16) -> BnSave {
    let f = Files::new();
    actors(&f, json!([dog]));
    edit_native(&f, "test.sav", |j| {
        j["player"]["skills"]["survival"] = json!({"level":skill});
        j["player"]["worn"] = json!([{"typeid":"backpack"}]);
        j["player"]["inv"] = json!([{"typeid":"dogfood"}]);
    });
    f.load().unwrap()
}

/// Check that an unfinished hour grants no reward. The saved pause
/// adds another full hour of waiting on reassignment, then clears it.
#[test]
fn pet_training_pauses_resumes_and_keeps_current_hp() {
    let s = saved(ready(), 10);
    assert!(s.includes_native_pet_training());
    let mut w = game(&s);
    let p = w.pet_training_preview(East).unwrap();
    assert!(p.can_train && p.well_fed && !p.bonded);
    assert_eq!((p.level, p.max_level, p.max_hp), (0, 3, 30));
    assert_eq!(
        (p.skill.as_str(), p.min_skill, p.skill_level),
        ("survival", 3, 10)
    );
    assert_eq!((p.moves, p.elapsed_moves), (360000, 360000));
    let before = state(&w);
    assert!(w.train_pet(South).is_err());
    assert!(w.train_pet_for(East, 0).is_err());
    assert_eq!(state(&w), before);
    let partial = w.train_pet_for(East, 10).unwrap();
    assert_eq!(
        (partial.elapsed_moves, partial.remaining_moves),
        (1000, 359000)
    );
    assert!(!partial.finished && !partial.success);
    let mut w = copy(&s, &w);
    let p = w.pet_training_preview(East).unwrap();
    assert!(p.paused && p.well_fed);
    assert_eq!((p.remaining_moves, p.waiting_seconds), (Some(359000), 3590));
    assert_eq!(w.pet_feeding(East).unwrap().bond_level, 0);
    let report = w.train_pet(East).unwrap();
    assert!(report.success && report.finished);
    assert_eq!(
        (report.level, report.max_hp, report.remaining_moves),
        (1, 36, 0)
    );
    let mut w = copy(&s, &w);
    let m = &w.monsters()[0];
    assert_eq!((m.hp, m.max_hp(), m.training_level()), (19, 36, 1));
    let p = w.pet_training_preview(East).unwrap();
    assert!(!p.can_train && !p.well_fed);
    assert_eq!((p.remaining_moves, p.waiting_seconds), (None, 0));
    let bond = w.pet_bond(m).unwrap();
    assert_eq!((bond.bond_level, bond.bonding_seconds), (1, 28799));
    assert_eq!(w.pet_feeding(East).unwrap().well_fed_seconds, 0);
    let food = held(&w, "dogfood");
    w.feed_pet(East, food, false).unwrap();
    assert!(copy(&s, &w).can_train_pet(East));
}
fn native_job(mut dog: Value, skill: u16, left: u32, paused: bool) -> BnSave {
    let f = Files::new();
    feeding::effect(&mut dog, "ai_waiting", 3590);
    actors(&f, json!([dog]));
    edit_native(&f, "test.sav", |j| {
        j["levx"] = json!(-1);
        j["levy"] = json!(-1);
        j["player"]["skills"]["survival"] = json!({"level":skill});
        let job = json!({"type":"ACT_TRAIN_PET","actor":null,
             "monsters":[{"monster_at":[6,5,0]},{"monster_at":[6,5,0]}],
             "str_values":["Cedar","Cedar"],"moves_total":360000,"moves_left":left});
        if paused {
            j["player"]["backlog"] = json!([job]);
        } else {
            j["player"]["activity"] = job;
        }
    });
    f.load().unwrap()
}

fn seeded(s: &BnSave, seed: u64) -> World<'static> {
    let mut w = game(s);
    let mut raw = state(&w);
    raw["pet_training"]["rolls"] = json!(seed);
    w.restore_snapshot(&serde_json::from_value(raw).unwrap(), |_| unreachable!())
        .unwrap();
    w
}

/// Keep the menu read-only when skill, feeding, flags, level or
/// permanent friendship make a selected companion ineligible.
#[test]
fn pet_training_requires_an_eligible_animal_a_meal_and_skill() {
    let mut capped = ready();
    capped["training_level"] = json!(3);
    let mut blocked = ready();
    blocked["monster_flags"] = json!(["CANT_TRAIN"]);
    let mut wild = ready();
    wild["friendly"] = json!(0);
    wild["effects"].as_object_mut().unwrap().remove("pet");
    for (dog, skill) in [
        (capped, 10),
        (blocked, 10),
        (armor::pet(), 10),
        (ready(), 2),
        (wild, 10),
    ] {
        let mut w = game(&saved(dog, skill));
        let before = state(&w);
        assert!(!w.can_train_pet(East));
        assert!(w.train_pet(East).is_err());
        assert_eq!(state(&w), before);
    }
}

/// The C++ success check includes a roll equal to ten times skill.
/// Both a 30 and a 31 consume the meal and attempt to bond at skill 3.
#[test]
fn pet_training_uses_an_inclusive_roll_and_bonds_after_failure() {
    let s = native_job(ready(), 3, 100, false);
    for (seed, success) in [(54, true), (18, false)] {
        let mut w = seeded(&s, seed);
        let mut replay = copy(&s, &w);
        let result = w.train_pet(East).unwrap();
        assert_eq!(replay.train_pet(East).unwrap(), result);
        assert_eq!(state(&replay), state(&w));
        assert!(result.finished);
        assert_eq!(result.success, success);
        assert_eq!(result.level, u16::from(success));
        assert_eq!(result.elapsed_moves, 100);
        let w = copy(&s, &w);
        let f = w.pet_feeding(East).unwrap();
        assert_eq!(
            (f.well_fed_seconds, f.bond_level, f.bonding_seconds),
            (0, 1, 28799)
        );
        assert_eq!(w.pet_training_preview(East).unwrap().waiting_seconds, 0);
    }
}

/// A level-ten bond applies only to its actual owner. Skill five
/// guarantees promotion for the owner without consuming an RNG draw.
#[test]
fn pet_training_doubles_the_rating_only_for_the_bonded_survivor() {
    for (owner, success) in [(1, true), (42, false)] {
        let mut dog = ready();
        dog["training_level"] = json!(2);
        dog["pet_bond_level"] = json!(10);
        dog["bonded_character_id"] = json!(owner);
        let s = native_job(dog, 5, 100, false);
        // The first result of this stream is 100, above the unbonded rating.
        let mut w = seeded(&s, 69);
        assert_eq!(w.pet_training_preview(East).unwrap().bonded, success);
        let report = w.train_pet(East).unwrap();
        assert_eq!(report.success, success);
        assert_eq!(report.level, if success { 3 } else { 2 });
        assert_eq!(report.max_hp, if success { 51 } else { 43 });
        assert_eq!(state(&w)["pet_training"]["rolls"] == 69, success);
        let w = copy(&s, &w);
        assert_eq!(
            w.pet_bond(&w.monsters()[0]).unwrap().bonded_character_id,
            Some(owner)
        );
    }
}

/// Reassigning the backlog adds one hour to the remaining wait. A
/// running native activity with insufficient skill keeps both effects.
#[test]
fn pet_training_rechecks_skill_at_finish_and_stacks_native_wait_on_resume() {
    let s = native_job(ready(), 10, 359000, true);
    let mut w = copy(&s, &game(&s));
    assert_eq!(w.pet_play_preview(East).unwrap().remaining_moves, None);
    let p = w.pet_training_preview(East).unwrap();
    assert!(p.paused);
    assert_eq!(p.remaining_moves, Some(359000));
    w.train_pet_for(East, 1).unwrap();
    let p = copy(&s, &w).pet_training_preview(East).unwrap();
    assert_eq!((p.waiting_seconds, p.remaining_moves), (7189, Some(358900)));
    let s = native_job(ready(), 2, 100, false);
    let mut w = game(&s);
    let result = w.train_pet(East).unwrap();
    assert!(result.finished && !result.success);
    let w = copy(&s, &w);
    let p = w.pet_training_preview(East).unwrap();
    assert_eq!(
        (p.waiting_seconds, p.remaining_moves, p.level),
        (3589, None, 0)
    );
    let f = w.pet_feeding(East).unwrap();
    assert_eq!((f.well_fed_seconds, f.bond_level), (86399, 0));
}

/// Restore a trained animal above the ordinary HP cap and reconstruct
/// missing level grants together with flags that belong to the individual.
#[test]
fn pet_training_restores_adjusted_health_and_grants_combat_mount() {
    for (id, level, hp) in [
        ("mon_dog", 1, 36),
        ("mon_dog", 3, 51),
        ("mon_moose", 1, 155),
    ] {
        let mut animal = ready();
        animal["typeid"] = json!(id);
        animal["training_level"] = json!(level);
        animal["hp"] = json!(hp);
        animal["monster_flags"] = json!(["CANT_TRAIN"]);
        let s = saved(animal.clone(), 10);
        let w = copy(&s, &game(&s));
        let m = &w.monsters()[0];
        let p = w.pet_training_preview(East).unwrap();
        assert_eq!((m.hp, m.max_hp(), p.max_hp), (hp, hp, hp));
        assert!(m.has_monster_flag("CANT_TRAIN") && !p.can_train);
        assert_eq!(p.combat_mount, id == "mon_moose");
        let mut raw = serde_json::to_value(s).unwrap();
        raw.as_object_mut().unwrap().remove("native_pet_push");
        raw.as_object_mut().unwrap().remove("native_mounted_combat");
        raw.as_object_mut()
            .unwrap()
            .remove("native_pet_stash_activity");
        raw.as_object_mut().unwrap().remove("native_mount_stairs");
        raw.as_object_mut().unwrap().remove("native_mount_fear");
        raw.as_object_mut().unwrap().remove("native_pet_training");
        assert!(bag_loader::loaded(raw).is_err());
        let f = Files::new();
        animal["hp"] = json!(hp + 1);
        actors(&f, json!([animal]));
        assert!(f.load().is_err());
    }
}

/// Snapshot validation rejects an invented promotion, excess health,
/// changed work, mixed versions and delayed timers without mutating the target.
#[test]
fn pet_training_rejects_invalid_source_and_snapshot_changes() {
    let s = native_job(ready(), 10, 100, false);
    let mut fresh = game(&s);
    let before = state(&fresh);
    let mut w = game(&s);
    w.train_pet(East).unwrap();
    let mut legacy = feeding::game(&s);
    legacy.enable_native_pet_play().unwrap();
    assert!(legacy
        .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .is_err());
    for (initial, field, value) in [
        (
            true,
            "/zones/0/monsters/0/timers/pet_play/remaining",
            json!(1),
        ),
        (
            true,
            "/zones/0/monsters/0/timers/pet_play/waiting_until",
            json!(u64::MAX),
        ),
        (
            true,
            "/zones/0/monsters/0/timers/pet_play/training",
            json!(false),
        ),
        (false, "/pet_training/rules", json!(0)),
        (
            false,
            "/zones/0/monsters/0/timers/pet_training/level",
            json!(3),
        ),
        (
            false,
            "/zones/0/monsters/0/timers/pet_training/consumed_meal",
            json!(false),
        ),
        (false, "/zones/0/monsters/0/hp", json!(37)),
    ] {
        let mut raw = if initial { before.clone() } else { state(&w) };
        *raw.pointer_mut(field).unwrap() = value;
        let bad: WorldSnapshot = serde_json::from_value(raw).unwrap();
        assert!(
            fresh.restore_snapshot(&bad, |_| unreachable!()).is_err(),
            "{field}"
        );
        assert_eq!(state(&fresh), before);
    }
    let f = Files::new();
    let mut invalid = ready();
    invalid["training_level"] = json!(4);
    actors(&f, json!([invalid]));
    assert!(f.load().is_err());
}

/// BN stores per-animal flags as ordinal numbers. Decode an acquired
/// combat mount flag and the training veto, and reject invalid ordinals.
#[test]
fn pet_training_reads_native_numbered_monster_flags() {
    let mut horse = ready();
    horse["typeid"] = json!("mon_horse");
    horse["hp"] = json!(90);
    horse["training_level"] = json!(1);
    horse["monster_flags"] = json!([143, 144]);
    let s = saved(horse.clone(), 10);
    let raw = serde_json::to_value(&s).unwrap();
    assert_eq!(
        raw["nearby"]["actors"]["states"][0]["monster_flags"],
        json!(["CANT_TRAIN", "COMBAT_MOUNT"])
    );
    let w = copy(&s, &game(&s));
    let info = w.pet_training_preview(East).unwrap();
    assert!(info.combat_mount && !info.can_train);
    assert_eq!((w.monsters()[0].hp, info.max_hp), (90, 108));
    for bad in [json!([148]), json!([-1]), json!([null])] {
        let f = Files::new();
        horse["monster_flags"] = bad;
        actors(&f, json!([horse.clone()]));
        assert!(f.load().is_err());
    }
}
