//! Selective treatment must revalidate a live dose and the current mutation
//! tree both when confirming in play and when replaying saved transitions.
use super::*;
use crt_core::{
    Action::{Pickup, ToggleInstance},
    Item,
};

fn world<'a>(d: &'a Catalog, traits: &[&str]) -> World<'a> {
    let mut w = bare(d, false);
    w.enable_combat().unwrap();
    w.enable_mutations(traits).unwrap();
    w.enable_mutation_progression().unwrap();
    w.enable_mutation_powers().unwrap();
    w.enable_smart_purification().unwrap();
    w
}

fn give(w: &mut World, id: &str) -> u64 {
    w.give_starting_item(w.map().catalog().item_kind(id).unwrap())
        .unwrap()
}

fn serum(w: &mut World, id: &str) -> u64 {
    w.give_starting_injection(w.map().catalog().item_kind(id).unwrap())
        .unwrap()
}

fn load(w: &mut World, value: Value) -> anyhow::Result<()> {
    w.restore_snapshot(&serde_json::from_value(value)?, |_| unreachable!())
}

/// The actual BN prefilled smart shot must consume only the chosen branch,
/// apply the medical slot and give back a new, usable empty syringe.
#[test]
fn real_smart_shot_and_syringe() {
    let d = real();
    let mut w = world(d, &[]);
    let shot = give(&mut w, "purifier_smart_shot");
    let syringe = give(&mut w, "syringe");
    let dose = serum(&mut w, "iv_mutagen_alpha");
    let before = save(&w);
    assert_eq!(w.consume_preview(shot), Outcome::NotFood);
    assert_eq!(w.smart_purifier(), Some(shot));
    assert!(w.purify_mutation(shot, "QUICK").is_err());
    assert_eq!(save(&w), before);
    w.inject_mutagen(dose).unwrap();
    assert_eq!(w.purification_targets(), ["QUICK", "WEAKSTOMACH"]);
    let start = w.elapsed_moves();
    let moves = w.elapsed_cost(250);
    let pain = w.injuries().unwrap().pain();
    assert!(w.purify_mutation(syringe, "QUICK").is_err());
    w.purify_mutation(shot, "QUICK").unwrap();
    assert_eq!(w.elapsed_moves() - start, u64::from(moves));
    assert!(w.instance(shot).is_none() && w.instance(syringe).is_some());
    assert_eq!(w.count(d.item_kind("syringe").unwrap()), 2);
    assert_eq!(w.last_purified(), Some("QUICK"));
    assert!(!w.has_mutation("QUICK") && w.has_mutation("WEAKSTOMACH"));
    let n = w.needs().unwrap();
    assert_eq!((n.health, n.stimulant), (-6, -5));
    assert_eq!(w.injuries().unwrap().pain(), pain + 3);
    let after = save(&w);
    assert!(w.purify_mutation(shot, "WEAKSTOMACH").is_err());
    assert_eq!(save(&w), after);
    let mut fresh = world(d, &[]);
    load(&mut fresh, after.clone()).unwrap();
    assert_eq!(after, save(&fresh));
    for (path, value) in [
        ("/mutations/progression/1/target", json!("WEAKSTOMACH")),
        ("/mutations/progression/1/target", Value::Null),
        ("/mutations/progression/1/item", json!("iv_mutagen_alpha")),
        ("/mutations/smart", json!(false)),
    ] {
        let mut bad = after.clone();
        *bad.pointer_mut(path).unwrap() = value;
        let mut initial = world(d, &[]);
        let before = save(&initial);
        assert!(load(&mut initial, bad).is_err(), "{path}");
        assert_eq!(save(&initial), before);
    }
}

/// Give an inborn mutation and cross a real threshold. Its linked
/// pre-threshold traits must remain protected even from a targeted shot.
#[test]
fn threshold_and_innate_protection() {
    let d = real();
    let mut w = world(d, &["NIGHTVISION"]);
    let shot = give(&mut w, "purifier_smart_shot");
    give(&mut w, "syringe");
    let doses: Vec<_> = (0..12).map(|_| serum(&mut w, "iv_mutagen_alpha")).collect();
    for dose in doses {
        if w.mutation_threshold().is_some() {
            break;
        }
        w.inject_mutagen(dose).unwrap();
    }
    assert_eq!(w.mutation_threshold(), Some(("ALPHA", 1)));
    let targets = w.purification_targets();
    let mut protected = 0;
    for m in w.mutations() {
        if m.category.contains("ALPHA") && m.threshold_tier == 0 {
            assert!(!targets.contains(&m.id.as_str()));
            protected += 1;
        }
    }
    assert!(protected > 0);
    let before = save(&w);
    for name in ["THRESH_ALPHA", "NIGHTVISION", "UNKNOWN"] {
        assert!(w.purify_mutation(shot, name).is_err());
    }
    assert_eq!(save(&w), before);
}

/// The same refusal applies to oral, injected and selective treatments.
/// A rejected dose cannot advance the clock or consume a charge.
#[test]
fn mutagen_avoidance() {
    for trait_id in ["MUTAGEN_AVOID", "THRESH_MYCUS"] {
        let mut w = world(real(), &[trait_id]);
        give(&mut w, "syringe");
        let shot = give(&mut w, "purifier_smart_shot");
        let dose = serum(&mut w, "iv_mutagen_alpha");
        let drink = bottle(&mut w, "flask_glass", "mutagen_beast", 1);
        let before = save(&w);
        assert!(!w.accepts_mutagen());
        assert!(w.inject_mutagen(dose).is_err());
        assert!(w.purify_mutation(shot, trait_id).is_err());
        assert_eq!(w.apply(Consume(drink)), Outcome::Blocked);
        assert_eq!(before, save(&w));
    }
}

fn branches() -> Catalog {
    Catalog::from_json(&json!([
        {"type":"terrain","id":"t_floor","name":"floor","move_cost":2,"symbol":".","flags":"TRANSPARENT"},
        {"type":"GENERIC","id":"syringe","weight":"5 g","volume":"5 ml"},
        {"type":"COMESTIBLE","id":"shot","comestible_type":"MED","weight":"12 g","volume":"10 ml","use_action":"PURIFY_SMART","flags":["NO_INGEST"],"healthy":-4,"stim":-2},
        {"type":"COMESTIBLE","id":"a","comestible_type":"DRINK","phase":"liquid","weight":"250 g","volume":"250 ml","use_action":{"type":"mutagen","mutation_category":"A"}},
        {"type":"COMESTIBLE","id":"b","copy-from":"a","use_action":{"type":"mutagen","mutation_category":"B"}},
        {"type":"COMESTIBLE","id":"c","copy-from":"a","use_action":{"type":"mutagen","mutation_category":"C"}},
        {"type":"COMESTIBLE","id":"d","copy-from":"a","use_action":{"type":"mutagen","mutation_category":"D"}},
        {"type":"GENERIC","id":"flask","weight":"5 g","volume":"500 ml","container_data":{"contains":"500 ml","seals":true,"watertight":true}},
        {"type":"mutation","id":"innate","speed_modifier":1.1},
        {"type":"mutation","id":"lock","prevents":["claw"]},
        {"type":"mutation","id":"claw","types":["hands"],"category":["A"],"cancels":["innate"],"cut_dmg_bonus":6,"restricts_gear":["hand_l","hand_r"],"allowed_items":["ALLOWS_CLAWS"]},
        {"type":"mutation","id":"fins","types":["hands"],"category":["B"],"movecost_swim_modifier":0.5},
        {"type":"mutation","id":"bite","category":["C"],"prereqs":["claw"],"dodge_modifier":1},
        {"type":"mutation","id":"fixed","category":["D"],"purifiable":false,"dodge_modifier":2},
        {"type":"mutation","id":"soft","restricts_gear":["hand_r"],"allow_soft_gear":true},
        {"type":"mutation","id":"strict","restricts_gear":["hand_r"],"allowed_items_only":true},
        {"type":"material","id":"cloth","chip_resist":1,"soft":true},
        {"type":"ARMOR","id":"gloves_leather","covers":"hands","material_thickness":1,"coverage":95,"encumbrance":10,"volume":"250 ml","weight":"160 g","material":["cloth"]},
        {"type":"ARMOR","id":"gauntlet_fencing","copy-from":"gloves_leather","covers":"hand_r","flags":["OVERSIZE"]},
        {"type":"ARMOR","id":"gauntlet_fencing_l","copy-from":"gloves_leather","covers":"hand_l","flags":["ALLOWS_CLAWS"]}
    ]).to_string()).unwrap()
}
fn oral(w: &mut World, id: &str) {
    let dose = bottle(w, "flask", id, 1);
    assert!(matches!(w.apply(Consume(dose)), Outcome::Consumed(_)));
}

/// A drink can displace an innate trait. Check the one announcement,
/// then repeat the exhausted branch and purify it without logging a gain.
#[test]
fn only_live_acquisitions_announce_trait_changes() {
    let d = branches();
    let mut w = world(&d, &["innate"]);
    w.enable_wave(crt_core::Wave::CURRENT).unwrap();
    let shot = give(&mut w, "shot");
    oral(&mut w, "a");
    assert_eq!(
        w.take_news(),
        [crt_core::WorldNews::Mutation {
            id: "claw".into(),
            previous: Some(("innate".into(), true)),
        }]
    );
    oral(&mut w, "a");
    assert!(w.take_news().is_empty());
    w.purify_mutation(shot, "claw").unwrap();
    assert!(w.has_mutation("innate"));
    assert!(w.take_news().is_empty());
}

/// Gaining claws pushes the same gloves to the floor. Purification restores
/// the suppressed innate ability and allows the gloves to be worn again.
#[test]
fn displaced_gear_and_inborn_trait() {
    let d = branches();
    let mut w = world(&d, &["innate"]);
    let shot = give(&mut w, "shot");
    let gloves = give(&mut w, "gloves_leather");
    assert!(matches!(w.apply(ToggleInstance(gloves)), Outcome::Worn(_)));
    let baseline = w.combat_damage_for(None);
    oral(&mut w, "a");
    assert!(w.has_mutation("claw") && !w.has_mutation("innate"));
    assert_eq!(w.mutation_modifiers().cut_dmg_bonus, 6);
    // Noncritical cutting applies the normal 0.8 scaling and truncation.
    assert_eq!(w.combat_damage_for(None), baseline + 4);
    assert_eq!(w.instance(gloves).unwrap().position, Some(p(0)));
    assert!(w.gloves_instance().is_none());
    assert!(matches!(w.apply(Pickup(gloves)), Outcome::PickedUp(_)));
    assert_eq!(w.gear_change(gloves), Outcome::Blocked);
    let mut forged = save(&w);
    forged["inventory"]["worn"] = json!([gloves]);
    assert!(load(&mut world(&d, &["innate"]), forged).is_err());
    assert!(!w.has_syringe());
    w.purify_mutation(shot, "claw").unwrap();
    assert_eq!(w.count(d.item_kind("syringe").unwrap()), 1);
    assert!(w.has_mutation("innate") && !w.has_mutation("claw"));
    assert_eq!(w.combat_damage_for(None), baseline);
    assert!(matches!(w.apply(ToggleInstance(gloves)), Outcome::Worn(_)));
    let mut fresh = world(&d, &["innate"]);
    load(&mut fresh, save(&w)).unwrap();
    assert_eq!(save(&fresh), save(&w));
}

/// One-way prevention, surviving dependents and unpurifiable traits constrain
/// both random replacements and the offered list of selective cures.
#[test]
fn conflicts_and_required_ancestors() {
    let d = branches();
    let mut locked = world(&d, &["lock"]);
    oral(&mut locked, "a");
    assert!(!locked.has_mutation("claw"));
    let mut w = world(&d, &[]);
    let shot = give(&mut w, "shot");
    oral(&mut w, "a");
    let mut replaced = w.clone();
    oral(&mut replaced, "b");
    assert!(replaced.has_mutation("fins") && !replaced.has_mutation("claw"));
    let mut fresh = world(&d, &[]);
    load(&mut fresh, save(&replaced)).unwrap();
    assert_eq!(save(&fresh), save(&replaced));
    oral(&mut w, "c");
    oral(&mut w, "d");
    oral(&mut w, "b");
    assert!(w.has_mutation("claw") && !w.has_mutation("fins"));
    assert_eq!(w.purification_targets(), ["bite"]);
    let before = save(&w);
    assert!(w.purify_mutation(shot, "claw").is_err());
    assert!(w.purify_mutation(shot, "fixed").is_err());
    assert_eq!(save(&w), before);
    w.purify_mutation(shot, "bite").unwrap();
    assert_eq!(w.purification_targets(), ["claw"]);
}

/// Check the real claw restriction and fixture exceptions independently.
/// Allowed flags, large sizing and material softness are different rules.
#[test]
fn allowed_gear_exceptions() {
    let d = real();
    let gloves = d.item_kind("gloves_leather").unwrap();
    let w = world(d, &["CLAWS"]);
    assert!(w.mutation_blocks_gear(gloves));
    assert!(!w.mutation_blocks_gear(Item::Jacket));
    let d = branches();
    let gear = |id: &str| d.item_kind(id).unwrap();
    let w = world(&d, &["claw"]);
    assert!(w.mutation_blocks_gear(gear("gloves_leather")));
    for id in ["gauntlet_fencing", "gauntlet_fencing_l"] {
        assert!(!w.mutation_blocks_gear(gear(id)))
    }
    let strict = world(&d, &["strict"]);
    assert!(strict.mutation_blocks_gear(gear("gauntlet_fencing")));
    assert!(!strict.mutation_blocks_gear(gear("gauntlet_fencing_l")));
    let soft = world(&d, &["soft"]);
    assert!(!soft.mutation_blocks_gear(gear("gloves_leather")));
}

/// Drop a filled shot to invalidate its selection. Treat a painless survivor
/// with no pockets and check that the preview predicts where the syringe goes.
#[test]
fn recheck_shot_and_return_syringe_without_storage() {
    let d = real();
    let mut w = world(d, &["NOPAIN"]);
    w.set_manual_pickup(true);
    let shot = give(&mut w, "purifier_smart_shot");
    give(&mut w, "syringe");
    let dose = serum(&mut w, "iv_mutagen_alpha");
    w.inject_mutagen(dose).unwrap();
    let target = w.purification_targets()[0];
    let mut dropped = w.clone();
    assert!(matches!(
        dropped.apply(crt_core::Action::Drop {
            id: shot,
            count: 1,
            position: p(0)
        }),
        Outcome::Dropped(_)
    ));
    let before = save(&dropped);
    assert!(dropped.smart_purifier().is_none());
    assert!(dropped.purification_preview(shot, target).is_none());
    assert!(dropped.purify_mutation(shot, target).is_err());
    assert_eq!(save(&dropped), before);

    let before = save(&w);
    let preview = w.purification_preview(shot, target).unwrap();
    assert_eq!(save(&w), before);
    assert_eq!(preview.pain, 0);
    assert!(preview.syringe_on_ground);
    let start = w.elapsed_moves();
    w.purify_mutation(shot, target).unwrap();
    assert_eq!(w.elapsed_moves() - start, u64::from(preview.moves));
    assert_eq!(w.injuries().unwrap().pain(), 0);
    assert_eq!(w.needs().unwrap().health, preview.health);
    assert_eq!(w.needs().unwrap().stimulant, preview.stimulant);
    assert!(w
        .items_at(p(0))
        .iter()
        .any(|&(kind, count)| w.item_id(kind) == "syringe" && count == 1));
}

/// Four alpha doses unlock the threshold. Later upgrades can be reduced
/// one rung without losing the threshold or exposing its protected roots.
#[test]
fn targeted_regression_keeps_the_threshold() {
    let d = real();
    let mut w = world(d, &[]);
    let shot = give(&mut w, "purifier_smart_shot");
    give(&mut w, "syringe");
    let doses: Vec<_> = (0..7).map(|_| serum(&mut w, "iv_mutagen_alpha")).collect();
    for (i, dose) in doses.into_iter().enumerate() {
        w.inject_mutagen(dose).unwrap();
        if i == 3 {
            assert!(w.has_mutation("THRESH_ALPHA") && w.has_mutation("NAUSEA"));
        }
    }
    assert!(w.has_mutation("STR_ALPHA"));
    assert!(!w.has_mutation("STR_UP_2"));
    w.purify_mutation(shot, "STR_ALPHA").unwrap();
    assert!(w.has_mutation("STR_UP_2") && !w.has_mutation("STR_ALPHA"));
    assert_eq!(w.mutation_threshold(), Some(("ALPHA", 1)));
    assert!(!w.purification_targets().contains(&"STR_UP_2"));
    let mut fresh = world(d, &[]);
    load(&mut fresh, save(&w)).unwrap();
    assert_eq!(save(&fresh), save(&w));
}
