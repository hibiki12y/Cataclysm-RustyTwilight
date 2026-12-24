//! Real BN workshop records, physical copies and fresh-world restores.
use super::*;
use crt_core::{
    character::CharacterProfile,
    crafting::{ItemWork, RepairOutcome},
    Survivor,
};
use serde_json::Value;

fn bench(seed: u64, skill: u8) -> World<'static> {
    let (data, _) = data();
    let mut w = fresh(data, "t_floor");
    let mut profile = CharacterProfile::valley(Survivor::new(data), 0);
    profile.skills.insert("fabrication".into(), skill);
    w.set_survivor(profile.survivor(data)).unwrap();
    w.enable_training(&profile).unwrap();
    w.enable_repair_outcomes(seed).unwrap();
    w
}
fn worn(seed: u64, skill: u8, wear: u32) -> (World<'static>, u64, u64) {
    let mut w = bench(seed, skill);
    let bat = w.give_starting_item(Item::Bat).unwrap();
    let kit = w.place_single_by_id(pos(1), "misc_repairkit").unwrap();
    w.set_initial_charge(kit, 50).unwrap();
    w.place_item_by_id(pos(1), "splinter", 6).unwrap();
    for _ in 0..wear {
        assert_eq!(w.damage_weapon(bat), Some(false));
    }
    (w, bat, kit)
}
fn resume(original: &World<'static>, w: &World) -> World<'static> {
    let mut new = original.clone();
    new.restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(bytes(&new), bytes(w));
    new
}
fn refuse(original: &World, mut state: Value, path: &str, bad: Value) {
    *state
        .pointer_mut(path)
        .unwrap_or_else(|| panic!("missing {path}")) = bad;
    let mut new = original.clone();
    let old = bytes(&new);
    assert!(
        new.restore_snapshot(&serde_json::from_value(state).unwrap(), |_| unreachable!())
            .is_err(),
        "{path}"
    );
    assert_eq!(bytes(&new), old);
}

/// Exercise all four outcomes with the loaded kit. Only a completed
/// success uses wood, and the last damage step removes just the chosen copy.
#[test]
fn repair_spends_power_per_roll_and_material_only_on_success() {
    let (_, recipes) = data();
    for (seed, skill, damage, result, after) in [
        (42, 0, 2, RepairOutcome::Unchanged, Some(2)),
        (61, 6, 2, RepairOutcome::Repaired, Some(1)),
        (25, 0, 2, RepairOutcome::Damaged, Some(3)),
        (25, 0, 4, RepairOutcome::Destroyed, None),
    ] {
        let (mut w, bat, kit) = worn(seed, skill, damage);
        let spare = w.give_starting_item(Item::Bat).unwrap();
        let start = w.clone();
        let preview = w.repair_preview(recipes, bat, &Default::default()).unwrap();
        assert_eq!(
            (
                preview.tool.as_str(),
                preview.material.as_str(),
                preview.needed
            ),
            ("misc_repairkit", "splinter", 1)
        );
        if damage == 2 {
            assert_eq!(
                (preview.success, preview.damage),
                if skill == 0 { (0, 540) } else { (1800, 0) }
            );
        }
        assert_eq!(bytes(&start), bytes(&w));
        let report = w.item_work(recipes, bat, ItemWork::Repair).unwrap();
        let r = report.repair.unwrap();
        assert_eq!(
            (r.chance, r.outcome, r.before, r.after),
            (preview, result, damage, after)
        );
        assert_eq!((report.moves, w.tool_charges(kit)), (1000, Some(45)));
        assert_eq!(
            report.consumption.components.len(),
            usize::from(result == RepairOutcome::Repaired)
        );
        assert_eq!(w.weapon_condition(bat).map(|v| v.damage), after);
        assert_eq!(w.weapon_condition(spare).unwrap().damage, 0);
        resume(&start, &w);
    }
}

/// Split a repair one move before its roll. Reloading, an invalid tool
/// request and several previews cannot consume charges or change the draw.
#[test]
fn partial_repair_rechecks_resources_and_preserves_the_roll() {
    let (_, recipes) = data();
    let (start, bat, kit) = worn(61, 6, 2);
    let mut full = start.clone();
    full.item_work(recipes, bat, ItemWork::Repair).unwrap();
    let mut partial = start.clone();
    let first = partial
        .item_work_for(recipes, bat, ItemWork::Repair, 999, &Default::default())
        .unwrap();
    assert_eq!(
        (first.moves, first.remaining, first.completed),
        (999, Some(1), false)
    );
    assert!(first.consumption.components.is_empty() && first.consumption.tools.is_empty());
    assert_eq!(partial.tool_charges(kit), Some(50));
    let saved: Value = serde_json::from_slice(&bytes(&partial)).unwrap();
    for (path, bad) in [
        ("/inventory/workshop/job/worked", json!(1000)),
        ("/inventory/workshop/job/total", json!(1001)),
        ("/inventory/workshop/job/item", json!(kit)),
        ("/inventory/workshop/attempts", json!(1)),
        ("/inventory/workshop/attempts", json!(1000)),
        ("/inventory/workshop/seed", json!(1)),
        ("/inventory/workshop/rules", json!(0)),
        ("/inventory/workshop", Value::Null),
    ] {
        refuse(&start, saved.clone(), path, bad);
    }
    let mut partial = resume(&start, &partial);
    let before = bytes(&partial);
    assert!(partial.item_work(recipes, kit, ItemWork::Repair).is_err());
    partial
        .repair_preview(recipes, bat, &Default::default())
        .unwrap();
    assert_eq!(bytes(&partial), before);
    let end = partial.item_work(recipes, bat, ItemWork::Repair).unwrap();
    assert_eq!(end.moves, 1);
    assert_eq!(bytes(&partial), bytes(&full));
}

/// Make two leather garments using the second allowed material. The actual
/// hide must survive the craft and a second save halfway through disassembly.
#[test]
fn alternative_recipe_and_paid_disassembly_survive_a_reload() {
    let (_, recipes) = data();
    let mut start = bench(42, 0);
    start.place_item_by_id(pos(1), "cured_hide", 4).unwrap();
    let mut w = start.clone();
    let report = w.craft(recipes, "loincloth_leather", 2).unwrap();
    assert_eq!(report.produced.len(), 2);
    let id = report.produced[0];
    assert_eq!(w.crafted_from(id), Some("loincloth_leather"));
    let saved: Value = serde_json::from_slice(&bytes(&w)).unwrap();
    let records = saved["zones"][0]["ground"].as_array().unwrap();
    let i = records
        .iter()
        .position(|r| r["object"]["id"] == id)
        .unwrap();
    let root = format!("/zones/0/ground/{i}/object/provenance");
    for (path, bad) in [
        ("recipe", json!("bwirebat")),
        ("parts/0/0/kind", json!("gold")),
        ("parts/0/0/count", json!(9)),
        ("parts/0/0/damage", json!(100)),
    ] {
        refuse(&start, saved.clone(), &format!("{root}/{path}"), bad);
    }
    let mut w = resume(&start, &w);
    let first = w
        .item_work_for(recipes, id, ItemWork::Dismantle, 100, &Default::default())
        .unwrap();
    assert_eq!(first.remaining, Some(17900));
    assert!(first.produced.is_empty() && w.instance(id).is_some());
    let mut w = resume(&start, &w);
    for target in report.produced {
        let done = w.item_work(recipes, target, ItemWork::Dismantle).unwrap();
        assert_eq!(done.moves, if target == id { 17900 } else { 18000 });
        assert!(done.recovery.unwrap().from_craft);
        assert_eq!(done.produced.len(), 2);
        for part in done.produced {
            assert_eq!(w.item_id(w.instance(part).unwrap().kind), "cured_hide");
        }
        assert!(w.instance(target).is_none() && w.crafted_from(target).is_none());
    }
    resume(&start, &w);
}

/// The original batch assignment associates each bat with its own wear.
/// Check both outputs in reverse order and reject any identity reuse.
#[test]
fn recovered_bats_remain_damaged_and_distinct() {
    let (_, recipes) = data();
    let mut start = bench(42, 0);
    for damage in [1, 3] {
        let id = start.give_starting_item(Item::Bat).unwrap();
        for _ in 0..damage {
            assert_eq!(start.damage_weapon(id), Some(false));
        }
    }
    start.place_item_by_id(pos(1), "wire_barbed", 2).unwrap();
    let mut w = start.clone();
    let products = w.craft(recipes, "bwirebat", 2).unwrap().produced;
    assert_eq!(products.len(), 2);
    let mut w = resume(&start, &w);
    for i in [1, 0] {
        let dropped = w
            .item_work(recipes, products[i], ItemWork::Dismantle)
            .unwrap();
        let bat = dropped
            .produced
            .iter()
            .find_map(|&id| w.instance(id).filter(|p| p.kind == Item::Bat))
            .unwrap();
        assert!(bat.id > products[1]);
        assert_eq!(w.weapon_condition(bat.id).unwrap().damage, [1, 3][i]);
    }
    resume(&start, &w);
}

/// A charged kit must stay intact. Empty the same type and compare the
/// skill losses of two survivors, then isolate a worn bat's damage roll.
#[test]
fn skill_damage_and_loaded_tools_use_distinct_recovery_rules() {
    let (data, recipes) = data();
    for skill in [0, 6] {
        let mut w = bench(4, skill);
        let kit = w.place_single_by_id(pos(1), "misc_repairkit").unwrap();
        w.set_initial_charge(kit, 50).unwrap();
        let old = bytes(&w);
        assert!(w.item_work(recipes, kit, ItemWork::Dismantle).is_err());
        assert_eq!(bytes(&w), old);
        w.set_initial_charge(kit, 0).unwrap();
        let report = w.item_work(recipes, kit, ItemWork::Dismantle).unwrap();
        let recovery = report.recovery.unwrap();
        assert!(!recovery.from_craft);
        assert_eq!(recovery.lost_to_damage, 0);
        assert_eq!(recovery.lost_to_skill, u32::from(skill == 0));
        assert_eq!(report.produced.len(), if skill == 0 { 2 } else { 3 });
    }

    let mut w = bench(0, 0);
    let id = w
        .give_starting_item(data.item_kind("bwirebat").unwrap())
        .unwrap();
    assert_eq!(w.damage_weapon(id), Some(false));
    let report = w.item_work(recipes, id, ItemWork::Dismantle).unwrap();
    let recovery = report.recovery.unwrap();
    assert_eq!((recovery.lost_to_damage, recovery.lost_to_skill), (1, 0));
    assert_eq!(report.produced.len(), 1);
    assert_eq!(
        w.item_id(w.instance(report.produced[0]).unwrap().kind),
        "wire_barbed"
    );
}

/// The knife uses a hand-made spike and unrecoverable duct tape.
/// Save both stages, then only the spike should unwind into steel.
#[test]
fn nested_recipes_keep_the_spike_but_never_refund_the_tape() {
    let (_, recipes) = data();
    let mut start = bench(42, 0);
    start.place_single_by_id(pos(1), "steel_chunk").unwrap();
    start.place_single_by_id(pos(1), "hammer").unwrap();
    let tape = start.place_single_by_id(pos(1), "duct_tape").unwrap();
    let mut w = start.clone();
    let spike = w.craft(recipes, "spike", 1).unwrap().produced[0];
    assert_eq!(w.crafted_from(spike), Some("spike"));
    let knife = w.craft(recipes, "makeshift_knife", 1).unwrap().produced[0];
    assert_eq!(w.pack_charges(tape), Some(150));
    let mut w = resume(&start, &w);
    let pieces = w.item_work(recipes, knife, ItemWork::Dismantle).unwrap();
    assert_eq!(pieces.produced.len(), 1);
    assert_eq!(w.crafted_from(pieces.produced[0]), Some("spike"));
    assert_eq!(w.pack_charges(tape), Some(150));
    let mut w = resume(&start, &w);
    let steel = w
        .item_work(recipes, pieces.produced[0], ItemWork::Dismantle)
        .unwrap();
    assert_eq!(steel.produced.len(), 1);
    assert_eq!(
        w.item_id(w.instance(steel.produced[0]).unwrap().kind),
        "steel_chunk"
    );
    resume(&start, &w);
}

#[path = "tailoring.rs"]
mod tailoring;
#[path = "weapons.rs"]
mod weapons;
