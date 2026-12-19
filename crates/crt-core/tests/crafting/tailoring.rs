//! Match BN's loaded sewing actor and exercise physical garments, not templates.
use super::*;
use crt_core::{crafting::Adjustment, BodyPart};

fn wardrobe(seed: u64, skill: u8, modern: bool) -> World<'static> {
    let (data, _) = data();
    let mut w = fresh(data, "t_floor");
    let mut profile = CharacterProfile::valley(Survivor::new(data), 0);
    profile.skills.insert("tailor".into(), skill);
    w.set_survivor(profile.survivor(data)).unwrap();
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_training(&profile).unwrap();
    w.enable_repair_outcomes(seed).unwrap();
    if modern {
        w.enable_tailoring_adjustments().unwrap();
    }
    let hoodie = data.item_kind("hoodie").unwrap();
    assert_eq!(w.give_starting_item(hoodie).unwrap(), 1);
    w.give_starting_item(hoodie).unwrap();
    w.place_single_by_id(pos(1), "sewing_kit").unwrap();
    w.place_item_by_id(pos(1), "rag", 6).unwrap();
    w
}

fn wear(w: &mut World) {
    assert_eq!(
        w.apply(Action::ToggleInstance(1)),
        Outcome::Worn(data().0.item_kind("hoodie").unwrap())
    );
}

/// Split one attempt at a save boundary and verify that the original
/// kit, fabric, encumbrance and fitted copy survive two completed jobs.
#[test]
fn fit_before_reinforcement_uses_one_hoodie_and_the_remaining_time() {
    let (_, recipes) = data();
    let start = wardrobe(388, 6, true);
    let mut w = start.clone();
    wear(&mut w);
    assert_eq!(w.clothing_encumbrance(BodyPart::Torso), 12);
    let before = bytes(&w);
    let preview = w.repair_preview(recipes, 1, &Default::default()).unwrap();
    let fit = preview.tailoring.unwrap();
    assert_eq!(
        (fit.action, fit.encumbrance, fit.after),
        (Adjustment::Refit, 12, 6)
    );
    assert_eq!((fit.moves, fit.charges), (1000, 1));
    assert_eq!(
        (preview.success, preview.damage, preview.needed),
        (1040, 0, 2)
    );
    assert_eq!(preview.material, "rag");
    assert_eq!(preview.tool, "sewing_kit");
    assert_eq!(bytes(&w), before);
    let r = w
        .item_work_for(recipes, 1, ItemWork::Repair, 999, &Default::default())
        .unwrap();
    assert_eq!(r.remaining, Some(1));
    assert_eq!(w.tool_charges(3), Some(50));
    assert!(!w.garment_adjustments(1).unwrap().fitted);
    let mut w = resume(&start, &w);
    let fitted = w.item_work(recipes, 1, ItemWork::Repair).unwrap();
    assert_eq!(fitted.moves, 1);
    assert_eq!(fitted.repair.unwrap().outcome, RepairOutcome::Refitted);
    assert!(!fitted.consumption.components.is_empty());
    assert_eq!(w.tool_charges(3), Some(49));
    assert_eq!(w.clothing_encumbrance(BodyPart::Torso), 6);
    assert_eq!(w.armor_instance_stats(2).unwrap().encumbrance, 12);
    let mut w = resume(&start, &w);
    let preview = w.repair_preview(recipes, 1, &Default::default()).unwrap();
    assert_eq!(preview.tailoring.unwrap().action, Adjustment::Reinforce);
    assert_eq!((preview.success, preview.damage), (640, 20));
    let report = w.item_work(recipes, 1, ItemWork::Repair).unwrap();
    assert_eq!(report.repair.unwrap().outcome, RepairOutcome::Reinforced);
    assert_eq!(w.tool_charges(3), Some(48));
    assert_eq!(w.clothing_encumbrance(BodyPart::Torso), 6);
    assert_eq!(w.protection(), 3);
    let altered = w.garment_adjustments(1).unwrap();
    assert!(altered.fitted && altered.reinforced);
    assert_eq!(w.garment_adjustments(2), Some(Default::default()));
    let mut w = resume(&start, &w);
    let before = bytes(&w);
    assert!(w.item_work(recipes, 1, ItemWork::Repair).is_err());
    assert_eq!(bytes(&w), before);
    let state: Value = serde_json::from_slice(&before).unwrap();
    for (path, bad) in [
        ("/inventory/carried/0/object/damage", json!(1)),
        (
            "/inventory/carried/0/object/alterations/fitted",
            json!(false),
        ),
        (
            "/inventory/carried/0/object/alterations/reinforced",
            json!(false),
        ),
        ("/inventory/workshop/tailoring", json!(false)),
    ] {
        refuse(&start, state.clone(), path, bad);
    }
}

/// Damage while fitting switches the next job to mending. Unskilled
/// attempts pay for thread only, and an old campaign cannot start either job.
#[test]
fn a_failed_fit_can_damage_the_garment_without_spending_fabric() {
    let (_, recipes) = data();
    for (seed, expected) in [(42, RepairOutcome::Unchanged), (25, RepairOutcome::Damaged)] {
        let start = wardrobe(seed, 0, true);
        let mut w = start.clone();
        let preview = w.repair_preview(recipes, 2, &Default::default()).unwrap();
        assert_eq!((preview.success, preview.damage), (0, 740));
        let attempt = w.item_work(recipes, 2, ItemWork::Repair).unwrap();
        assert_eq!(attempt.repair.unwrap().outcome, expected);
        assert_eq!(w.tool_charges(3), Some(49));
        assert!(attempt.consumption.components.is_empty());
        assert!((4..=9).all(|id| w.instance(id).is_some()));
        assert_eq!(w.armor_damage(1), Some(0));
        assert_eq!(w.armor_instance_stats(2).unwrap().encumbrance, 12);
        let next = w.repair_preview(recipes, 2, &Default::default()).unwrap();
        assert_eq!(next.tailoring.is_none(), expected == RepairOutcome::Damaged);
        resume(&start, &w);
    }
    let mut old = wardrobe(388, 6, false);
    let before = bytes(&old);
    assert!(old.item_work(recipes, 1, ItemWork::Repair).is_err());
    assert_eq!(before, bytes(&old));
    let fresh = wardrobe(388, 6, true);
    assert!(old
        .restore_snapshot(&fresh.snapshot().unwrap(), |_| unreachable!())
        .is_err());
}

/// The first real blow that tears the outer layer must exhaust the
/// reinforcement before damaging the cloth or changing its fitted size.
#[test]
fn reinforcement_absorbs_one_wear_step_and_keeps_the_fit() {
    let (_, recipes) = data();
    let mut w = wardrobe(388, 6, true);
    wear(&mut w);
    w.item_work(recipes, 1, ItemWork::Repair).unwrap();
    let mut unreinforced = w.clone();
    w.item_work(recipes, 1, ItemWork::Repair).unwrap();
    assert!(w.garment_adjustments(1).unwrap().reinforced);
    let profile = w.armor_profile(w.instance(1).unwrap().kind).unwrap();
    assert_eq!(profile.own_resistance(crt_core::DamageType::Bash), 3);
    assert_eq!(
        profile.garment_resistance(crt_core::DamageType::Bash, true),
        4
    );
    for (hit, expected) in [(&mut unreinforced, 1), (&mut w, 0)] {
        hit.seed_combat(31);
        hit.spawn_zombie(
            pos(1),
            crt_core::ZombieStats {
                speed: 100,
                attack_cost: 100,
                ..data().0.zombie_stats(crt_core::ZombieKind::Tough).unwrap()
            },
        )
        .unwrap();
        hit.apply(Action::Wait);
        let report = hit.combat_report().unwrap();
        assert!(report
            .armor_damage
            .iter()
            .any(|e| e.id == 1 && e.damage == expected));
        let state = hit.garment_adjustments(1).unwrap();
        assert!(state.fitted && !state.reinforced);
        assert_eq!(hit.armor_damage(1), Some(expected));
        assert_eq!(hit.clothing_encumbrance(BodyPart::Torso), 6);
    }
    assert_eq!(unreinforced.damage_taken(), w.damage_taken());
}

/// A new garment starts fitted, but shortening sleeves inherits the
/// old shirt's fit. Unwrap it after a reload and inspect the recovered copy.
#[test]
fn new_and_converted_clothes_follow_the_original_recipe_fit_rules() {
    let (_, recipes) = data();
    let mut sewing = wardrobe(388, 6, true);
    let cloth = sewing.craft(recipes, "loincloth", 1).unwrap().produced[0];
    assert!(sewing.garment_adjustments(cloth).unwrap().fitted);
    let preview = sewing
        .repair_preview(recipes, cloth, &Default::default())
        .unwrap();
    assert_eq!(preview.tailoring.unwrap().action, Adjustment::Reinforce);
    for fitted in [false, true] {
        let mut start = wardrobe(388, 6, true);
        let old = start.place_single_by_id(pos(1), "longshirt").unwrap();
        start.place_single_by_id(pos(1), "pockknife").unwrap();
        let mut w = start.clone();
        if fitted {
            let result = w.item_work(recipes, old, ItemWork::Repair).unwrap();
            assert_eq!(result.repair.unwrap().outcome, RepairOutcome::Refitted);
        }
        let shirt = w
            .craft(recipes, "tshirt_from_longshirt", 1)
            .unwrap()
            .produced[0];
        assert!(w.instance(old).is_none());
        assert_eq!(w.garment_adjustments(shirt).unwrap().fitted, fitted);
        let mask = w.craft(recipes, "mask_rioter", 1).unwrap().produced[0];
        assert!(w.instance(shirt).is_none());
        let mut w = resume(&start, &w);
        let restored = w
            .item_work(recipes, mask, ItemWork::Dismantle)
            .unwrap()
            .produced[0];
        assert_ne!(restored, shirt);
        assert_eq!(w.item_id(w.instance(restored).unwrap().kind), "tshirt");
        assert_eq!(w.garment_adjustments(restored).unwrap().fitted, fitted);
        resume(&start, &w);
    }
}
