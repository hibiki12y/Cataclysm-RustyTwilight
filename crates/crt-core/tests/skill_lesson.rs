//! Check the fixed award from BN's ACT_TRAIN completion handler.
use crt_core::{character::CharacterProfile, Catalog, MapSpec, Point, Survivor, World};
use serde_json::json;
use std::{path::Path, sync::OnceLock};

fn student(skill: &str, level: u8, traits: &[&str]) -> World<'static> {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    let data = DATA.get_or_init(|| {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
        Catalog::load_for_mission(&root).unwrap()
    });
    let spec: MapSpec =
        serde_json::from_value(json!({"rows":["..."],"fill_ter":"t_floor"})).unwrap();
    let mut world = World::new(spec.build(data).unwrap(), Point { x: 1, y: 0 }).unwrap();
    let mut profile = CharacterProfile::valley(Survivor::new(data), 0);
    profile.skills.insert(skill.into(), level);
    profile.traits.extend(traits.iter().map(|id| (*id).into()));
    world.set_survivor(profile.survivor(data)).unwrap();
    world.enable_training(&profile).unwrap();
    world
}

/// Direct instruction gives the full award even to a reluctant learner.
/// Comparing the whole training state also checks focus and the practice RNG.
#[test]
fn skill_lesson_bypasses_practice_and_updates_live_melee() {
    let mut w = student("speech", 5, &["PACIFIST", "SAVANT", "SLOWLEARNER"]);
    let mut expected = w.training().unwrap().clone();
    let mut restored = w.clone();
    let cost = w.attack_cost();
    expected.skills.insert("melee".into(), 1);
    expected.practice.insert("melee".into(), 0);
    expected.experience += 100;
    assert_eq!(w.finish_skill_lesson("melee", 0).unwrap(), 100);
    assert_eq!(w.training().unwrap(), &expected);
    assert_eq!(w.survivor().unwrap().melee, 1);
    assert!(w.attack_cost() < cost);
    assert_eq!(w.elapsed_moves(), 0);
    restored
        .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(restored.training(), w.training());
    assert_eq!(restored.survivor(), w.survivor());
}

/// Cross the threshold by more than one point and by exactly one award.
/// BN credits the entire lesson and resets exercise on the single promotion.
#[test]
fn skill_lesson_applies_fixed_exercise_and_discards_excess() {
    for (skill, level, prior, award, final_level, remaining) in [
        ("speech", 1, 0, 200, 1, 200),
        ("computer", 1, 399, 200, 2, 0),
        ("gun", 3, 1199, 400, 3, 1599),
        ("tailor", 9, 9000, 1000, 10, 0),
    ] {
        let mut w = student(skill, level, &[]);
        assert_eq!(w.practice(skill, prior, 10), prior);
        let before = w.training().unwrap().clone();
        assert_eq!(w.finish_skill_lesson(skill, level).unwrap(), award);
        let after = w.training().unwrap();
        assert_eq!(after.level(skill), final_level);
        assert_eq!(after.practice[skill], remaining);
        assert_eq!(after.experience, before.experience + u64::from(award));
        assert_eq!(after.focus, before.focus);
        assert_eq!(w.elapsed_moves(), 0);
    }
}

/// A changed rank, capped skill or invalid selection must not partially
/// update counters. The same applies if the experience total cannot grow.
#[test]
fn skill_lesson_rejects_stale_or_impossible_awards_atomically() {
    let mut w = student("tailor", 10, &[]);
    let original = serde_json::to_value(w.snapshot().unwrap()).unwrap();
    for (id, level) in [
        ("tailor", 10),
        ("gun", 1),
        ("weapon", 0),
        ("", 0),
        ("bad\n", 0),
    ] {
        assert!(w.finish_skill_lesson(id, level).is_err());
        assert_eq!(
            serde_json::to_value(w.snapshot().unwrap()).unwrap(),
            original
        );
    }
    let mut full = original;
    full["training"]["experience"] = json!(u64::MAX);
    w.restore_snapshot(
        &serde_json::from_value(full.clone()).unwrap(),
        |_| unreachable!(),
    )
    .unwrap();
    assert!(w.finish_skill_lesson("melee", 0).is_err());
    assert_eq!(serde_json::to_value(w.snapshot().unwrap()).unwrap(), full);
}
