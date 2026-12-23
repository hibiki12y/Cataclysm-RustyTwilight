//! Mutation progression uses the same live item and snapshot paths as play.
use super::*;
use crt_core::{BodyPart, Injection};

fn evolved<'a>(data: &'a Catalog, traits: &[&str]) -> World<'a> {
    let mut world = bare(data, false);
    world.enable_mutations(traits).unwrap();
    world.enable_mutation_progression().unwrap();
    world
}

fn serum(w: &mut World, id: &str) -> u64 {
    w.give_starting_injection(w.map().catalog().item_kind(id).unwrap())
        .unwrap()
}

fn syringe(w: &mut World) -> u64 {
    w.give_starting_item(w.map().catalog().item_kind("syringe").unwrap())
        .unwrap()
}

/// Verify real category and actor data before consuming the physical dose.
/// An inaccessible tool, an empty test tube or extra use must leave time alone.
#[test]
fn tools_and_physical_serum() {
    let d = real();
    assert_eq!(d.mutation_categories().len(), 25);
    assert_eq!(d.mutation_category("ANY").unwrap().iv_min_mutations, 3);
    let beast = d.item_definition("iv_mutagen_beast").unwrap();
    assert_eq!(
        beast.injection,
        Some(Injection::Mutagen {
            category: "BEAST".into(),
            tier: 1
        })
    );
    let mut w = evolved(d, &[]);
    let id = serum(&mut w, "iv_mutagen_beast");
    assert_eq!(w.consume_preview(id), Outcome::NotFood);
    let before = save(&w);
    assert!(w.inject_mutagen(id).is_err());
    assert_eq!(save(&w), before);
    let tool = syringe(&mut w);
    let floor = bottle(&mut w, "test_tube", "iv_mutagen_beast", 1);
    assert!(w.inject_mutagen(floor).is_err());
    w.inject_mutagen(id).unwrap();
    let count = w.mutations().count();
    assert!((1..=3).contains(&count));
    assert_eq!(w.elapsed_moves(), 250);
    assert!(w.contents(id).is_none() && w.instance(id).is_some() && w.instance(tool).is_some());
    let n = w.needs().unwrap();
    assert_eq!(
        (n.hunger, n.thirst, n.fatigue),
        (
            100 + 100 * count as i32,
            10 * count as i32,
            5 * count as i32
        )
    );
    assert!(w.injuries().unwrap().pain() > 0);
    let after = save(&w);
    assert!(w.inject_mutagen(id).is_err());
    assert_eq!(save(&w), after);
}

/// Replay full serum exposures against the original branches. The highest
/// category should cross, then unlock its post-threshold mutations.
#[test]
fn real_threshold() {
    let d = real();
    for (name, category, cross, upgrade) in [
        ("iv_mutagen_alpha", "ALPHA", 6, "STR_ALPHA"),
        ("iv_mutagen_beast", "BEAST", 7, "STR_UP_4"),
    ] {
        let mut w = evolved(d, &[]);
        syringe(&mut w);
        let doses: Vec<_> = (0..10).map(|_| serum(&mut w, name)).collect();
        let wash = serum(&mut w, "iv_purifier");
        let other = serum(
            &mut w,
            if category == "BEAST" {
                "iv_mutagen_alpha"
            } else {
                "iv_mutagen_beast"
            },
        );
        let mut resumed = w.clone();
        for &id in &doses[..cross - 1] {
            w.inject_mutagen(id).unwrap()
        }
        assert_eq!(w.mutation_threshold(), None);
        assert!(!w.has_mutation(upgrade));
        resumed
            .restore_snapshot(
                &serde_json::from_value(save(&w)).unwrap(),
                |_| unreachable!(),
            )
            .unwrap();
        for who in [&mut w, &mut resumed] {
            who.inject_mutagen(doses[cross - 1]).unwrap();
            assert_eq!(who.mutation_threshold(), Some((category, 1)));
            assert!(who.mutation_scores()[category] > 50);
            for &id in &doses[cross..] {
                who.inject_mutagen(id).unwrap()
            }
            assert!(who.has_mutation(upgrade));
            who.inject_mutagen(wash).unwrap();
            assert!(who.has_mutation("HUNGER") || who.has_mutation("HUNGER2"));
            who.inject_mutagen(other).unwrap();
            assert_eq!(who.mutation_threshold(), Some((category, 1)));
            assert_eq!(who.mutations().filter(|m| m.threshold).count(), 1);
        }
        assert_eq!(save(&w), save(&resumed));
        let mut restored = evolved(d, &[]);
        restored
            .restore_snapshot(
                &serde_json::from_value(save(&w)).unwrap(),
                |_| unreachable!(),
            )
            .unwrap();
        assert_eq!(save(&w), save(&restored));
    }
}

/// Real permanent bonuses alter carry capacity, unarmed damage, HP and
/// hearing while the saved baseline and other sound-map squares stay fixed.
#[test]
fn passive_abilities() {
    let d = real();
    let mut w = evolved(
        d,
        &["STR_ALPHA", "PER_UP_2", "CLAWS", "GOODHEARING", "TOUGH"],
    );
    let mut normal = bare(d, false);
    assert_eq!(w.survivor(), normal.survivor());
    assert!(w.load().capacity_mg > normal.load().capacity_mg);
    assert_eq!(w.perception(), 10);
    assert_eq!(w.mutation_modifiers().butchering_quality, 4);
    assert_eq!(
        w.combat_damage_for(None),
        bare(d, false).combat_damage_for(None) + 6
    );
    let health = w.injuries().unwrap().part(BodyPart::Torso);
    let base = d.injury_rules().max_hp(BodyPart::Torso, 12);
    assert_eq!(health.max_hp, (f32::from(base) * 1.2) as u16);
    w.emit_sound(p(0), 12).unwrap();
    assert_eq!(w.sound_at(p(0)), 18);
    normal.emit_sound(p(0), 12).unwrap();
    assert_eq!(w.sound_at(p(1)), normal.sound_at(p(1)));
    assert!(w.mutation_scores().is_empty());
}

/// When all seven branches contribute to two categories equally, no primary
/// exists. A unique 56-point category can cross once per check in tier order.
#[test]
fn tiers_and_ties() {
    for tie in [false, true] {
        let mut rows = json!([
            {"type":"terrain","id":"t_floor","name":"floor","move_cost":2,"symbol":".","flags":"TRANSPARENT"},
            {"type":"mutation_category","id":"A","threshold_muts":["first","second"],"iv_min_mutations":7,"iv_additional_mutations":0},
            {"type":"mutation_category","id":"B","threshold_mut":"other"},
            {"type":"mutation","id":"first","threshold":true,"valid":false},
            {"type":"mutation","id":"second","threshold":true,"valid":false},
            {"type":"mutation","id":"other","threshold":true,"valid":false},
            {"type":"mutation","id":"after","threshold_tier":2,"category":["A"],"night_vision_range":5},
            {"type":"GENERIC","id":"syringe","weight":"5 g","volume":"5 ml"},
            {"type":"GENERIC","id":"test_tube","weight":"5 g","volume":"10 ml","container_data":{"contains":"10 ml","seals":true,"watertight":true}},
            {"type":"COMESTIBLE","id":"a","comestible_type":"MED","phase":"liquid","weight":"10 g","volume":"10 ml","use_action":{"type":"mutagen_iv","mutation_category":"A","tier":2}}
        ]);
        let categories = if tie { vec!["A", "B"] } else { vec!["A"] };
        for i in 0..7 {
            rows.as_array_mut().unwrap().push(json!({"type":"mutation","id":format!("step_{i}"),"category":categories,"dodge_modifier":1}));
        }
        let d = Catalog::from_json(&rows.to_string()).unwrap();
        let mut w = evolved(&d, &[]);
        syringe(&mut w);
        let first = serum(&mut w, "a");
        let second = serum(&mut w, "a");
        w.inject_mutagen(first).unwrap();
        assert_eq!(w.mutation_scores()["A"], 56);
        assert_eq!(w.mutation_threshold(), (!tie).then_some(("A", 1)));
        assert!(!w.has_mutation("after"));
        w.inject_mutagen(second).unwrap();
        assert_eq!(w.mutation_threshold(), (!tie).then_some(("A", 2)));
        assert_eq!(w.has_mutation("after"), !tie);
    }
}

/// Persist both oral and injected doses. Replaying the exact sequence must
/// reject fabricated sources, tier changes, random draws and derived HP.
#[test]
fn reject_forged_history() {
    let d = real();
    let mut w = evolved(d, &[]);
    let id = serum(&mut w, "iv_mutagen_alpha");
    let flask = bottle(&mut w, "flask_glass", "mutagen_beast", 1);
    syringe(&mut w);
    w.inject_mutagen(id).unwrap();
    assert!(matches!(w.apply(Consume(flask)), Outcome::Consumed(_)));
    let snapshot = save(&w);
    let mut valid = evolved(d, &[]);
    valid
        .restore_snapshot(
            &serde_json::from_value(snapshot.clone()).unwrap(),
            |_| unreachable!(),
        )
        .unwrap();
    assert_eq!(save(&valid), snapshot);
    for (path, value) in [
        ("/mutations/acquired/0", json!("THRESH_ALPHA")),
        ("/mutations/rolls", json!(42)),
        ("/mutations/progression/1/at", json!(0)),
        ("/mutations/progression/0/item", json!("syringe")),
        ("/mutations/progression", json!([])),
        ("/injuries/parts/0/max_hp", json!(500)),
    ] {
        let mut altered = snapshot.clone();
        *altered
            .pointer_mut(path)
            .unwrap_or_else(|| panic!("missing {path}")) = value;
        let mut fresh = evolved(d, &[]);
        let before = save(&fresh);
        assert!(
            fresh
                .restore_snapshot(
                    &serde_json::from_value(altered).unwrap(),
                    |_| unreachable!()
                )
                .is_err(),
            "{path}"
        );
        assert_eq!(before, save(&fresh));
    }
}

/// Compare recovery and rot at the same five-minute boundary. A high fixture
/// rate makes fractional rolls unnecessary and keeps the test deterministic.
#[test]
fn regeneration_and_rot() {
    let d=Catalog::from_json(&json!([
        {"type":"terrain","id":"t_floor","name":"floor","move_cost":2,"symbol":".","flags":"TRANSPARENT"},
        {"type":"EXTERNAL_OPTION","name":"PLAYER_HEALING_RATE","stype":"float","value":0.01},
        {"type":"mutation","id":"heal","healing_awake":1},
        {"type":"mutation","id":"rot","healing_awake":-1}
    ]).to_string()).unwrap();
    for (id, change) in [("heal", 3), ("rot", -3)] {
        let mut w = evolved(&d, &[id]);
        w.injure(BodyPart::Torso, 10).unwrap();
        let health = |w: &World| i32::from(w.injuries().unwrap().part(BodyPart::Torso).hp);
        let start = health(&w);
        w.advance_time(29_999).unwrap();
        assert_eq!(health(&w), start);
        w.advance_time(1).unwrap();
        assert_eq!(health(&w), start + change);
    }
}

/// CRT Expansion gives negative IV fatigue. Inject both real serums while
/// rested and tired, then reload to catch invalid negative needs or lost relief.
#[test]
fn restorative_serums_preserve_valid_needs() {
    let (d, _) = crt_core::mods::ModIndex::discover(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/mods"),
    )
    .unwrap()
    .resolve_existing(&["crt_expansion"])
    .unwrap()
    .load_with_maps()
    .unwrap();
    for (category, item) in [
        ("VAMP", "iv_mutagen_vamp"),
        ("WENDIGO", "iv_mutagen_wendigo"),
    ] {
        assert_eq!(d.mutation_category(category).unwrap().iv_fatigue, -5);
        for tired in [false, true] {
            let mut w = evolved(&d, &[]);
            syringe(&mut w);
            let first = serum(&mut w, "iv_mutagen_beast");
            let dose = serum(&mut w, item);
            if tired {
                w.inject_mutagen(first).unwrap();
            }
            let before = w.needs().unwrap().clone();
            assert_eq!(before.fatigue > 0, tired);
            w.inject_mutagen(dose).unwrap();
            let after = w.needs().unwrap();
            let rolls = (after.thirst - before.thirst) / 20;
            assert!(rolls > 0);
            assert_eq!(after.fatigue, (before.fatigue - 5 * rolls).max(0));
            let mut restored = evolved(&d, &[]);
            restored
                .restore_snapshot(
                    &serde_json::from_value(save(&w)).unwrap(),
                    |_| unreachable!(),
                )
                .unwrap();
            assert_eq!(save(&restored), save(&w));
        }
    }
}

/// What: crossing a mutation threshold. Why: BN sends
/// `crosses_mutation_threshold` with the category. How: inject serum until the
/// threshold is crossed and count the rows.
#[test]
fn a_crossed_threshold_is_recorded() {
    let d = real();
    let mut w = bare(d, false);
    w.enable_wave(crt_core::Wave::CURRENT).unwrap();
    w.enable_mutations(&[]).unwrap();
    w.enable_mutation_progression().unwrap();
    syringe(&mut w);
    let doses: Vec<_> = (0..10).map(|_| serum(&mut w, "iv_mutagen_beast")).collect();
    for id in doses {
        w.inject_mutagen(id).unwrap();
        if w.mutation_threshold().is_some() {
            break;
        }
    }
    assert_eq!(w.mutation_threshold(), Some(("BEAST", 1)));
    let crossed: Vec<_> = w
        .statistics()
        .unwrap()
        .rows()
        .filter(|(event, _)| matches!(event, crt_core::Happening::Threshold { .. }))
        .map(|(event, n)| (event.clone(), n))
        .collect();
    let category = "BEAST".to_owned();
    assert_eq!(
        crossed,
        [(crt_core::Happening::Threshold { category }, 1)]
    );
}
