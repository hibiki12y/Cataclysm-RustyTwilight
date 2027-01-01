//! BN character_functions.cpp:314-357, character.cpp:11336-11396.
use super::*;
use crate::{vehicles::VehicleCatalog, Calendar, Catalog, Direction, MapSpec, Survivor, Wave};
use serde_json::json;
use std::sync::OnceLock;

fn catalog() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(super::tests::catalog)
}

fn game(wave: Wave, parts: &VehicleCatalog) -> World<'static> {
    let spec: MapSpec = serde_json::from_value(json!({
        "rows": vec![".".repeat(24); 24], "fill_ter": "t_floor"
    }))
    .unwrap();
    let mut w = World::new(spec.build(catalog()).unwrap(), Point { x: 1, y: 1 }).unwrap();
    w.enable_wave(wave).unwrap();
    w.set_survivor(Survivor::new(catalog())).unwrap();
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_needs().unwrap();
    w.enable_disease_progression().unwrap();
    w.enable_parasites().unwrap();
    let now = Calendar::new(0, 0, 14).unwrap();
    w.enable_environment(now, 42).unwrap();
    w.enable_food_temperature().unwrap();
    w.enable_vehicles(parts, now).unwrap();
    w.enable_vehicle_refrigeration().unwrap();
    w
}

fn rv(wave: Wave) -> World<'static> {
    let mut w = game(wave, catalog().vehicle_catalog().unwrap());
    w.spawn_vehicle("rv", Point { x: 12, y: 12 }, Direction::East, 100)
        .unwrap();
    w
}

fn stand_on(w: &mut World<'_>, name: &str) -> usize {
    let v = w.vehicle(1).unwrap();
    let i = v.parts.iter().position(|p| p.part == name).unwrap();
    w.player = v.position(v.parts[i].offset).unwrap();
    assert!(w.vehicle_at(w.player).is_some());
    i
}

/// A seat and a bed must not act like bare frames. Check an actual RV, including
/// the bare sleeper's one-point bonus, then break the bed and compare the aisle.
#[test]
fn the_part_under_the_sleeper_sets_comfort_and_warmth() {
    let mut w = rv(Wave::CURRENT);
    stand_on(&mut w, "seat");
    assert_eq!((w.comfort_sum(), w.bed_warmth()), (3, 200));
    assert_eq!(w.sleep_comfort(), Comfort::Slight);
    let bed = stand_on(&mut w, "bed");
    assert_eq!((w.comfort_sum(), w.bed_warmth()), (5, 800));
    assert_eq!(w.sleep_comfort(), Comfort::Comfortable);
    assert_eq!(w.bedding_bonus(), 20);
    w.vehicle_mut(1).parts[bed].hp = 0;
    assert_eq!((w.comfort_sum(), w.bed_warmth()), (-7, -2000));
    // lit_aisle_vertical inherits BOARDABLE from lit_aisle_horizontal.
    // Its intact floor has neither padding nor the bare-frame penalty.
    stand_on(&mut w, "lit_aisle_vertical");
    assert_eq!((w.comfort_sum(), w.bed_warmth()), (1, 0));
}

/// Sleep aids in the occupied hold replace those on the ground. Put one blanket
/// on each surface and a pillow elsewhere, then reload to verify physical ids.
#[test]
fn only_bedding_in_the_same_hold_keeps_the_survivor_warm() {
    let mut w = rv(Wave::CURRENT);
    let seat = stand_on(&mut w, "seat");
    let pillow = w
        .give_starting_item(catalog().item_kind("pillow").unwrap())
        .unwrap();
    w.put_in_hold(pillow, 1, seat).unwrap();
    let bed = stand_on(&mut w, "bed");
    // A hold containing only ordinary cargo must still fall back to the
    // sleep aid on the ground, without adding the ground item's warmth.
    let rock = w
        .give_starting_item(catalog().item_kind("rock").unwrap())
        .unwrap();
    w.put_in_hold(rock, 1, bed).unwrap();
    let blanket = catalog().item_kind("blanket").unwrap();
    w.place_ground_stack(w.player, blanket, 1).unwrap();
    assert_eq!((w.comfort_sum(), w.bed_warmth()), (7, 800));
    let id = w.give_starting_item(blanket).unwrap();
    w.put_in_hold(id, 1, bed).unwrap();
    assert_eq!((w.comfort_sum(), w.bed_warmth()), (7, 6800));
    let save = w.snapshot().unwrap();
    let mut restored = game(Wave::CURRENT, catalog().vehicle_catalog().unwrap());
    restored
        .restore_snapshot(&save, |_| unreachable!())
        .unwrap();
    assert_eq!((restored.comfort_sum(), restored.bed_warmth()), (7, 6800));
    assert_eq!(restored.cargo_item(id).unwrap().kind, blanket);
}

/// Old vehicle campaigns used a neutral surface and floor clothing. Reopen
/// that setup with a blanket under the RV and verify both old values survive.
#[test]
fn old_sleep_rules_keep_a_neutral_vehicle_and_ground_bedding() {
    let wave = Wave::of_release("0.282.0").unwrap();
    let mut w = rv(wave);
    stand_on(&mut w, "bed");
    w.place_ground_stack(w.player, catalog().item_kind("blanket").unwrap(), 1)
        .unwrap();
    assert_eq!((w.comfort_sum(), w.bed_warmth()), (3, 6000));
    let mut restored = game(wave, catalog().vehicle_catalog().unwrap());
    restored
        .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!((restored.comfort_sum(), restored.bed_warmth()), (3, 6000));
}

fn cot(comfort: i32, warmth: serde_json::Value) -> VehicleCatalog {
    let records = json!([
        {"type":"vehicle_part","id":"frame","item":"steel_chunk","location":"structure",
            "durability":100,"flags":["MOUNTABLE","INITIAL_PART"]},
        {"type":"vehicle_part","abstract":"base_cot","item":"mattress","location":"center",
            "durability":50,"flags":["BOARDABLE"],"comfort":comfort,"floor_bedding_warmth":warmth},
        {"type":"vehicle_part","id":"raised","copy-from":"base_cot",
            "relative":{"comfort":1},"proportional":{"floor_bedding_warmth":1.5}},
        {"type":"vehicle_part","id":"padded","copy-from":"raised"},
        {"type":"vehicle","id":"cart","name":"cart",
            "parts":[{"x":0,"y":0,"parts":["frame","padded"]}]}
    ]);
    VehicleCatalog::from_json(&records.to_string()).unwrap()
}

/// A mod's relative comfort and scaled insulation apply once across two
/// copies. Reload against each edited field to ensure only new games bind it.
#[test]
fn inherited_bedding_is_bound_to_new_vehicle_saves() {
    let original = cot(3, json!(500));
    let old = Wave::of_release("0.282.0").unwrap();
    for wave in [old, Wave::CURRENT] {
        let mut w = game(wave, &original);
        w.spawn_vehicle("cart", Point { x: 4, y: 4 }, Direction::East, 0)
            .unwrap();
        stand_on(&mut w, "padded");
        let expected = if wave == old { (1, 0) } else { (5, 750) };
        assert_eq!((w.comfort_sum(), w.bed_warmth()), expected);
        let saved = w.snapshot().unwrap();
        game(wave, &original)
            .restore_snapshot(&saved, |_| unreachable!())
            .unwrap();
        for changed in [cot(4, json!(500)), cot(3, json!(600))] {
            let result = game(wave, &changed).restore_snapshot(&saved, |_| unreachable!());
            if wave == old {
                result.unwrap();
            } else {
                assert!(
                    format!("{:#}", result.unwrap_err()).contains("invalid vehicle data or zones")
                );
            }
        }
    }
}

/// A malformed inherited value must not silently become zero. Start a fleet
/// with invalid bedding using both current and legacy vehicle rules.
#[test]
fn only_campaigns_using_vehicle_bedding_require_numeric_warmth() {
    let start = |wave| {
        let map: MapSpec =
            serde_json::from_value(json!({"rows":["."],"fill_ter":"t_floor"})).unwrap();
        let mut w = World::new(map.build(catalog()).unwrap(), Point { x: 0, y: 0 }).unwrap();
        w.enable_wave(wave).unwrap();
        w.enable_vehicles(&cot(1, json!("warm")), Calendar::new(0, 0, 14).unwrap())
    };
    start(Wave::of_release("0.282.0").unwrap()).unwrap();
    assert!(start(Wave::CURRENT)
        .unwrap_err()
        .to_string()
        .contains("invalid vehicle bedding"));
}
