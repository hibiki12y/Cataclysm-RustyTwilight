//! Test BN cargo mounts and the live power and food clocks together.
use crt_core::{
    overmap::Frontier,
    vehicles::{
        Cooling::{Freezer, Fridge},
        VehicleAction::{self, *},
        VehicleCatalog,
    },
    Action, Calendar, Catalog,
    Direction::East,
    FoodStorage, MapLibrary, MapSpec, Outcome, Point, Survivor, World,
};
use serde_json::{json, Value};
use std::{path::Path, sync::OnceLock};

fn data() -> &'static Catalog {
    static C: OnceLock<Catalog> = OnceLock::new();
    C.get_or_init(|| {
        Catalog::load_for_mission(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json"))
            .unwrap()
    })
}
fn p(x: u16, y: u16) -> Point {
    Point { x, y }
}
fn map() -> World<'static> {
    let m: MapSpec =
        serde_json::from_value(json!({"rows":vec![".".repeat(40);32],"fill_ter":"t_pavement"}))
            .unwrap();
    World::new(m.build(data()).unwrap(), p(9, 9)).unwrap()
}
fn game(modern: bool) -> World<'static> {
    let mut w = map();
    w.set_manual_pickup(true);
    let calendar = Calendar::new(45, 12, 30).unwrap();
    w.set_survivor(Survivor::new(data())).unwrap();
    w.enable_needs().unwrap();
    w.enable_environment(calendar, 42).unwrap();
    w.enable_food_temperature().unwrap();
    w.enable_vehicles(cars(), calendar).unwrap();
    if modern {
        w.enable_vehicle_refrigeration().unwrap();
    }
    w
}
fn cars() -> &'static VehicleCatalog {
    data().vehicle_catalog().unwrap()
}
fn vehicle(name: &str, fuel: u8) -> World<'static> {
    let mut w = game(true);
    let x = if name.ends_with("truck") { 14 } else { 10 };
    w.spawn_vehicle(name, p(x, 10), East, fuel).unwrap();
    w
}
fn give(w: &mut World<'_>, name: &str) -> u64 {
    w.give_starting_item(data().item_kind(name).unwrap())
        .unwrap()
}
fn act(w: &mut World<'_>, a: VehicleAction) {
    w.vehicle_action(1, a).unwrap();
}
fn state(w: &World<'_>) -> Value {
    serde_json::to_value(w.snapshot().unwrap()).unwrap()
}
fn restore(w: &mut World<'_>, value: Value) -> anyhow::Result<()> {
    w.restore_snapshot(&serde_json::from_value(value)?, |_| Ok(map()))
}
fn resume(w: &World<'_>) -> World<'static> {
    let mut copy = game(true);
    restore(&mut copy, state(w)).unwrap();
    assert_eq!(state(&copy), state(w));
    copy
}
fn energy(w: &World<'_>) -> u64 {
    w.vehicle(1).unwrap().battery_j
}
fn change_energy(w: &World<'_>, j: u64) -> World<'static> {
    let mut s = state(w);
    s["vehicles"]["vehicles"][0]["battery_j"] = json!(j);
    let mut copy = game(true);
    restore(&mut copy, s).unwrap();
    copy
}
fn age(w: &World<'_>, id: u64) -> u64 {
    w.cargo_holds(1)
        .iter()
        .find_map(|h| h.food.get(&id))
        .unwrap()
        .age_seconds
}

/// Use the real truck's ordinary box and both 75 L appliances. Opening
/// one switch cannot cool the next hold or reset a nested drink's id.
#[test]
fn truck_cargo_keeps_independent_temperatures_and_power_draw() {
    let mut w = vehicle("food_truck", 50);
    let holds = w.cargo_holds(1);
    let part = |name| holds.iter().find(|h| h.name == name).unwrap().part;
    let (standard, cold, frozen) = (part("box"), part("minifridge"), part("minifreezer"));
    let apple = give(&mut w, "apple");
    let pear = give(&mut w, "apple");
    let jacket = give(&mut w, "jacket_leather");
    assert!(matches!(
        w.apply(Action::ToggleInstance(jacket)),
        Outcome::Worn(_)
    ));
    let bottle = w.place_single_by_id(p(8, 9), "bottle_plastic").unwrap();
    let drink = w
        .place_liquid(bottle, data().item_kind("milk").unwrap(), 2)
        .unwrap();
    for (item, part) in [(apple, standard), (pear, cold), (bottle, frozen)] {
        act(&mut w, StoreAt { item, part });
    }
    let before = energy(&w);
    act(&mut w, ToggleCooling(Fridge));
    assert_eq!(before - energy(&w), 30);
    act(&mut w, ToggleCooling(Freezer));
    assert_eq!(before - energy(&w), 105);
    let frozen_age = age(&w, bottle);
    let mut copy = resume(&w);
    for world in [&mut w, &mut copy] {
        world.advance_time(600 * 100).unwrap();
        assert_eq!(before - energy(world), 105 + 600 * 75);
        assert_eq!(age(world, bottle), frozen_age);
        assert!(age(world, apple) > age(world, pear));
        let holds = world.cargo_holds(1);
        let at = |index| holds.iter().find(|h| h.part == index).unwrap();
        assert_eq!(at(standard).temperature.storage, FoodStorage::Ambient);
        assert_eq!(at(cold).temperature.temperature_c, 2);
        assert_eq!(at(frozen).temperature.temperature_c, -5);
        assert_eq!(at(frozen).capacity_ml, 75000);
        assert_eq!(at(frozen).food[&bottle].id, drink);
        act(world, ToggleCooling(Fridge));
        assert_eq!(before - energy(world), 105 + 600 * 75 + 45);
        act(world, Retrieve(bottle));
        assert_eq!(world.contents(bottle).unwrap().id, drink);
    }
    assert_eq!(state(&w), state(&copy));
    resume(&w);
}

/// A 450 J balance powers the real cart's 45 W freezer for ten seconds.
/// Compare one long action to a parked, reloaded vehicle on both sides
/// of the last paid tick, then check that recharging leaves it switched off.
#[test]
fn a_parked_freezer_stops_at_the_same_instant_as_an_active_one() {
    let mut w = vehicle("ice_cream_cart", 50);
    let cell = give(&mut w, "light_battery_cell");
    w.set_initial_charge(cell, 3).unwrap();
    let apple = give(&mut w, "apple");
    act(&mut w, Store(apple));
    let mut w = change_energy(&w, 450);
    act(&mut w, ToggleCooling(Freezer));
    assert_eq!(energy(&w), 405);
    let cold = age(&w, apple);
    let mut home = w.clone();
    home.advance_time(5900).unwrap();
    w.enter_zone("town", Some(map())).unwrap();
    w.advance_time(899).unwrap();
    let mut w = resume(&w);
    assert_eq!((energy(&w), age(&w, apple)), (45, cold));
    w.advance_time(1).unwrap();
    assert_eq!((energy(&w), age(&w, apple)), (0, cold));
    assert!(!w.cargo_holds(1)[0].enabled);
    let mut w = resume(&w);
    w.advance_time(5000).unwrap();
    assert!(age(&w, apple) > cold);
    assert_eq!(age(&w, apple), age(&home, apple));
    assert_eq!(w.vehicle(1), home.vehicle(1));
    w.enter_zone("valley", None).unwrap();
    let before = state(&w);
    assert!(w.vehicle_action(1, ToggleCooling(Freezer)).is_err());
    assert_eq!(state(&w), before);
    act(
        &mut w,
        Discharge {
            item: cell,
            amount: 3,
        },
    );
    assert_eq!(energy(&w), 3000);
    assert!(!w.cargo_holds(1)[0].enabled);
    act(&mut w, ToggleCooling(Freezer));
    assert_eq!(energy(&w), 2955);
    resume(&w);
}

/// BN switches every available appliance with the same flag at once.
/// Check both freezers in the ice cream truck and its ordinary headlights.
#[test]
fn both_freezers_and_the_lights_share_one_vehicle_battery() {
    let mut w = vehicle("icecream_truck", 50);
    let before = energy(&w);
    act(&mut w, ToggleCooling(Freezer));
    let units = w.cargo_holds(1).into_iter().filter(|h| h.enabled).count();
    assert_eq!(units, 2);
    assert_eq!(before - energy(&w), 90);
    act(&mut w, ToggleLights);
    let lit = energy(&w);
    let load = before - 90 - lit;
    assert!(load > 90);
    w.advance_time(1000).unwrap();
    assert_eq!(lit - energy(&w), load * 10);
    act(&mut w, ToggleCooling(Freezer));
    assert!(w.vehicle(1).unwrap().cooling_parts.is_empty());
    assert_eq!(lit - energy(&w), load * 11 - 90);
}

/// A normal item cannot be stored in a wheel. A modified snapshot cannot
/// move cargo to an invalid part, energize a broken unit or upgrade legacy rules.
#[test]
fn invalid_cargo_slots_and_old_campaigns_do_not_get_free_cooling() {
    let mut w = vehicle("ice_cream_cart", 50);
    let item = give(&mut w, "apple");
    let before = state(&w);
    for action in [
        StoreAt { item, part: 0 },
        StoreAt {
            item,
            part: usize::MAX,
        },
        ToggleCooling(Fridge),
    ] {
        assert!(w.vehicle_action(1, action).is_err());
        assert_eq!(state(&w), before);
    }
    act(&mut w, Store(item));
    act(&mut w, ToggleCooling(Freezer));
    let saved = state(&w);
    for (tail, bad) in [
        ("cargo_parts", json!([])),
        ("cargo_parts", json!([0])),
        ("cargo_parts", json!([9999])),
        ("cooling_parts", json!([0])),
        ("cooling_parts", json!([9999])),
        ("parts/3/hp", json!(0)),
        ("battery_j", json!(0)),
    ] {
        let mut damaged = saved.clone();
        *damaged
            .pointer_mut(&format!("/vehicles/vehicles/0/{tail}"))
            .unwrap() = bad;
        let mut blank = game(true);
        let start = state(&blank);
        assert!(restore(&mut blank, damaged).is_err(), "{tail}");
        assert_eq!(state(&blank), start);
    }
    let mut old = game(false);
    old.spawn_vehicle("ice_cream_cart", p(10, 10), East, 50)
        .unwrap();
    let apple = give(&mut old, "apple");
    act(&mut old, Store(apple));
    let oldsave = state(&old);
    assert!(!oldsave.to_string().contains("cargo_parts"));
    assert!(old.vehicle_action(1, ToggleCooling(Freezer)).is_err());
    assert!(old
        .vehicle_action(
            1,
            StoreAt {
                item: apple,
                part: 3
            }
        )
        .is_err());
    assert_eq!(state(&old), oldsave);
    assert!(restore(&mut game(true), oldsave.clone()).is_err());
    assert!(restore(&mut game(false), saved).is_err());
    restore(&mut game(false), oldsave).unwrap();
}

/// Drive a running freezer between two visited maps. Pay for every square
/// of the seven-tile truck, including its tail, and reload while in motion.
#[test]
fn a_running_freezer_travels_with_its_cargo_across_the_road() {
    let mut w = vehicle("food_truck", 50);
    let apple = give(&mut w, "apple");
    let part = w
        .cargo_holds(1)
        .into_iter()
        .find(|h| h.cooling == Some(Freezer))
        .unwrap()
        .part;
    w.enter_zone("frontier/1/0", Some(map())).unwrap();
    w.enter_zone("valley", None).unwrap();
    for action in [
        StoreAt { item: apple, part },
        ToggleCooling(Freezer),
        Board,
        Start,
    ] {
        act(&mut w, action);
    }
    let cold = age(&w, apple);
    for i in 0..23 {
        act(
            &mut w,
            Drive {
                steer: 0,
                throttle: i8::from(i == 0),
            },
        );
    }
    let before = energy(&w);
    let cross = Frontier::new(42)
        .drive_with_gates(
            &mut w,
            &MapLibrary::default(),
            Drive {
                steer: 0,
                throttle: 0,
            },
            |_| Some([None, Some(p(39, 10)), None, Some(p(0, 10))]),
        )
        .unwrap();
    assert_eq!(
        (cross.edge, cross.moved, cross.elapsed),
        (Some(East), 7, 700)
    );
    let alternator = cars().parts()["alternator_truck"].epower as u64;
    assert_eq!(energy(&w), before + 7 * (alternator - 45));
    let w = resume(&w);
    assert_eq!(w.active_zone(), "frontier/1/0");
    let v = w.boarded_vehicle().unwrap();
    assert_eq!(v.cargo, [apple]);
    assert_eq!(v.cargo_parts, [part]);
    assert_eq!(v.speed, 1);
    assert!(v.cooling_parts.contains(&part));
    assert_eq!(age(&w, apple), cold);
}

/// An electric car converted to carry a freezer can spend its last
/// driving reserve on refrigeration. The resulting stop must be resumable.
#[test]
fn cooling_can_exhaust_the_next_driving_reserve() {
    let mut w = game(true);
    w.seed_combat(42);
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_ranged().unwrap();
    w.enable_traps(42).unwrap();
    w.enable_vehicle_hazards(42).unwrap();
    let fresh = w.clone();
    w.spawn_vehicle("car_sports_electric", p(12, 10), East, 50)
        .unwrap();
    let mut saved = state(&w);
    let v = &mut saved["vehicles"]["vehicles"][0];
    let trunk = v["parts"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|p| p["part"] == "trunk")
        .unwrap();
    trunk["part"] = json!("freezer");
    trunk["hp"] = json!(cars().parts()["freezer"].durability);
    let demand = u64::from(cars().parts()["engine_electric_enhanced"].consumption);
    v["battery_j"] = json!(2 * demand + 3 * 90);
    let mut w = fresh.clone();
    restore(&mut w, saved).unwrap();
    for action in [ToggleCooling(Freezer), Board, Start] {
        act(&mut w, action);
    }
    assert_eq!(energy(&w), 2 * demand);
    act(
        &mut w,
        Drive {
            steer: 0,
            throttle: 1,
        },
    );
    let v = w.vehicle(1).unwrap();
    assert_eq!(v.origin, p(13, 10));
    assert_eq!(v.battery_j, demand - 90);
    assert_eq!((v.speed, v.engine_on), (0, false));
    let mut restored = fresh;
    restore(&mut restored, state(&w)).unwrap();
    assert_eq!(state(&restored), state(&w));
}

/// A spare 125 L fridge cannot use the sum of three 75 L compartments.
/// Fit a full-size 200 L unit and verify both its local limit and 60 W draw.
#[test]
fn a_large_item_must_fit_in_one_usable_compartment() {
    let mut w = vehicle("food_truck", 50);
    let spare = give(&mut w, "minifridge");
    let second = give(&mut w, "minifridge");
    let before = state(&w);
    assert!(w.vehicle_action(1, Store(spare)).is_err());
    assert_eq!(state(&w), before);
    let part = w
        .cargo_holds(1)
        .into_iter()
        .find(|h| h.cooling == Some(Fridge))
        .unwrap()
        .part;
    let mut larger = before;
    let mount = &mut larger["vehicles"]["vehicles"][0]["parts"][part];
    mount["part"] = json!("fridge");
    mount["hp"] = json!(cars().parts()["fridge"].durability);
    restore(&mut w, larger).unwrap();
    act(&mut w, Store(spare));
    let before = energy(&w);
    act(&mut w, ToggleCooling(Fridge));
    assert_eq!(before - energy(&w), 60);
    let hold = w
        .cargo_holds(1)
        .into_iter()
        .find(|h| h.part == part)
        .unwrap();
    assert_eq!((hold.used_ml, hold.capacity_ml), (125000, 200000));
    let before = state(&w);
    assert!(w.vehicle_action(1, Store(second)).is_err());
    assert_eq!(state(&w), before);
    resume(&w);
}

fn switched_fleet() -> World<'static> {
    let mut w = game(true);
    w.enable_compartment_cooling().unwrap();
    w
}

fn add_ice_cream_truck(w: &mut World<'_>) -> [usize; 2] {
    w.spawn_vehicle("icecream_truck", p(14, 10), East, 50)
        .unwrap();
    let parts: Vec<_> = w
        .cargo_holds(1)
        .into_iter()
        .filter(|h| h.cooling == Some(Freezer))
        .map(|h| h.part)
        .collect();
    parts.try_into().unwrap()
}

/// Start only the second freezer in a real ice cream truck. Keep an apple
/// in each unit through a partial second, a parked blackout and a return.
/// The unpowered apple must age through the whole interval.
#[test]
fn one_freezer_ages_its_own_cargo_at_home_and_away() {
    let mut w = switched_fleet();
    let parts = add_ice_cream_truck(&mut w);
    let warm = give(&mut w, "apple");
    let cold = give(&mut w, "apple");
    for (item, part) in [(warm, parts[0]), (cold, parts[1])] {
        act(&mut w, StoreAt { item, part });
    }
    let mut s = state(&w);
    s["vehicles"]["vehicles"][0]["battery_j"] = json!(450);
    let mut w = switched_fleet();
    restore(&mut w, s).unwrap();
    act(&mut w, ToggleCoolingAt(parts[1]));
    assert_eq!(energy(&w), 405);
    let start = age(&w, cold);
    let mut active = w.clone();
    active.advance_time(5900).unwrap();
    w.enter_zone("town", Some(map())).unwrap();
    w.advance_time(899).unwrap();
    let mut away = switched_fleet();
    restore(&mut away, state(&w)).unwrap();
    assert_eq!(state(&away), state(&w));
    assert_eq!((energy(&away), age(&away, cold)), (45, start));
    assert!(age(&away, warm) > start);
    assert_eq!(away.vehicle(1).unwrap().cooling_parts, [parts[1]].into());
    away.advance_time(1).unwrap();
    assert_eq!((energy(&away), age(&away, cold)), (0, start));
    assert!(away.vehicle(1).unwrap().cooling_parts.is_empty());
    away.advance_time(5000).unwrap();
    away.enter_zone("valley", None).unwrap();
    assert_eq!(away.vehicle(1), active.vehicle(1));
    for item in [warm, cold] {
        assert_eq!(age(&away, item), age(&active, item));
    }
    assert!(age(&away, warm) > age(&away, cold) && age(&away, cold) > start);
    let empty = state(&away);
    assert!(away.vehicle_action(1, ToggleCoolingAt(parts[0])).is_err());
    assert_eq!(state(&away), empty);
}

/// An individual change must preserve the other freezer and the next BN
/// group command must still turn a mixed group off. Reject inactive rules,
/// missing and broken hardware without changing the battery or the clock.
#[test]
fn individual_switches_keep_group_behavior_and_validate_the_mount() {
    let mut w = switched_fleet();
    assert!(w.enable_compartment_cooling().is_err());
    let parts = add_ice_cream_truck(&mut w);
    let before = state(&w);
    for part in [0, usize::MAX] {
        assert!(w.vehicle_action(1, ToggleCoolingAt(part)).is_err());
        assert_eq!(state(&w), before);
    }
    let mut damaged = before.clone();
    damaged["vehicles"]["vehicles"][0]["parts"][parts[0]]["hp"] = json!(0);
    let mut broken = switched_fleet();
    restore(&mut broken, damaged.clone()).unwrap();
    assert!(broken.vehicle_action(1, ToggleCoolingAt(parts[0])).is_err());
    assert_eq!(state(&broken), damaged);
    act(&mut broken, ToggleCoolingAt(parts[1]));
    assert_eq!(broken.vehicle(1).unwrap().cooling_parts, [parts[1]].into());

    let initial = energy(&w);
    act(&mut w, ToggleCooling(Freezer));
    act(&mut w, ToggleCoolingAt(parts[0]));
    assert_eq!(w.vehicle(1).unwrap().cooling_parts, [parts[1]].into());
    assert_eq!(initial - energy(&w), 135);
    act(&mut w, ToggleCooling(Freezer));
    assert!(w.vehicle(1).unwrap().cooling_parts.is_empty());
    assert_eq!(initial - energy(&w), 135);

    let mut old = vehicle("icecream_truck", 50);
    let legacy = state(&old);
    assert!(legacy["vehicles"].get("compartment_cooling").is_none());
    assert!(old.enable_compartment_cooling().is_err());
    assert!(old.vehicle_action(1, ToggleCoolingAt(parts[1])).is_err());
    assert!(restore(&mut old, before).is_err());
    assert_eq!(state(&old), legacy);
    assert!(restore(&mut switched_fleet(), legacy).is_err());
    act(&mut old, ToggleCooling(Freezer));
    assert_eq!(old.vehicle(1).unwrap().cooling_parts.len(), 2);
}

/// An off-zone `rv` with its minifridge and lights running drains battery all
/// the way to blackout symmetrically with an off-zone `lux_rv` charging via
/// solar panels across multi-day waits and snapshot reloads.
#[test]
fn off_zone_rv_appliances_drain_to_blackout_symmetrically_with_lux_rv_solar() {
    let mut w = game(true);
    w.spawn_vehicle("rv", p(16, 10), East, 50).unwrap();
    w.spawn_vehicle("lux_rv", p(28, 10), East, 50).unwrap();
    // Cap initial battery so `rv` (425 W fridge+lights) drains progressively
    // past 2 hours (~3.06 MJ) and hits blackout cleanly before 24 hours, while
    // `lux_rv` has plenty of headroom to charge via solar panels.
    let mut s = state(&w);
    s["vehicles"]["vehicles"][0]["battery_j"] = json!(5_000_000);
    s["vehicles"]["vehicles"][1]["battery_j"] = json!(500_000);
    let mut w = game(true);
    restore(&mut w, s).unwrap();
    act(&mut w, ToggleCooling(Fridge));
    act(&mut w, ToggleLights);
    assert!(!w.vehicle(1).unwrap().cooling_parts.is_empty());
    assert!(w.vehicle(1).unwrap().lights_on);
    let start_rv = w.vehicle(1).unwrap().battery_j;
    let start_lux = w.vehicle(2).unwrap().battery_j;
    assert!(start_rv < 5_000_000);

    let mut active = w.clone();
    let hour = 360_000_u32;
    active.advance_time(24 * hour).unwrap();

    // Park both vehicles off-zone in "valley" while player waits in "frontier/1/0".
    w.enter_zone("frontier/1/0", Some(map())).unwrap();
    w.advance_time(2 * hour).unwrap();
    let mid_rv = w.vehicle(1).unwrap().battery_j;
    assert!(
        mid_rv > 0 && mid_rv < start_rv,
        "off-zone rv must drain progressively ({mid_rv} vs {start_rv})"
    );
    let mut w = resume(&w);
    w.advance_time(22 * hour).unwrap();
    let mut w = resume(&w);
    w.enter_zone("valley", None).unwrap();

    assert_eq!(w.vehicle(1), active.vehicle(1));
    assert_eq!(w.vehicle(2), active.vehicle(2));
    assert_eq!(w.vehicle(1).unwrap().battery_j, 0);
    assert!(w.vehicle(1).unwrap().cooling_parts.is_empty());
    assert!(!w.vehicle(1).unwrap().lights_on);
    assert!(
        w.vehicle(2).unwrap().battery_j > start_lux,
        "off-zone lux_rv must solar-charge ({} vs {start_lux})",
        w.vehicle(2).unwrap().battery_j
    );
    resume(&w);
}

#[path = "vehicle_refrigeration/network.rs"]
mod network;
