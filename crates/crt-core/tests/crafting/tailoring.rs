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

/// Only body_size TINY doubles the loose and fitted burden. Interrupt
/// the resize just before it finishes and check the spare and old rules.
#[test]
fn tiny_survivor_refits_then_downsizes_one_physical_copy() {
    use crt_core::crafting::GarmentSize;
    let (catalog, recipes) = data();
    let mut old = wardrobe(388, 6, true);
    old.enable_mutations(&["SMALL2"]).unwrap();
    assert_eq!(old.armor_instance_stats(1).unwrap().encumbrance, 12);
    let mut start = old.clone();
    start.enable_garment_sizing().unwrap();
    let mut w = start.clone();
    wear(&mut w);
    assert_eq!(w.clothing_encumbrance(BodyPart::Torso), 24);
    let preview = w.repair_preview(recipes, 1, &Default::default()).unwrap();
    let fit = preview.tailoring.unwrap();
    assert_eq!(
        (fit.action, fit.encumbrance, fit.after),
        (Adjustment::Refit, 24, 12)
    );
    let done = w.item_work(recipes, 1, ItemWork::Repair).unwrap();
    assert_eq!(done.repair.unwrap().outcome, RepairOutcome::Refitted);
    assert_eq!(w.clothing_encumbrance(BodyPart::Torso), 12);
    let preview = w.repair_preview(recipes, 1, &Default::default()).unwrap();
    let size = preview.tailoring.unwrap();
    assert_eq!(
        (size.action, size.encumbrance, size.after),
        (Adjustment::Downsize, 12, 6)
    );
    assert_eq!(
        (preview.success, preview.damage, preview.needed),
        (1840, 0, 2)
    );
    let report = w
        .item_work_for(recipes, 1, ItemWork::Repair, 999, &Default::default())
        .unwrap();
    assert_eq!(report.remaining, Some(1));
    assert_eq!(w.tool_charges(3), Some(49));
    let mut w = resume(&start, &w);
    let done = w.item_work(recipes, 1, ItemWork::Repair).unwrap();
    assert_eq!(done.moves, 1);
    assert_eq!(done.repair.unwrap().outcome, RepairOutcome::Downsized);
    assert_eq!(w.tool_charges(3), Some(48));
    assert_eq!(w.clothing_encumbrance(BodyPart::Torso), 6);
    assert_eq!(
        w.garment_adjustments(1).unwrap().size,
        Some(GarmentSize::Undersize)
    );
    assert_eq!(w.armor_instance_stats(2).unwrap().encumbrance, 24);
    assert_eq!(
        w.repair_preview(recipes, 1, &Default::default())
            .unwrap()
            .tailoring
            .unwrap()
            .action,
        Adjustment::Reinforce
    );
    resume(&start, &w);
    assert!(old
        .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .is_err());
    let state: Value = serde_json::from_slice(&bytes(&w)).unwrap();
    refuse(
        &start,
        state.clone(),
        "/inventory/carried/0/object/alterations/size",
        json!("oversize"),
    );
    refuse(&start, state, "/inventory/workshop/sizing", json!(0));
    for (id, expected) in [
        ("SMALL", 15),
        ("SMALL_OK", 15),
        ("SMALL2", 30),
        ("SMALL2_OK", 30),
        ("HUGE", 15),
    ] {
        let mut game = wardrobe(388, 6, true);
        game.enable_garment_sizing().unwrap();
        game.enable_mutations(&[id]).unwrap();
        let jacket = game
            .give_starting_item(catalog.item_kind("jacket_leather").unwrap())
            .unwrap();
        assert_eq!(
            game.armor_instance_stats(jacket).unwrap().encumbrance,
            expected,
            "{id}"
        );
    }
}

/// BN stores FIT and UNDERSIZE on the concrete item. A normal survivor
/// can upsize it while a separate clothing mod stays on its original copy.
#[test]
fn native_undersize_and_fit_survive_import_and_can_be_adjusted() {
    use crt_core::{crafting::GarmentSize, BnSave};
    let (catalog, recipes) = data();
    let raw = json!({"turn":90062,"player":{"name":"Tailor","str_max":8,"dex_max":8,"int_max":8,"per_max":8,"stamina":7654,
        "skills":{"tailor":{"level":6}},
        "worn":[{"typeid":"hoodie","item_tags":["FIT","UNDERSIZE"]}],
        "inv":[{"typeid":"jacket_leather","item_tags":["FIT","resized_small"]},{"typeid":"hoodie","item_tags":["OVERSIZE","FIT"]}]}});
    let save = BnSave::parse(&format!("# version 30\n{raw}"), catalog).unwrap();
    let mut start = fresh(catalog, "t_floor");
    // The workshop takes the rules of its wave, so the wave comes first.
    start.enable_wave(save.wave().unwrap()).unwrap();
    start.enable_repair_outcomes(388).unwrap();
    start.enable_tailoring_adjustments().unwrap();
    start.enable_garment_sizing().unwrap();
    start.import_bn_save(&save).unwrap();
    start.place_single_by_id(pos(1), "sewing_kit").unwrap();
    start.place_item_by_id(pos(1), "rag", 6).unwrap();
    assert_eq!(start.armor_instance_stats(1).unwrap().encumbrance, 18);
    assert_eq!(start.armor_instance_stats(2).unwrap().encumbrance, 21);
    assert_eq!(start.armor_instance_stats(3).unwrap().encumbrance, 6);
    let mut w = resume(&start, &start);
    let preview = w
        .repair_preview(recipes, 1, &Default::default())
        .unwrap()
        .tailoring
        .unwrap();
    assert_eq!(
        (preview.action, preview.encumbrance, preview.after),
        (Adjustment::Upsize, 18, 6)
    );
    let result = w.item_work(recipes, 1, ItemWork::Repair).unwrap();
    assert_eq!(result.repair.unwrap().outcome, RepairOutcome::Upsized);
    assert_eq!(w.clothing_encumbrance(BodyPart::Torso), 6);
    assert_eq!(w.garment_adjustments(1).unwrap().size, None);
    assert_eq!(
        w.garment_adjustments(2).unwrap().size,
        Some(GarmentSize::ResizedSmall)
    );
    assert_eq!(
        w.garment_adjustments(3).unwrap().size,
        Some(GarmentSize::Oversize)
    );
    resume(&start, &w);
}

/// What: a split wetsuit is fitted like any garment, part by part. Why: BN
/// fits each portion before the average, and the empty legs stay empty. How:
/// preview the fitting of a loose suit, do it and ask each part.
#[test]
fn a_split_wetsuit_is_fitted_part_by_part() {
    let fitted = (0..40).any(fits_the_wetsuit);
    assert!(fitted, "no seed fits the suit");
}

/// One attempt. A failed roll of the seed answers false.
fn fits_the_wetsuit(seed: u64) -> bool {
    let (data, recipes) = data();
    let mut w = fresh(data, "t_floor");
    w.enable_wave(crt_core::Wave::CURRENT).unwrap();
    let mut profile = CharacterProfile::valley(Survivor::new(data), 0);
    profile.skills.insert("tailor".into(), 8);
    w.set_survivor(profile.survivor(data)).unwrap();
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_training(&profile).unwrap();
    w.enable_repair_outcomes(seed).unwrap();
    w.enable_tailoring_adjustments().unwrap();
    let suit = data.item_kind("wetsuit_spring").unwrap();
    assert_eq!(w.give_starting_item(suit).unwrap(), 1);
    w.place_single_by_id(pos(1), "sewing_kit").unwrap();
    for material in ["neoprene", "nylon", "rag"] {
        w.place_item_by_id(pos(1), material, 6).unwrap();
    }
    assert_eq!(w.apply(Action::ToggleInstance(1)), Outcome::Worn(suit));
    let parts = |w: &World| {
        [BodyPart::Torso, BodyPart::ArmL, BodyPart::LegL].map(|p| w.clothing_encumbrance(p))
    };
    assert_eq!(parts(&w), [5, 5, 0]);
    let preview = w.repair_preview(recipes, 1, &Default::default()).unwrap();
    let fit = preview.tailoring.unwrap();
    assert_eq!(
        (fit.action, fit.encumbrance, fit.after),
        (Adjustment::Refit, 5, 2)
    );
    let done = w.item_work(recipes, 1, ItemWork::Repair).unwrap();
    let success = done.repair.unwrap().outcome == RepairOutcome::Refitted;
    if success {
        assert_eq!(parts(&w), [2, 2, 0]);
    }
    success
}
