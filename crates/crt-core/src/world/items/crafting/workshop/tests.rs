//! Regression tests for repairing, refitting, and reinforcing filtered masks,
//! loaded `TOOL_ARMOR`s, non-empty garments/containers, and loaded magazines.
use super::*;
use crate::{
    catalog::checkout::data,
    character::CharacterProfile,
    crafting::{Adjustment, ItemWork, RepairOutcome},
    Action, Calendar, MapSpec, Outcome, Survivor, Wave,
};
use serde_json::json;

const ME: Point = Point { x: 4, y: 4 };
const BESIDE: Point = Point { x: 5, y: 4 };

fn bench(seed: u64, tailor: u8, fabrication: u8) -> World<'static> {
    let cat = data();
    let spec: MapSpec =
        serde_json::from_value(json!({"rows": vec!["........."; 9], "fill_ter": "t_floor"}))
            .unwrap();
    let mut w = World::new(spec.build(cat).unwrap(), ME).unwrap();
    w.enable_wave(Wave::CURRENT).unwrap();
    w.enable_environment(Calendar::new(0, 0, 30).unwrap(), 42)
        .unwrap();
    let mut profile = CharacterProfile::valley(Survivor::new(cat), 0);
    profile.skills.insert("tailor".into(), tailor);
    profile.skills.insert("fabrication".into(), fabrication);
    w.set_survivor(profile.survivor(cat)).unwrap();
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_ranged().unwrap();
    w.enable_training(&profile).unwrap();
    w.enable_repair_outcomes(seed).unwrap();
    w.enable_tailoring_adjustments().unwrap();
    w.enable_garment_sizing().unwrap();
    w
}

fn snap_bytes(w: &World<'_>) -> Vec<u8> {
    serde_json::to_vec(&w.snapshot().unwrap()).unwrap()
}

fn reload(start: &World<'static>, w: &World<'_>) -> World<'static> {
    let mut restored = start.clone();
    restored
        .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!("single zone"))
        .unwrap();
    assert_eq!(snap_bytes(&restored), snap_bytes(w));
    restored
}

fn give(w: &mut World<'_>, id: &str) -> u64 {
    let kind = data().item_kind(id).unwrap();
    w.give_starting_item(kind).unwrap()
}

/// Find a workshop seed that produces `target` on one `ItemWork::Repair` roll.
/// `make` returns `(fresh_start_at_turn_0, prepared_world, target_item_id)`.
fn find_outcome(
    make: impl Fn(u64) -> (World<'static>, World<'static>, u64),
    target: RepairOutcome,
) -> (World<'static>, World<'static>, u64, WorkReport) {
    let recipes = data().recipe_catalog().unwrap();
    for seed in 0..400 {
        let (start, mut w, id) = make(seed);
        let report = w.item_work(recipes, id, ItemWork::Repair).unwrap();
        if report.repair.as_ref().is_some_and(|r| r.outcome == target) {
            return (start, w, id, report);
        }
    }
    panic!("no seed in 0..400 produced {target:?}");
}

/// Filtered masks (`mask_lsurvivor` with default `gasfilter_m` charges and
/// `mask_h20survivor` loaded with `rebreather_filter`) must allow refitting,
/// reinforcing, and repairing without unloading their filters, while
/// dismantling still rejects charged masks (`#600`).
#[test]
fn filtered_masks_repair_refit_and_reinforce_while_charged() {
    let recipes = data().recipe_catalog().unwrap();

    // 1. mask_lsurvivor: spawns with 100 gasfilter_m charges, cotton + kevlar.
    let (start, mut w, mask, _) = find_outcome(
        |seed| {
            let mut start = bench(seed, 8, 6);
            let mask = give(&mut start, "mask_lsurvivor");
            let kit = give(&mut start, "sewing_kit");
            start.set_initial_charge(kit, 50).unwrap();
            start.place_item_by_id(BESIDE, "rag", 10).unwrap();
            let w = start.clone();
            assert_eq!(w.tool_charges(mask), Some(100));
            let preview = w
                .repair_preview(recipes, mask, &Default::default())
                .unwrap();
            let fit = preview.tailoring.unwrap();
            assert_eq!(
                (fit.action, fit.encumbrance, fit.after),
                (Adjustment::Refit, 20, 10)
            );
            assert_eq!(w.carried_repair_tool(recipes, mask), Some(kit));
            (start, w, mask)
        },
        RepairOutcome::Refitted,
    );
    assert!(w.garment_adjustments(mask).unwrap().fitted);
    assert_eq!(w.tool_charges(mask), Some(100));
    assert!(w.item_work(recipes, mask, ItemWork::Dismantle).is_err());
    w = reload(&start, &w);

    // Reinforce the fitted charged mask_lsurvivor.
    let preview = w
        .repair_preview(recipes, mask, &Default::default())
        .unwrap();
    assert_eq!(preview.tailoring.unwrap().action, Adjustment::Reinforce);
    let mut reinforced = false;
    for _ in 0..80 {
        let rep = w.item_work(recipes, mask, ItemWork::Repair).unwrap();
        let outcome = rep.repair.unwrap().outcome;
        if outcome == RepairOutcome::Reinforced {
            reinforced = true;
            break;
        }
        if outcome == RepairOutcome::Damaged {
            w.set_wear_units(mask, 0);
        }
    }
    assert!(reinforced, "expected mask_lsurvivor to reinforce");
    assert!(w.garment_adjustments(mask).unwrap().reinforced);
    assert_eq!(w.tool_charges(mask), Some(100));
    reload(&start, &w);

    // Repair a damaged charged mask_lsurvivor.
    let (start, w, mask, _) = find_outcome(
        |seed| {
            let mut start = bench(seed, 8, 6);
            let mask = give(&mut start, "mask_lsurvivor");
            let kit = give(&mut start, "sewing_kit");
            start.set_initial_charge(kit, 50).unwrap();
            start.place_item_by_id(BESIDE, "rag", 10).unwrap();
            let mut w = start.clone();
            w.set_wear_units(mask, 2);
            let preview = w
                .repair_preview(recipes, mask, &Default::default())
                .unwrap();
            assert!(preview.tailoring.is_none());
            (start, w, mask)
        },
        RepairOutcome::Repaired,
    );
    assert_eq!(w.armor_damage(mask), Some(1));
    assert_eq!(w.tool_charges(mask), Some(100));
    reload(&start, &w);

    // 2. mask_h20survivor loaded with rebreather_filter charges (kevlar + plastic).
    let (start, mut w, dive, _) = find_outcome(
        |seed| {
            let mut start = bench(seed, 8, 8);
            let dive = give(&mut start, "mask_h20survivor");
            let filter = give(&mut start, "rebreather_filter");
            let kit = give(&mut start, "sewing_kit");
            start.set_initial_charge(kit, 50).unwrap();
            start.place_item_by_id(BESIDE, "kevlar_plate", 10).unwrap();
            let mut w = start.clone();
            w.reload_embedded_tool(dive, filter, None).unwrap();
            assert!(w.tool_charges(dive).unwrap() > 0);
            let preview = w
                .repair_preview(recipes, dive, &Default::default())
                .unwrap();
            let fit = preview.tailoring.unwrap();
            assert_eq!(
                (fit.action, fit.encumbrance, fit.after),
                (Adjustment::Refit, 30, 20)
            );
            (start, w, dive)
        },
        RepairOutcome::Refitted,
    );
    let charges = w.tool_charges(dive).unwrap();
    assert!(charges > 0);
    assert!(w.garment_adjustments(dive).unwrap().fitted);
    w = reload(&start, &w);

    // Reinforce and repair loaded mask_h20survivor.
    let preview = w
        .repair_preview(recipes, dive, &Default::default())
        .unwrap();
    assert_eq!(preview.tailoring.unwrap().action, Adjustment::Reinforce);
    w.set_wear_units(dive, 2);
    let preview = w
        .repair_preview(recipes, dive, &Default::default())
        .unwrap();
    assert!(preview.tailoring.is_none());
    let mut repaired = false;
    for _ in 0..80 {
        let rep = w.item_work(recipes, dive, ItemWork::Repair).unwrap();
        if rep.repair.unwrap().outcome == RepairOutcome::Repaired {
            repaired = true;
            break;
        }
        w.set_wear_units(dive, 2);
    }
    assert!(repaired, "expected loaded mask_h20survivor to repair");
    assert_eq!(w.tool_charges(dive), Some(charges));
    reload(&start, &w);
}

/// Battery-loaded `thermal_suit` (both off with a nested cell and turned on as
/// `thermal_suit_on`) must allow refitting, reinforcing, and repairing while
/// preserving its cell, spill or eject its cell if destroyed on a failed roll,
/// and still block dismantling while loaded (`#600`).
#[test]
fn battery_loaded_and_running_thermal_suit_can_repair_refit_and_reinforce() {
    let recipes = data().recipe_catalog().unwrap();

    // 1. Off thermal_suit with loaded light_battery_cell: refit, reinforce, repair.
    let (start, mut w, suit, _) = find_outcome(
        |seed| {
            let mut start = bench(seed, 8, 6);
            let suit = give(&mut start, "thermal_suit");
            let cell = give(&mut start, "light_battery_cell");
            start.set_initial_charge(cell, 80).unwrap();
            let kit = give(&mut start, "sewing_kit");
            start.set_initial_charge(kit, 50).unwrap();
            start.place_item_by_id(BESIDE, "rag", 10).unwrap();
            let mut w = start.clone();
            w.load_tool_cell(suit, cell).unwrap();
            assert!(w.holds_items(suit));
            assert_eq!(w.installed_charge(suit), Some((80, 100)));
            let preview = w
                .repair_preview(recipes, suit, &Default::default())
                .unwrap();
            assert_eq!(preview.tailoring.unwrap().action, Adjustment::Refit);
            (start, w, suit)
        },
        RepairOutcome::Refitted,
    );
    assert!(w.garment_adjustments(suit).unwrap().fitted);
    assert_eq!(w.installed_charge(suit), Some((80, 100)));
    assert!(w.item_work(recipes, suit, ItemWork::Dismantle).is_err());
    w = reload(&start, &w);

    // Reinforce while cell stays installed.
    let preview = w
        .repair_preview(recipes, suit, &Default::default())
        .unwrap();
    assert_eq!(preview.tailoring.unwrap().action, Adjustment::Reinforce);
    let mut reinforced = false;
    for _ in 0..80 {
        let rep = w.item_work(recipes, suit, ItemWork::Repair).unwrap();
        let outcome = rep.repair.unwrap().outcome;
        if outcome == RepairOutcome::Reinforced {
            reinforced = true;
            break;
        }
        if outcome == RepairOutcome::Damaged {
            w.set_wear_units(suit, 0);
        }
    }
    assert!(reinforced);
    assert_eq!(w.installed_charge(suit), Some((80, 100)));
    reload(&start, &w);

    // 2. Destroying an off loaded thermal_suit spills its battery cell cleanly.
    let (start, w, suit, _) = find_outcome(
        |seed| {
            let mut start = bench(seed, 0, 0);
            let suit = give(&mut start, "thermal_suit");
            let cell = give(&mut start, "light_battery_cell");
            start.set_initial_charge(cell, 75).unwrap();
            let kit = give(&mut start, "sewing_kit");
            start.set_initial_charge(kit, 50).unwrap();
            start.place_item_by_id(BESIDE, "rag", 10).unwrap();
            let mut w = start.clone();
            w.load_tool_cell(suit, cell).unwrap();
            w.set_wear_units(suit, 4);
            (start, w, suit)
        },
        RepairOutcome::Destroyed,
    );
    assert!(w.instance(suit).is_none());
    let spilled_cell = w
        .instances()
        .find(|it| w.item_id(it.kind) == "light_battery_cell")
        .expect("spilled battery cell");
    assert_eq!(w.battery(spilled_cell.id).unwrap().charges, 75);
    reload(&start, &w);

    // 3. Running thermal_suit_on: refit while running, and destroy ejects cell.
    let (start, w, suit, _) = find_outcome(
        |seed| {
            let mut start = bench(seed, 8, 6);
            let suit = give(&mut start, "thermal_suit");
            let cell = give(&mut start, "light_battery_cell");
            start.set_initial_charge(cell, 80).unwrap();
            let kit = give(&mut start, "sewing_kit");
            start.set_initial_charge(kit, 50).unwrap();
            start.place_item_by_id(BESIDE, "rag", 10).unwrap();
            let mut w = start.clone();
            w.load_tool_cell(suit, cell).unwrap();
            let slot = w
                .item_uses()
                .into_iter()
                .find(|u| u.item == suit)
                .unwrap()
                .slot;
            w.use_item(suit, slot).unwrap();
            assert!(w.tool_running(suit));
            assert_eq!(w.item_id(w.instance(suit).unwrap().kind), "thermal_suit_on");
            (start, w, suit)
        },
        RepairOutcome::Refitted,
    );
    assert!(w.tool_running(suit));
    assert!(w.garment_adjustments(suit).unwrap().fitted);
    reload(&start, &w);

    let (start, w, suit, _) = find_outcome(
        |seed| {
            let mut start = bench(seed, 0, 0);
            let suit = give(&mut start, "thermal_suit");
            let cell = give(&mut start, "light_battery_cell");
            start.set_initial_charge(cell, 80).unwrap();
            let kit = give(&mut start, "sewing_kit");
            start.set_initial_charge(kit, 50).unwrap();
            start.place_item_by_id(BESIDE, "rag", 10).unwrap();
            let mut w = start.clone();
            w.load_tool_cell(suit, cell).unwrap();
            let slot = w
                .item_uses()
                .into_iter()
                .find(|u| u.item == suit)
                .unwrap()
                .slot;
            w.use_item(suit, slot).unwrap();
            w.set_wear_units(suit, 4);
            (start, w, suit)
        },
        RepairOutcome::Destroyed,
    );
    assert!(w.instance(suit).is_none());
    let ejected = w
        .instances()
        .find(|it| w.item_id(it.kind) == "light_battery_cell")
        .expect("ejected running battery cell");
    assert!(w.battery(ejected.id).unwrap().charges > 0);
    reload(&start, &w);
}

/// If a running `thermal_suit_on` runs out of power and reverts to
/// `thermal_suit` mid-work during a partial repair, the paused job must stay
/// valid across save/reload and finish cleanly.
#[test]
fn interrupted_repair_of_running_tool_that_reverts_stays_save_valid() {
    let recipes = data().recipe_catalog().unwrap();
    let mut start = bench(42, 8, 6);
    let suit = give(&mut start, "thermal_suit");
    let cell = give(&mut start, "light_battery_cell");
    start.set_initial_charge(cell, 2).unwrap();
    let kit = give(&mut start, "sewing_kit");
    start.set_initial_charge(kit, 50).unwrap();
    start.place_item_by_id(BESIDE, "rag", 10).unwrap();
    let mut w = start.clone();
    w.load_tool_cell(suit, cell).unwrap();
    let slot = w
        .item_uses()
        .into_iter()
        .find(|u| u.item == suit)
        .unwrap()
        .slot;
    w.use_item(suit, slot).unwrap();
    assert!(w.tool_running(suit));
    assert_eq!(w.item_id(w.instance(suit).unwrap().kind), "thermal_suit_on");

    // 900 moves = 9s > 1 charge at 120W (~8.33s), so suit reverts before 1000-move repair finishes.
    let partial = w
        .item_work_for(recipes, suit, ItemWork::Repair, 900, &Default::default())
        .unwrap();
    assert!(!partial.completed);
    assert!(!w.tool_running(suit));
    assert_eq!(w.item_id(w.instance(suit).unwrap().kind), "thermal_suit");
    let mut resumed = reload(&start, &w);
    let done = resumed.item_work(recipes, suit, ItemWork::Repair).unwrap();
    assert!(done.completed);
    reload(&start, &resumed);
}

/// Matching BN `repair_item_actor::can_repair_target` (`6643f8feb1`),
/// non-empty garments, liquid-filled containers, and loaded magazines can be
/// repaired/tailored without emptying first, spill contents if destroyed, and
/// still require emptying/unloading before dismantling (`#600`).
#[test]
fn non_empty_garments_containers_and_loaded_magazines_repair_and_spill_on_destroy() {
    let recipes = data().recipe_catalog().unwrap();

    // 1. Wearable holster garment holding non-ammo/non-filter cargo (sheath with knife).
    let (start, mut w, sheath, _) = find_outcome(
        |seed| {
            let mut start = bench(seed, 8, 6);
            let sheath = give(&mut start, "sheath");
            let knife = give(&mut start, "knife_combat");
            let kit = give(&mut start, "sewing_kit");
            start.set_initial_charge(kit, 50).unwrap();
            start.place_item_by_id(BESIDE, "leather", 10).unwrap();
            let mut w = start.clone();
            w.holster_item(sheath, knife).unwrap();
            assert!(w.holds_items(sheath));
            w.set_wear_units(sheath, 2);
            (start, w, sheath)
        },
        RepairOutcome::Repaired,
    );
    assert_eq!(w.armor_damage(sheath), Some(1));
    assert_eq!(w.nested(sheath).count(), 1);
    assert!(w.item_work(recipes, sheath, ItemWork::Dismantle).is_err());
    w = reload(&start, &w);
    assert_eq!(w.nested(sheath).count(), 1);

    // Destroying a knife-holding sheath spills the knife cleanly.
    let (start, w, sheath, _) = find_outcome(
        |seed| {
            let mut start = bench(seed, 0, 0);
            let sheath = give(&mut start, "sheath");
            let knife = give(&mut start, "knife_combat");
            let kit = give(&mut start, "sewing_kit");
            start.set_initial_charge(kit, 50).unwrap();
            start.place_item_by_id(BESIDE, "leather", 10).unwrap();
            let mut w = start.clone();
            w.holster_item(sheath, knife).unwrap();
            w.set_wear_units(sheath, 4);
            (start, w, sheath)
        },
        RepairOutcome::Destroyed,
    );
    assert!(w.instance(sheath).is_none());
    assert!(w.instances().any(|it| w.item_id(it.kind) == "knife_combat"));
    reload(&start, &w);

    // 2. Liquid-filled canteen repairs without emptying and spills liquid if destroyed.
    let water = data().item_kind("water").unwrap();
    let (start, mut w, canteen, _) = find_outcome(
        |seed| {
            let mut start = bench(seed, 6, 8);
            let canteen = give(&mut start, "canteen");
            start.add_liquid(canteen, water, 4).unwrap();
            let iron = give(&mut start, "soldering_iron");
            let cell = give(&mut start, "light_battery_cell");
            start.set_initial_charge(cell, 100).unwrap();
            start.place_item_by_id(BESIDE, "plastic_chunk", 10).unwrap();
            let mut w = start.clone();
            w.load_tool_cell(iron, cell).unwrap();
            w.set_wear_units(canteen, 2);
            assert!(w.holds_items(canteen));
            (start, w, canteen)
        },
        RepairOutcome::Repaired,
    );
    assert_eq!(w.items.batch(canteen).unwrap().1.damage, 1);
    assert_eq!(w.contents(canteen).unwrap().charges, 4);
    assert!(w.item_work(recipes, canteen, ItemWork::Dismantle).is_err());
    reload(&start, &w);

    let (start, w, canteen, _) = find_outcome(
        |seed| {
            let mut start = bench(seed, 0, 0);
            let canteen = give(&mut start, "canteen");
            start.add_liquid(canteen, water, 4).unwrap();
            let iron = give(&mut start, "soldering_iron");
            let cell = give(&mut start, "light_battery_cell");
            start.set_initial_charge(cell, 100).unwrap();
            start.place_item_by_id(BESIDE, "plastic_chunk", 10).unwrap();
            let mut w = start.clone();
            w.load_tool_cell(iron, cell).unwrap();
            w.set_wear_units(canteen, 4);
            (start, w, canteen)
        },
        RepairOutcome::Destroyed,
    );
    assert!(w.instance(canteen).is_none());
    assert!(w.instances().any(|it| it.kind == water));
    reload(&start, &w);

    // 3. Loaded magazine (wielded so it has weapon durability) repairs without
    // unloading and spills rounds if destroyed.
    let (start, w, mag, _) = find_outcome(
        |seed| {
            let mut start = bench(seed, 6, 8);
            let mag = give(&mut start, "stanag30");
            let ammo = give(&mut start, "223");
            let welder = give(&mut start, "welder");
            let cell = give(&mut start, "medium_battery_cell");
            start.set_initial_charge(cell, 200).unwrap();
            start.place_item_by_id(BESIDE, "scrap", 10).unwrap();
            let mut w = start.clone();
            w.reload_selected(mag, ammo, Some(5)).unwrap();
            w.load_tool_cell(welder, cell).unwrap();
            assert!(matches!(
                w.apply(Action::ToggleInstance(mag)),
                Outcome::Wielded(_)
            ));
            w.set_wear_units(mag, 2);
            assert!(w.items.ammo.loads.contains_key(&mag));
            (start, w, mag)
        },
        RepairOutcome::Repaired,
    );
    assert_eq!(w.items.batch(mag).unwrap().1.damage, 1);
    assert_eq!(w.items.ammo.loads[&mag].rounds, 5);
    reload(&start, &w);

    let (start, w, mag, _) = find_outcome(
        |seed| {
            let mut start = bench(seed, 0, 0);
            let mag = give(&mut start, "stanag30");
            let ammo = give(&mut start, "223");
            let welder = give(&mut start, "welder");
            let cell = give(&mut start, "medium_battery_cell");
            start.set_initial_charge(cell, 200).unwrap();
            start.place_item_by_id(BESIDE, "scrap", 10).unwrap();
            let mut w = start.clone();
            w.reload_selected(mag, ammo, Some(5)).unwrap();
            w.load_tool_cell(welder, cell).unwrap();
            assert!(matches!(
                w.apply(Action::ToggleInstance(mag)),
                Outcome::Wielded(_)
            ));
            w.set_wear_units(mag, 4);
            (start, w, mag)
        },
        RepairOutcome::Destroyed,
    );
    assert!(w.instance(mag).is_none());
    assert!(w
        .instances()
        .any(|it| w.item_id(it.kind) == "223" && w.loose_rounds(it.id) == Some(5)));
    reload(&start, &w);
}

/// Occupied animal carriers must stay rejected by repair preview, tool menu,
/// and repair execution, and a charged battery cannot power its own repair.
#[test]
fn occupied_animal_carrier_and_self_power_source_stay_rejected() {
    let recipes = data().recipe_catalog().unwrap();

    // 1. Occupied pet carrier holding a cat is rejected everywhere.
    let mut w = bench(42, 8, 8);
    w.enable_monster_tactics().unwrap();
    w.enable_advanced_tactics().unwrap();
    w.enable_lifecycle(7).unwrap();
    w.spawn_monster(BESIDE, "mon_cat").unwrap();
    w.zombies[0].timers.friendly_until = Some(6000);
    let carrier = give(&mut w, "pet_carrier");
    let iron = give(&mut w, "soldering_iron");
    let cell = give(&mut w, "light_battery_cell");
    w.set_initial_charge(cell, 100).unwrap();
    w.load_tool_cell(iron, cell).unwrap();
    w.place_item_by_id(BESIDE, "plastic_chunk", 10).unwrap();
    let slot = w
        .item_uses()
        .into_iter()
        .find(|u| u.item == carrier)
        .unwrap()
        .slot;
    w.use_item_at(carrier, slot, BESIDE).unwrap();
    assert!(w.holds_animal(carrier));
    w.set_wear_units(carrier, 2);
    assert!(w
        .repair_preview(recipes, carrier, &Default::default())
        .is_err());
    assert_eq!(w.carried_repair_tool(recipes, carrier), None);
    assert!(w.item_work(recipes, carrier, ItemWork::Repair).is_err());

    // 2. A damaged charged battery (wielded so it has weapon durability) cannot
    // power the soldering iron repairing itself, unless a separate battery powers it.
    let mut w = bench(42, 8, 8);
    let cell = give(&mut w, "light_battery_cell");
    w.set_initial_charge(cell, 100).unwrap();
    let iron = give(&mut w, "soldering_iron");
    w.place_item_by_id(BESIDE, "plastic_chunk", 10).unwrap();
    assert!(matches!(
        w.apply(Action::ToggleInstance(cell)),
        Outcome::Wielded(_)
    ));
    w.set_wear_units(cell, 2);
    let err = w
        .repair_preview(recipes, cell, &Default::default())
        .unwrap_err();
    assert!(
        err.to_string().contains("no compatible repair tool"),
        "unexpected error: {err:#}"
    );
    let spare = w.place_single_by_id(BESIDE, "light_battery_cell").unwrap();
    w.items.isolate(spare).stored_charges = Some(100);
    w.load_tool_cell(iron, spare).unwrap();
    assert!(w.repair_preview(recipes, cell, &Default::default()).is_ok());
}

/// Furniture repair tools (`f_gridsolderingiron`) must also offer filtered
/// masks and filled containers while continuing to reject occupied animal
/// carriers (`#600`).
#[test]
fn furniture_repair_offers_charged_masks_and_filled_containers_but_not_occupied_carriers() {
    let cat = data();
    let spec: MapSpec = serde_json::from_value(json!({
        "rows": ["....", ".S..", "...."],
        "fill_ter": "t_floor",
        "furniture": {"S": "f_gridsolderingiron"}
    }))
    .unwrap();
    let me = Point { x: 0, y: 1 };
    let iron = Point { x: 1, y: 1 };
    let cat_pos = Point { x: 0, y: 0 };
    let mut w = World::new(spec.build(cat).unwrap(), me).unwrap();
    w.enable_wave(Wave::CURRENT).unwrap();
    w.enable_environment(Calendar::new(0, 0, 30).unwrap(), 42)
        .unwrap();
    let mut profile = CharacterProfile::valley(Survivor::new(cat), 0);
    profile.skills.insert("fabrication".into(), 6);
    w.set_survivor(profile.survivor(cat)).unwrap();
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_monster_tactics().unwrap();
    w.enable_advanced_tactics().unwrap();
    w.enable_lifecycle(7).unwrap();
    w.enable_training(&profile).unwrap();
    w.enable_repair_outcomes(42).unwrap();
    w.enable_tailoring_adjustments().unwrap();

    let mask = give(&mut w, "mask_bunker");
    assert_eq!(w.tool_charges(mask), Some(100));
    let canteen = give(&mut w, "canteen");
    let water = cat.item_kind("water").unwrap();
    w.add_liquid(canteen, water, 4).unwrap();
    w.set_wear_units(canteen, 2);

    w.spawn_monster(cat_pos, "mon_cat").unwrap();
    w.zombies[0].timers.friendly_until = Some(6000);
    let carrier = give(&mut w, "pet_carrier");
    let slot = w
        .item_uses()
        .into_iter()
        .find(|u| u.item == carrier)
        .unwrap()
        .slot;
    w.use_item_at(carrier, slot, cat_pos).unwrap();
    w.set_wear_units(carrier, 2);

    let offers = w.furniture_repairs(iron);
    assert!(
        offers
            .iter()
            .any(|(tool, id)| tool == "fake_gridsolderingiron" && *id == mask),
        "expected charged mask_bunker in furniture offers: {offers:?}"
    );
    assert!(
        offers
            .iter()
            .any(|(tool, id)| tool == "fake_gridsolderingiron" && *id == canteen),
        "expected filled canteen in furniture offers: {offers:?}"
    );
    assert!(
        !offers.iter().any(|(_, id)| *id == carrier),
        "occupied pet_carrier must not be offered for furniture repair: {offers:?}"
    );
}
