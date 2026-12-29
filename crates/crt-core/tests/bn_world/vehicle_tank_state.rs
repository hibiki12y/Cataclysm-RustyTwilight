//! Reduced BN records use the turn, fill and age of the native 600-second
//! checkpoint. A vehicle's cargo switch is distinct from a tank switch.
use super::*;
use crt_core::{vehicles::TankLiquid, FoodStorage};

const START: u64 = 7_905_600;

fn row() -> Value {
    let vehicle = |x, cooled: bool| {
        let (tank, base) = if cooled {
            ("fridgetank", "fridgetank")
        } else {
            ("tank_small", "jerrycan")
        };
        let mut parts = vec![
            json!({"id":"frame_vertical","mount_dx":0,"mount_dy":0,"base":{"typeid":"frame"}}),
            json!({"id":tank,"mount_dx":0,"mount_dy":0,"enabled":cooled,"base":{"typeid":base,
                "contents":{"items":[{"typeid":"milk","charges":12,"active":true,"rot":90,"last_rot_check":START}]}}}),
            json!({"id":"storage_battery","mount_dx":0,"mount_dy":0,
                    "base":{"typeid":"storage_battery","contents":{"items":[{"typeid":"battery","charges":100}]}}}),
        ];
        if !cooled {
            // The ordinary tank and the battery both occupy fuel_source.
            parts[2]["mount_dy"] = json!(1);
            parts.push(
                json!({"id":"frame_vertical","mount_dx":0,"mount_dy":1,"base":{"typeid":"frame"}}),
            );
            parts.push(json!({"id":"minifreezer","mount_dx":0,"mount_dy":0,"enabled":true,"base":{"typeid":"minifreezer"}}));
        }
        json!({"type":"none","faceDir":0,"posx":x,"posy":5,"parts":parts})
    };
    json!([{"version":30,"coordinates":[-1,-1,0],"terrain":[["t_floor",144]],
        "vehicles":[vehicle(6,false),vehicle(8,true)]}])
}

fn source(input: Value) -> Files {
    let files = Files::new();
    files.write("test.sav",json!({"turn":START+600,"player":{
        "id":1,"name":"Mechanic","abs_pos":[-7,-7,0],"str_max":8,"dex_max":8,"int_max":8,"per_max":8,
        "stamina":8000,"active_missions":[7]
    }}));
    files.map(&input);
    files
}

fn game(save: &BnSave, enabled: bool) -> anyhow::Result<World<'static>> {
    let mut w = save.build_nearby(data())?;
    w.import_bn_save(save)?;
    w.enable_environment(save.calendar(), 81)?;
    w.enable_food_temperature()?;
    w.enable_vehicles(data().vehicle_catalog()?, save.calendar())?;
    w.enable_vehicle_assembly()?;
    w.enable_vehicle_refrigeration()?;
    w.enable_compartment_cooling()?;
    w.enable_vehicle_cables()?;
    if enabled {
        w.enable_tank_liquids()?;
    }
    save.populate_nearby(&mut w)?;
    Ok(w)
}

fn resume(save: &BnSave, w: &World) -> World<'static> {
    let snapshot = serde_json::to_vec(&w.snapshot().unwrap()).unwrap();
    let mut next = game(save, true).unwrap();
    next.restore_snapshot(
        &serde_json::from_slice(&snapshot).unwrap(),
        |_| unreachable!(),
    )
    .unwrap();
    assert_eq!(
        snapshot,
        serde_json::to_vec(&next.snapshot().unwrap()).unwrap()
    );
    next
}

fn liquid(w: &World, id: u32) -> TankLiquid {
    w.vehicle(id).unwrap().parts[1].liquid.unwrap()
}

/// Resume one move before the first check. The ordinary tank must ignore
/// its neighboring freezer and the refrigerated tank must pay its own draw.
#[test]
fn vehicle_tank_clock_and_power_cross_the_native_check_together() {
    let files = source(row());
    let encoded = serde_json::to_vec(&files.load().unwrap()).unwrap();
    drop(files);
    let save: BnSave = serde_json::from_slice(&encoded).unwrap();
    assert!(save.has_tank_liquids());
    assert!(game(&save, false).is_err());
    let mut w = game(&save, true).unwrap();
    assert_eq!(w.tank_turn(), START + 600);
    let ambient = w.tank_temperature(1, 1).unwrap();
    let fridge = w.tank_temperature(2, 1).unwrap();
    assert_eq!(ambient.storage, FoodStorage::Ambient);
    assert_eq!(fridge.storage, FoodStorage::Fridge);
    assert!(fridge.temperature_c <= 2);
    w.advance_time(99).unwrap();
    for id in [1, 2] {
        assert_eq!(
            liquid(&w, id),
            TankLiquid {
                marks: Default::default(),
                rot_seconds: 90,
                poison: 0,
                last_rot_check: START
            }
        );
    }
    let mut w = resume(&save, &w);
    w.advance_time(1).unwrap();
    for (id, temp, joules) in [(1, ambient, 45), (2, fridge, 30)] {
        assert_eq!(
            liquid(&w, id),
            TankLiquid {
                marks: Default::default(),
                rot_seconds: 90 + u64::from(temp.rot_per_hour) * 601 / 3600,
                last_rot_check: START + 601,
                poison: 0
            }
        );
        assert_eq!(w.vehicle(id).unwrap().battery_j, 100_000 - joules);
    }
    resume(&save, &w);
}

/// Stable water can carry an old BN clock without becoming perishable.
/// Preserve the separate poison strength while rejecting forged sources.
#[test]
fn vehicle_tank_keeps_water_poison_and_rejects_unsafe_values() {
    let mut input = row();
    let raw = "/0/vehicles/0/parts/1/base/contents/items/0";
    *input.pointer_mut(raw).unwrap() = json!({"typeid":"water","charges":12,"poison":4});
    input[0]["vehicles"][1]["parts"][1]["base"]["contents"]["items"][0] =
        json!({"typeid":"water_clean","charges":12,"rot":3980405,"last_rot_check":START});
    let files = source(input.clone());
    let save = files.load().unwrap();
    let w = game(&save, true).unwrap();
    assert_eq!(liquid(&w, 1).poison, 4);
    assert_eq!(liquid(&w, 2).rot_seconds, 3980405);
    assert_eq!(liquid(&resume(&save, &w), 1).poison, 4);
    for (key, value) in [
        ("poison", json!(-1)),
        ("rot", json!(-1)),
        ("last_rot_check", json!(START + 601)),
        ("item_tags", json!(["NO_INGEST"])),
        ("charges", json!(1000000)),
    ] {
        let mut invalid = input.clone();
        invalid.pointer_mut(raw).unwrap()[key] = value;
        files.map(&invalid);
        assert!(files.load().is_err(), "{key}");
    }
}

/// BN gives food of the first days up to 20 % of its shelf life as a bonus
/// and saves it as a negative rot, also for the milk of a tank truck. Load
/// such milk: the world must open, and the milk must be fresh.
#[test]
fn vehicle_tank_opens_milk_with_a_freshness_bonus() {
    let mut input = row();
    let raw = "/0/vehicles/0/parts/1/base/contents/items/0/rot";
    *input.pointer_mut(raw).unwrap() = json!(-90);
    let save = source(input).load().unwrap();
    let w = game(&save, true).unwrap();
    assert_eq!(w.vehicle(1).unwrap().parts[1].charges, 12);
    assert_eq!(liquid(&w, 1).rot_seconds, 0);
    assert_eq!(liquid(&w, 2).rot_seconds, 90);
    resume(&save, &w);
}

/// Change persisted clocks, quantities and switches at the source and
/// snapshot boundaries. Never accept a tank clock on a battery mount.
#[test]
fn vehicle_tank_rejects_missing_or_forged_liquid_records() {
    let save = source(row()).load().unwrap();
    let original = game(&save, true).unwrap();
    let before = serde_json::to_value(original.snapshot().unwrap()).unwrap();
    let p = "/vehicles/vehicles/0/parts/1";
    for (key, value) in [
        ("charges", json!(9)),
        ("liquid/rot_seconds", json!(0)),
        ("liquid/last_rot_check", json!(START + 601)),
        ("liquid/poison", json!(2)),
    ] {
        let mut forged = before.clone();
        *forged.pointer_mut(&format!("{p}/{key}")).unwrap() = value;
        let mut copy = original.clone();
        assert!(
            copy.restore_snapshot(&serde_json::from_value(forged).unwrap(), |_| unreachable!())
                .is_err(),
            "{key}"
        );
        assert_eq!(
            serde_json::to_value(copy.snapshot().unwrap()).unwrap(),
            before
        );
    }
    let mut missing = before.clone();
    missing
        .pointer_mut(p)
        .unwrap()
        .as_object_mut()
        .unwrap()
        .remove("liquid");
    assert!(original
        .clone()
        .restore_snapshot(
            &serde_json::from_value(missing).unwrap(),
            |_| unreachable!()
        )
        .is_err());
    let mut raw = serde_json::to_value(&save).unwrap();
    raw["nearby"]["fleet"][1]["tank_cooling"] = json!([2]);
    let invalid: BnSave = serde_json::from_value(raw).unwrap();
    assert!(game(&invalid, true).is_err());
}

/// Existing gasoline-only campaigns omit tank metadata. A newer world
/// must preserve the same 12 charges without inventing a food timer.
#[test]
fn vehicle_tank_legacy_fuel_keeps_its_shape_and_rule_boundary() {
    let mut input = row();
    input[0]["vehicles"].as_array_mut().unwrap().pop();
    input[0]["vehicles"][0]["parts"][1]["base"]["contents"]["items"][0] =
        json!({"typeid":"gasoline","charges":12});
    let save = source(input.clone()).load().unwrap();
    assert!(!save.has_tank_liquids());
    // BN can write the default zero clock explicitly on non-food fuel.
    let path = "/0/vehicles/0/parts/1/base/contents/items/0";
    input.pointer_mut(path).unwrap()["last_rot_check"] = json!(0);
    let with_zero = source(input.clone()).load().unwrap();
    assert_eq!(
        serde_json::to_value(&save).unwrap(),
        serde_json::to_value(with_zero).unwrap()
    );
    for key in ["last_rot_check", "rot", "poison"] {
        let mut forged = input.clone();
        forged.pointer_mut(path).unwrap()[key] = json!(1);
        assert!(source(forged).load().is_err(), "{key}");
    }
    let legacy = game(&save, false).unwrap();
    let value = serde_json::to_value(legacy.snapshot().unwrap()).unwrap();
    assert!(value["vehicles"].get("tank_liquids").is_none());
    assert!(value["vehicles"]["vehicles"][0]["parts"][1]
        .get("liquid")
        .is_none());
    let mut w = game(&save, true).unwrap();
    assert_eq!(w.vehicle(1).unwrap().fuel("gasoline"), 12);
    assert!(w
        .restore_snapshot(&legacy.snapshot().unwrap(), |_| unreachable!())
        .is_err());
    assert!(resume(&save, &w).vehicle(1).unwrap().parts[1]
        .liquid
        .is_none());
}

/// A one-kJ battery cools this 30 W tank for the first 34 seconds.
/// The check on the first second must see the old switch even when
/// a single wait finishes with an empty battery on a hot submap.
#[test]
fn vehicle_tank_check_before_a_blackout_uses_the_powered_rate() {
    let mut input = row();
    input[0]["temperature"] = json!(150);
    input[0]["vehicles"][1]["parts"][2]["base"]["contents"]["items"][0]["charges"] = json!(1);
    let files = source(input);
    edit_native(&files, "test.sav", |s| {
        s["player"]["active_missions"] = json!([])
    });
    edit_native(&files, "master.gsav", |m| m["active_missions"] = json!([]));
    edit_native(&files, "o.-1.-1", |o| o["npcs"] = json!([]));
    let save = files.load().unwrap();
    let mut w = game(&save, true).unwrap();
    w.enable_senses(save.calendar()).unwrap();
    w.enable_layered_floors(None).unwrap();
    let cold = w.tank_temperature(2, 1).unwrap();
    let hot = w.tank_temperature(1, 1).unwrap();
    assert_eq!((cold.storage, cold.temperature_c), (FoodStorage::Fridge, 2));
    assert!(hot.temperature_c > 40);
    let mut split = w.clone();
    split.advance_time(100).unwrap();
    split.advance_time(3400).unwrap();
    w.advance_time(3500).unwrap();
    assert!(w.vehicle(2).unwrap().cooling_parts.is_empty());
    assert_eq!(w.vehicle(2).unwrap().battery_j, 0);
    assert_eq!(liquid(&w, 2), liquid(&split, 2));
    assert_eq!(
        liquid(&w, 2).rot_seconds,
        90 + 601 * u64::from(cold.rot_per_hour) / 3600
    );
    assert_eq!(
        liquid(&w, 1).rot_seconds,
        90 + 601 * u64::from(hot.rot_per_hour) / 3600
    );
    assert_eq!(
        w.tank_temperature(2, 1).unwrap().storage,
        FoodStorage::Ambient
    );
}

/// BN defines sewage as AMMO. A strength-seven sample must survive the
/// tank and checkpoint without passing through the edible food lookup.
#[test]
fn vehicle_tank_keeps_nonfood_sewage_poison() {
    let mut input = row();
    input[0]["vehicles"][0]["parts"][1]["base"]["contents"]["items"][0] =
        json!({"typeid":"water_sewage","charges":12,"poison":7});
    let files = source(input.clone());
    let save = files.load().unwrap();
    let w = game(&save, true).unwrap();
    assert_eq!(w.vehicle(1).unwrap().fuel("water_sewage"), 12);
    assert_eq!(liquid(&resume(&save, &w), 1).poison, 7);
    let mut invalid = input.clone();
    invalid[0]["vehicles"][0]["parts"][1]["base"]["contents"]["items"][0]["rot"] = json!(100);
    files.map(&invalid);
    assert!(files.load().is_err(), "rot");
}

/// A valid replacement chassis alone cannot prove that a checkpoint
/// still contains the original tank. Try removing the last mount and
/// separately turning off an otherwise legal refrigerated tank at turn zero.
#[test]
fn vehicle_tank_initial_mount_and_switch_must_match_the_native_vehicle() {
    let mut input = row();
    input[0]["vehicles"][1]["parts"]
        .as_array_mut()
        .unwrap()
        .swap(1, 2);
    let save = source(input).load().unwrap();
    let w = game(&save, true).unwrap();
    let before = serde_json::to_value(w.snapshot().unwrap()).unwrap();
    for remove in [false, true] {
        let mut altered = before.clone();
        let v = &mut altered["vehicles"]["vehicles"][1];
        assert_eq!(v["cooling_parts"], json!([2]));
        v.as_object_mut().unwrap().remove("cooling_parts");
        if remove {
            v["parts"].as_array_mut().unwrap().pop();
        }
        let mut next = w.clone();
        assert!(next
            .restore_snapshot(
                &serde_json::from_value(altered).unwrap(),
                |_| unreachable!()
            )
            .is_err());
        assert_eq!(
            serde_json::to_value(next.snapshot().unwrap()).unwrap(),
            before
        );
    }
}

/// An imported overdue check survives a fraction of the first turn. Once
/// the first full second passes, restoring that old clock would age twice.
#[test]
fn vehicle_tank_stale_check_after_first_second_is_rejected() {
    let mut input = row();
    let origin = START - 300;
    input[0]["vehicles"][0]["parts"][1]["base"]["contents"]["items"][0]["last_rot_check"] =
        json!(origin);
    let save = source(input).load().unwrap();
    let initial = game(&save, true).unwrap();
    let mut w = initial.clone();
    w.advance_time(99).unwrap();
    let mut w = resume(&save, &w);
    assert_eq!(liquid(&w, 1).last_rot_check, origin);
    w.advance_time(1).unwrap();
    assert_eq!(liquid(&w, 1).last_rot_check, START + 601);
    let mut altered = serde_json::to_value(resume(&save, &w).snapshot().unwrap()).unwrap();
    altered["vehicles"]["vehicles"][0]["parts"][1]["liquid"]["last_rot_check"] = json!(origin);
    let mut copy = initial.clone();
    assert!(copy
        .restore_snapshot(
            &serde_json::from_value(altered).unwrap(),
            |_| unreachable!()
        )
        .is_err());
    assert_eq!(
        serde_json::to_vec(&copy.snapshot().unwrap()).unwrap(),
        serde_json::to_vec(&initial.snapshot().unwrap()).unwrap()
    );
}

/// This native clock starts a second before the forecast warms from
/// 15 to 16 °C. The first milk check falls a second after the change.
/// Compare one wait with a save and reload on the boundary.
#[test]
fn vehicle_tank_uses_the_forecast_at_the_native_check() {
    let now = 14_301_599;
    let mut input = row();
    for car in [0, 1] {
        input[0]["vehicles"][car]["parts"][1]["base"]["contents"]["items"][0]["last_rot_check"] =
            json!(now - 599);
    }
    let files = source(input);
    edit_native(&files, "test.sav", |s| {
        s["turn"] = json!(now);
        s["player"]["active_missions"] = json!([])
    });
    edit_native(&files, "master.gsav", |m| m["active_missions"] = json!([]));
    edit_native(&files, "o.-1.-1", |o| o["npcs"] = json!([]));
    let save = files.load().unwrap();
    let mut one = game(&save, true).unwrap();
    let mut split = one.clone();
    assert_eq!(one.tank_temperature(1, 1).unwrap().temperature_c, 15);
    one.advance_time(200).unwrap();
    split.advance_time(100).unwrap();
    assert_eq!(liquid(&split, 1).rot_seconds, 90);
    let mut split = resume(&save, &split);
    let warmer = split.tank_temperature(1, 1).unwrap();
    assert_eq!(warmer.temperature_c, 16);
    split.advance_time(100).unwrap();
    assert_eq!(
        liquid(&one, 1).rot_seconds,
        90 + 601 * u64::from(warmer.rot_per_hour) / 3600
    );
    for id in [1, 2] {
        assert_eq!(liquid(&one, id), liquid(&split, id));
        assert_eq!(
            one.vehicle(id).unwrap().battery_j,
            split.vehicle(id).unwrap().battery_j
        );
    }
}

/// BN omits `last_rot_check` when it equals `calendar_start`; importing such
/// a tank liquid must use `calendar_start` rather than forgiving rot up to `turn`.
#[test]
fn vehicle_tank_missing_last_rot_check_defaults_to_cataclysm_start() {
    let mut input = row();
    input[0]["vehicles"][0]["parts"][1]["base"]["contents"]["items"][0]
        .as_object_mut()
        .unwrap()
        .remove("last_rot_check");
    let files = source(input);
    edit_native(&files, "test.sav", |s| {
        s["calendar_start"] = json!(START - 500);
        s["turn"] = json!(START + 600);
    });
    let save = files.load().unwrap();
    let w = game(&save, true).unwrap();
    assert_eq!(liquid(&w, 1).last_rot_check, START - 500);
}
