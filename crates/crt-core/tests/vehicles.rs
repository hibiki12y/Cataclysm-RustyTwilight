//! Physical vehicle composition, traffic, energy, maintenance and persistence.
use crt_core::{
    community::{CommunityCatalog, NpcAction},
    crafting::RecipeCatalog,
    overmap::{Frontier, RegionCoord},
    vehicles::{
        VehicleAction::{self, *},
        VehicleCatalog,
        VehicleWork::*,
    },
    Action, Calendar, Catalog,
    Direction::{East, NorthEast, South, SouthEast, West},
    MapLibrary, MapSpec, Outcome, Point, Survivor, World,
};
use serde_json::{json, Value};
use std::{collections::BTreeMap, path::Path, sync::OnceLock};

type Checkout = (
    &'static Catalog,
    &'static VehicleCatalog,
    &'static RecipeCatalog,
    &'static MapLibrary,
);

fn checkout() -> Checkout {
    static DATA: OnceLock<(Catalog, MapLibrary)> = OnceLock::new();
    let (data, maps) = DATA.get_or_init(|| {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
        Catalog::load_with_start_maps(&root).unwrap()
    });
    let vehicles = data.vehicle_catalog().unwrap();
    (data, vehicles, data.recipe_catalog().unwrap(), maps)
}
fn p(x: u16, y: u16) -> Point {
    Point { x, y }
}
fn plain(player: Point, wall: Option<Point>) -> World<'static> {
    square(64, player, wall)
}
fn square(size: usize, player: Point, wall: Option<Point>) -> World<'static> {
    let mut rows = vec![".".repeat(size); size];
    if let Some(wall) = wall {
        rows[wall.y as usize].replace_range(wall.x as usize..=wall.x as usize, "#");
    }
    let spec: MapSpec = serde_json::from_value(
        json!({"rows":rows,"fill_ter":"t_pavement","terrain":{"#":"t_wall"}}),
    )
    .unwrap();
    let data = checkout().0;
    let mut w = World::new(spec.build(data).unwrap(), player).unwrap();
    w.set_manual_pickup(true);
    w.set_survivor(Survivor::new(data)).unwrap();
    w
}
fn game() -> World<'static> {
    let mut w = plain(p(9, 9), None);
    w.enable_vehicles(checkout().1, Calendar::default())
        .unwrap();
    w
}
fn spawn(w: &mut World<'_>, name: &str, fuel: u8) -> u32 {
    w.spawn_vehicle(name, p(10, 10), East, fuel).unwrap()
}
fn start(w: &mut World<'_>, id: u32) {
    w.vehicle_action(id, Board).unwrap();
    w.vehicle_action(id, Start).unwrap();
}
fn drive(steer: i8, throttle: i8) -> VehicleAction {
    Drive { steer, throttle }
}
fn bytes(w: &World<'_>) -> Vec<u8> {
    serde_json::to_vec(&w.snapshot().unwrap()).unwrap()
}
fn resume(mut fresh: World<'static>, w: &World<'_>) -> World<'static> {
    fresh
        .restore_snapshot(&serde_json::from_slice(&bytes(w)).unwrap(), |_| {
            Ok(plain(p(9, 9), None))
        })
        .unwrap();
    assert_eq!(bytes(w), bytes(&fresh));
    fresh
}
fn reject(w: &mut World<'_>, id: u32, action: VehicleAction) {
    let before = bytes(w);
    assert!(w.vehicle_action(id, action).is_err());
    assert_eq!(bytes(w), before);
}

/// Resolve every checkout model and round-trip each vehicle available
/// under the original rules. Later multi-deck models must stay unavailable.
#[test]
fn checkout_models_round_trip() {
    let data = checkout().1;
    assert_eq!(
        (
            data.parts().len(),
            data.prototypes().len(),
            data.groups().len()
        ),
        (827, 268, 79)
    );
    assert_eq!(
        data.prototypes()
            .values()
            .map(|p| p.parts.len())
            .sum::<usize>(),
        29681
    );
    assert_eq!(data.parts()["frame_vertical_2"].symbol, 'H');
    assert_eq!(data.parts()["solar_panel_v3"].epower, 480);
    assert!(data.parts()["foot_pedals"].flags.contains("ENGINE"));
    assert_eq!(data.parts()["basketsm_bike_rear"].size_ml, 20000);
    let fresh = game();
    for (name, model) in data.prototypes() {
        let mut w = fresh.clone();
        let spawned = w.spawn_vehicle(name, p(32, 32), South, 77);
        if name == "none" {
            assert_eq!(spawned.unwrap_err().to_string(), "empty vehicle");
            continue;
        }
        if !model.decks.is_empty() {
            assert_eq!(
                spawned.unwrap_err().to_string(),
                "unknown vehicle",
                "{name}"
            );
            continue;
        }
        let id = spawned.unwrap_or_else(|e| panic!("{name} {e}"));
        assert_eq!(w.vehicle(id).unwrap().parts.len(), model.parts.len());
        resume(fresh.clone(), &w);
    }
}

/// The BN capture predates decks. Compare the 0.210.0 and current catalogs
/// to keep the original bus and frame while isolating newer parts and recipes.
#[test]
fn recorded_bn_catalogs_precede_vehicle_decks() {
    let (_, vehicles, recipes, _) = checkout();
    let wave = Some(crt_core::Wave::of_release("0.210.0").unwrap());
    let old = vehicles.of_wave(wave);
    assert_eq!(old.parts()["frame_vertical_2"].durability, 400);
    assert!(old.prototypes().contains_key("bus"));
    for id in ["bus_double_decker", "cargo_ship"] {
        assert!(vehicles.prototypes().contains_key(id), "{id}");
        assert!(!old.prototypes().contains_key(id), "{id}");
    }
    for (id, item, up, down) in [
        ("vehicle_ladder", "vehicle_ladder", true, true),
        ("vehicle_ladder_wood", "vehicle_ladder_wood", true, true),
        ("vehicle_stairs", "vehicle_stairs", true, false),
        ("vehicle_stair_landing", "vehicle_stairs", false, true),
    ] {
        let part = &vehicles.parts()[id];
        assert_eq!(part.item, item, "{id}");
        assert_eq!(part.flags.contains("VEHICLE_STAIRS_UP"), up, "{id}");
        assert_eq!(part.flags.contains("VEHICLE_STAIRS_DOWN"), down, "{id}");
        assert!(!old.parts().contains_key(id), "{id}");
    }
    let old_recipes = recipes.of_wave(wave);
    assert!(old_recipes.get("frame").is_some());
    assert!(old_recipes.disassembly("frame").is_some());
    for (id, moves) in [
        ("vehicle_ladder", 270_000),
        ("vehicle_ladder_wood", 36_000),
        ("vehicle_stairs", 270_000),
    ] {
        assert_eq!(recipes.get(id).unwrap().time_moves, moves, "{id}");
        assert_eq!(recipes.disassembly(id).unwrap().time_moves, moves, "{id}");
        assert!(
            old_recipes.get(id).is_none() && old_recipes.disassembly(id).is_none(),
            "{id}"
        );
    }
}

/// The wide valley has no upper floors. Use the next region to check that
/// every deck from the bus blueprint and the ship's part list survives a save.
#[test]
fn checkout_multi_deck_models_round_trip() {
    let mut fresh = plain(p(9, 9), None);
    fresh.enable_wave(crt_core::Wave::CURRENT).unwrap();
    fresh
        .enable_vehicles(checkout().1, Calendar::default())
        .unwrap();
    for (name, counts) in [
        ("bus_double_decker", &[164, 210][..]),
        ("cargo_ship", &[1917, 1472, 284][..]),
    ] {
        let mut w = fresh.clone();
        w.enter_zone(
            &RegionCoord::new(1, 0).zone_id(),
            Some(plain(p(9, 9), None)),
        )
        .unwrap();
        let id = w.spawn_vehicle(name, p(32, 32), South, 77).unwrap();
        let restored = resume(fresh.clone(), &w);
        assert_eq!(
            restored
                .decks(id)
                .map(|deck| deck.parts.len())
                .collect::<Vec<_>>(),
            counts,
            "{name}"
        );
    }
}

/// A positive folded volume implies FOLDABLE in BN. Check inherited
/// volumes, generated shapes, an explicit zero and a malformed value.
#[test]
fn folded_volume_sets_the_flag_after_inheritance() {
    let data = checkout().1;
    for id in [
        "engine_electric",
        "frame_plastic_vertical_2",
        "wheel_mount_skateboard",
    ] {
        assert!(data.parts()[id].flags.contains("FOLDABLE"), "{id}");
    }
    let mut records = json!([
        {"type":"vehicle_part","abstract":"parent","item":"frame","durability":100,"folded_volume":"1 L"},
        {"type":"vehicle_part","id":"child","copy-from":"parent"},
        {"type":"vehicle_part","id":"fixed","copy-from":"parent","folded_volume":"0 ml"}
    ]);
    let parts = VehicleCatalog::from_json(&records.to_string()).unwrap();
    assert!(parts.parts()["child"].flags.contains("FOLDABLE"));
    assert!(!parts.parts()["fixed"].flags.contains("FOLDABLE"));
    records[0]["folded_volume"] = json!("-1 ml");
    assert!(VehicleCatalog::from_json(&records.to_string()).is_err());
}

/// Drive a pedal bike, turn, reverse and leave it. The survivor cannot
/// walk off the moving bike or change regions while aboard.
#[test]
fn pedal_turn_reverse_brake_and_exit() {
    let mut w = game();
    let id = spawn(&mut w, "bicycle", 0);
    assert_eq!(w.vehicle_at(p(11, 10)).unwrap().id, id);
    assert_eq!(w.apply(Action::Step(South)), Outcome::Blocked);
    assert!(w.walking_route(p(11, 10)).is_none());
    assert!(w.walking_route(p(9, 11)).is_some());
    assert!(w.spawn_vehicle("bicycle", p(12, 10), East, 0).is_err());
    assert!(w.spawn_vehicle("bicycle", p(15, 0), NorthEast, 0).is_err());
    assert!(w.spawn_monster(p(11, 10), "mon_zombie").is_err());
    reject(&mut w, id, Start);
    start(&mut w, id);
    assert_eq!(w.apply(Action::Step(East)), Outcome::Blocked);
    assert!(w.enter_zone("out", Some(plain(p(9, 9), None))).is_err());
    let stamina = w.survivor().unwrap().stamina;
    assert_eq!(w.vehicle_action(id, drive(0, 1)).unwrap().moved, 1);
    assert!(w.survivor().unwrap().stamina < stamina);
    assert_eq!(w.vehicle_action(id, drive(1, 1)).unwrap().moved, 2);
    assert_eq!(w.player(), p(11, 12));
    assert_eq!(w.boarded_vehicle().unwrap().facing, South);
    let mut w = resume(game(), &w);
    reject(&mut w, id, Exit);
    reject(&mut w, id, drive(2, 0));
    w.vehicle_action(id, Brake).unwrap();
    w.vehicle_action(id, drive(0, -1)).unwrap();
    assert_eq!(w.player(), p(11, 11));
    w.vehicle_action(id, Brake).unwrap();
    w.vehicle_action(id, Stop).unwrap();
    w.vehicle_action(id, Exit).unwrap();
    assert!(w.vehicle_at(w.player()).is_none());
    resume(game(), &w);
}

/// The leading wheel, not the vehicle origin, must stop a fast bicycle
/// before the wall. Actual rubber and adhesive restore the damaged wheel.
#[test]
fn wheel_collision_repair_and_skill_gate() {
    let mut fresh = plain(p(9, 9), Some(p(14, 10)));
    fresh
        .enable_vehicles(checkout().1, Calendar::default())
        .unwrap();
    let mut w = fresh.clone();
    let id = spawn(&mut w, "bicycle", 0);
    start(&mut w, id);
    w.vehicle_action(id, drive(0, 1)).unwrap();
    let report = w.vehicle_action(id, drive(0, 1)).unwrap();
    assert!(report.collision);
    assert_eq!(report.moved, 1);
    assert_eq!(w.player(), p(12, 10));
    assert!(w.hp() < 100);
    let wheel = w
        .vehicle(id)
        .unwrap()
        .parts
        .iter()
        .position(|p| p.part == "wheel_bicycle")
        .unwrap();
    assert_eq!(w.vehicle(id).unwrap().parts[wheel].hp, 0);
    let mut w = resume(fresh.clone(), &w);
    w.vehicle_action(id, Exit).unwrap();
    let tape = w
        .place_single_by_id(w.player().neighbor(East).unwrap(), "duct_tape")
        .unwrap();
    let rubber = w
        .place_single_by_id(w.player().neighbor(East).unwrap(), "chunk_rubber")
        .unwrap();
    let before = bytes(&w);
    assert!(w
        .vehicle_work(id, Repair(wheel), checkout().2, &BTreeMap::new())
        .is_err());
    assert_eq!(bytes(&w), before);
    let skills = BTreeMap::from([("mechanics".to_owned(), 2)]);
    let report = w
        .vehicle_work(id, Repair(wheel), checkout().2, &skills)
        .unwrap();
    assert_eq!(report.elapsed, 90000);
    assert_eq!(w.vehicle(id).unwrap().parts[wheel].hp, 40);
    assert!(w.instance(rubber).is_none());
    assert!(
        w.pack_charges(tape).is_none()
            || w.pack_charges(tape).unwrap()
                < w.item_definition(w.instance(tape).unwrap().kind)
                    .unwrap()
                    .default_charges
    );
    resume(fresh, &w);
}

fn bag(w: &mut World<'_>) {
    let id = w
        .place_single_by_id(w.player().neighbor(East).unwrap(), "jacket_leather")
        .unwrap();
    assert!(matches!(w.apply(Action::Pickup(id)), Outcome::PickedUp(_)));
    if !w.instance(id).unwrap().equipped {
        assert!(matches!(
            w.apply(Action::ToggleInstance(id)),
            Outcome::Worn(_)
        ));
    }
}

/// The same physical bottle and its contents must survive a trip through
/// isolated cargo and another region without appearing in carried counts.
#[test]
fn cargo_persists_through_zones_and_rejects_overfill() {
    let mut w = game();
    let id = spawn(&mut w, "bicycle", 0);
    let bottle = w
        .place_single_by_id(w.player().neighbor(East).unwrap(), "bottle_plastic")
        .unwrap();
    let liquid = checkout().0.item_kind("water_clean").unwrap();
    let child = w.place_liquid(bottle, liquid, 2).unwrap();
    w.vehicle_action(id, Store(bottle)).unwrap();
    assert!(w.instance(bottle).is_none());
    assert_eq!(w.cargo_item(bottle).unwrap().id, bottle);
    let drum = w
        .place_single_by_id(w.player().neighbor(East).unwrap(), "55gal_drum")
        .unwrap();
    reject(&mut w, id, Store(drum));
    let parked = w.vehicle_storage(id).unwrap();
    assert_eq!(parked.1, 20000);
    assert!(parked.0 > 0);
    w.enter_zone("town", Some(plain(p(9, 9), None))).unwrap();
    reject(&mut w, id, Retrieve(bottle));
    let mut w = resume(game(), &w);
    assert!(w.enter_zone_at("valley", None, p(10, 10)).is_err());
    w.enter_zone("valley", None).unwrap();
    reject(&mut w, id, Retrieve(bottle));
    bag(&mut w);
    w.vehicle_action(id, Retrieve(bottle)).unwrap();
    assert_eq!(w.contents(bottle).unwrap().id, child);
    assert_eq!(w.contents(bottle).unwrap().charges, 2);
    assert_eq!(w.vehicle_storage(id), Some((0, 20000)));
    resume(game(), &w);
}

/// An empty motorcycle accepts only compatible liquid and consumes real
/// charges. Its alternator contributes joules only while the engine works.
#[test]
fn liquid_fuel_and_alternator() {
    let mut w = game();
    let id = spawn(&mut w, "motorcycle_cross", 0);
    w.vehicle_action(id, Board).unwrap();
    reject(&mut w, id, Start);
    let fill = |w: &mut World<'_>, fuel: &str| {
        let item = w
            .place_single_by_id(w.player().neighbor(East).unwrap(), "jerrycan")
            .unwrap();
        w.place_liquid(item, checkout().0.item_kind(fuel).unwrap(), 500)
            .unwrap();
        item
    };
    let wrong = fill(&mut w, "diesel");
    reject(
        &mut w,
        id,
        Refuel {
            item: wrong,
            amount: 100,
        },
    );
    let gas = fill(&mut w, "gasoline");
    let report = w
        .vehicle_action(
            id,
            Refuel {
                item: gas,
                amount: 100,
            },
        )
        .unwrap();
    assert_eq!(report.transferred, 100);
    assert_eq!(w.contents(gas).unwrap().charges, 400);
    assert_eq!(w.vehicle(id).unwrap().fuel("gasoline"), 100);
    w.vehicle_action(id, Start).unwrap();
    w.vehicle_action(id, drive(0, 1)).unwrap();
    let v = w.vehicle(id).unwrap();
    assert_eq!(v.fuel("gasoline"), 96);
    assert_eq!(v.battery_j, 360);
    resume(game(), &w);
}

/// A rechargeable cell and EV exchange integral kJ. Lamp draw and timed
/// solar generation preserve sub-kJ fractions when the player leaves.
#[test]
fn battery_lighting_solar_and_parked_zones() {
    let mut w = game();
    let id = spawn(&mut w, "bicycle_electric", 50);
    bag(&mut w);
    let cell = w
        .place_single_by_id(w.player().neighbor(East).unwrap(), "light_battery_cell")
        .unwrap();
    assert!(matches!(
        w.apply(Action::Pickup(cell)),
        Outcome::PickedUp(_)
    ));
    assert_eq!(w.vehicle_capacity(id), Some(500));
    assert_eq!(
        w.vehicle_action(
            id,
            Charge {
                item: cell,
                amount: 101
            }
        )
        .unwrap()
        .transferred,
        100
    );
    assert_eq!(w.battery(cell).unwrap().charges, 100);
    assert_eq!(w.vehicle(id).unwrap().charge(), 150);
    w.vehicle_action(
        id,
        Discharge {
            item: cell,
            amount: 13,
        },
    )
    .unwrap();
    assert_eq!(w.battery(cell).unwrap().charges, 87);
    assert_eq!(w.vehicle(id).unwrap().charge(), 163);
    w.vehicle_action(id, ToggleLights).unwrap();
    assert_eq!(w.vehicle(id).unwrap().battery_j, 162875);
    w.advance_time(900).unwrap();
    assert_eq!(w.vehicle(id).unwrap().battery_j, 161750);
    w.vehicle_action(id, ToggleLights).unwrap();
    start(&mut w, id);
    w.vehicle_action(id, drive(0, 1)).unwrap();
    assert_eq!(w.vehicle(id).unwrap().charge(), 160);
    let mut w = game();
    let id = w.spawn_vehicle("electric_car", p(16, 16), East, 0).unwrap();
    w.enter_zone("town", Some(plain(p(9, 9), None))).unwrap();
    let mut split = w.clone();
    w.advance_time(7713).unwrap();
    for t in [17, 188, 5400, 2108] {
        split.advance_time(t).unwrap();
    }
    assert_eq!(
        w.vehicle(id).unwrap().battery_j,
        split.vehicle(id).unwrap().battery_j
    );
    assert!(w.vehicle(id).unwrap().charge() > 0);
    resume(game(), &w);
}

/// VEHICLE_WORK_SCALING is a percentage of the work time. Take the horn off a
/// bicycle in worlds with twice the time, with half of it and with none,
/// where the work still costs one move.
#[test]
fn the_world_scales_the_time_of_vehicle_work() {
    let (data, vehicles, recipes, _) = checkout();
    for (percent, moves) in [("200", 30000), ("50", 7500), ("0", 1)] {
        let mut setup = crt_core::setup::WorldSetup::default();
        setup.set_option("VEHICLE_WORK_SCALING", percent).unwrap();
        let data = data.for_world(&setup).unwrap();
        let rows = vec![".".repeat(24); 24];
        let spec: MapSpec =
            serde_json::from_value(json!({"rows":rows,"fill_ter":"t_pavement"})).unwrap();
        let mut w = World::new(spec.build(&data).unwrap(), p(9, 9)).unwrap();
        w.set_manual_pickup(true);
        w.set_survivor(Survivor::new(&data)).unwrap();
        w.enable_vehicles(vehicles, Calendar::default()).unwrap();
        let id = spawn(&mut w, "bicycle", 0);
        w.place_single_by_id(w.player().neighbor(East).unwrap(), "screwdriver")
            .unwrap();
        let done = w.vehicle_work(id, Remove(2), recipes, &BTreeMap::new());
        assert_eq!(done.unwrap().elapsed, moves, "{percent}");
    }
}

/// Removal checks the actual screwdriver quality and drops one horn.
/// Installation then consumes that part, leaving the same tool in place.
#[test]
fn vehicle_work_reuses_crafting_allocations() {
    let mut w = game();
    let id = spawn(&mut w, "bicycle", 0);
    let recipes = checkout().2;
    let skills = BTreeMap::new();
    let before = bytes(&w);
    assert!(w.vehicle_work(id, Remove(2), recipes, &skills).is_err());
    assert_eq!(bytes(&w), before);
    let tool = w
        .place_single_by_id(w.player().neighbor(East).unwrap(), "screwdriver")
        .unwrap();
    let result = w.vehicle_work(id, Remove(2), recipes, &skills).unwrap();
    assert_eq!(result.elapsed, 15000);
    let horn = result.produced[0];
    assert_eq!(w.item_id(w.instance(horn).unwrap().kind), "horn_bicycle");
    let install = || Install {
        part: "horn_bicycle".into(),
        offset: [0, 0],
    };
    assert_eq!(
        w.vehicle_work(id, install(), recipes, &skills)
            .unwrap()
            .elapsed,
        15000
    );
    assert!(w.instance(horn).is_none());
    assert!(w.instance(tool).is_some());
    assert!(w.vehicle_work(id, install(), recipes, &skills).is_err());
    resume(game(), &w);
}

/// Tamper with health, battery capacities, occupants and shared cargo ids.
/// All malformed checkpoints must leave the receiving world unchanged.
#[test]
fn invalid_vehicle_snapshot_is_atomic() {
    let mut w = game();
    let id = spawn(&mut w, "bicycle_electric", 20);
    let item = w
        .place_single_by_id(w.player().neighbor(East).unwrap(), "rock")
        .unwrap();
    w.vehicle_action(id, Store(item)).unwrap();
    start(&mut w, id);
    for (path, value) in [
        ("/vehicles/vehicles/0/battery_j", json!(500001)),
        ("/vehicles/vehicles/0/parts/1/hp", json!(501)),
        ("/vehicles/vehicles/0/parts/1/part", json!("bogus")),
        ("/vehicles/vehicles/0/origin/x", json!(0)),
        ("/vehicles/vehicles/0/cargo", json!([item, item])),
        ("/vehicles/vehicles/0/cargo", json!([])),
        ("/vehicles/boarded", json!(2)),
        ("/vehicles/vehicles/0/zone", json!("bogus")),
    ] {
        let mut saved: Value = serde_json::from_slice(&bytes(&w)).unwrap();
        *saved.pointer_mut(path).unwrap() = value;
        let mut fresh = game();
        let before = bytes(&fresh);
        assert!(
            fresh
                .restore_snapshot(&serde_json::from_value(saved).unwrap(), |_| unreachable!())
                .is_err(),
            "{path}"
        );
        assert_eq!(before, bytes(&fresh));
    }
}

/// Seeded mapgen resolves a weighted group and applies a rotated mount in
/// the right section. Re-entering cannot duplicate the parked vehicle.
#[test]
fn seeded_group_placement_in_one_section() {
    let custom=VehicleCatalog::from_json(&json!([
        {"type":"vehicle_part","id":"frame","item":"frame","durability":40},
        {"type":"vehicle","id":"sample","parts":[{"x":1,"y":0,"part":"frame"}]},
        {"type":"vehicle_group","id":"cars","vehicles":[["sample",1]]},
        {"type":"mapgen","om_terrain":[["left","right"]],"object":{"place_vehicles":[{"vehicle":"cars","x":27,"y":3,"rotation":90,"chance":100,"status":0}]}}
    ]).to_string()).unwrap();
    let mut w = plain(p(9, 9), None);
    w.enable_vehicles(&custom, Calendar::default()).unwrap();
    assert!(w.populate_vehicles("left", 5).unwrap().is_empty());
    w.enter_zone("right", Some(plain(p(9, 9), None))).unwrap();
    assert_eq!(w.populate_vehicles("right", 5).unwrap(), vec![1]);
    assert_eq!(w.vehicle_at(p(3, 4)).unwrap().facing, South);
    assert!(w.populate_vehicles("right", 9).unwrap().is_empty());
}

/// A stopped zombie on the leading wheel's path is killed through the
/// normal death path. The kill and the damaged vehicle must reload together.
#[test]
fn collision_preserves_kill_history() {
    let mut fresh = game();
    fresh
        .spawn_zombie(
            p(12, 10),
            crt_core::ZombieStats {
                hp: 20,
                speed: 1,
                vision_night: 1,
                melee_dice: 1,
                melee_dice_sides: 1,
                attack_cost: 100,
            },
        )
        .unwrap();
    let mut w = fresh.clone();
    let id = spawn(&mut w, "bicycle", 0);
    start(&mut w, id);
    let report = w.vehicle_action(id, drive(0, 1)).unwrap();
    assert!(report.collision);
    assert_eq!(report.moved, 0);
    assert_eq!(w.kills(), 1);
    assert!(w.monsters().is_empty());
    resume(fresh, &w);
}

/// A wide vehicle can board from an outer door and cannot pass through
/// a second vehicle. Both sides retain the damage in the next save.
#[test]
fn car_to_vehicle_impact() {
    let mut fresh = plain(p(10, 8), None);
    fresh
        .enable_vehicles(checkout().1, Calendar::default())
        .unwrap();
    let mut w = fresh.clone();
    let id = spawn(&mut w, "car", 80);
    let front = w
        .vehicle(id)
        .unwrap()
        .parts
        .iter()
        .map(|p| p.offset[0])
        .max()
        .unwrap() as u16
        + 10;
    let other = w
        .spawn_vehicle("bicycle", p(front + 2, 10), East, 0)
        .unwrap();
    let before = w.vehicle(other).unwrap().clone();
    start(&mut w, id);
    let fuel = w.vehicle(id).unwrap().fuel("gasoline");
    assert!(w.vehicle_action(id, drive(0, 1)).unwrap().collision);
    assert_ne!(w.vehicle(other).unwrap(), &before);
    assert!(w.vehicle(id).unwrap().fuel("gasoline") < fuel);
    w.vehicle_action(id, Exit).unwrap();
    resume(fresh, &w);
}

/// The web version may save on the turn on which a car hits a creature. Drive
/// into a hulk, which lives through the blow, and open the save of that turn.
#[test]
fn a_save_opens_after_a_car_hits_a_creature() {
    let mut fresh = plain(p(10, 8), None);
    fresh.enable_wave(crt_core::Wave::CURRENT).unwrap();
    fresh.enable_injuries().unwrap();
    fresh.enable_combat().unwrap();
    fresh
        .enable_vehicles(checkout().1, Calendar::default())
        .unwrap();
    let mut probe = fresh.clone();
    let id = spawn(&mut probe, "car", 80);
    let car = probe.vehicle(id).unwrap();
    let front = car.parts.iter().map(|p| p.offset[0]).max().unwrap() as u16 + 10;
    fresh
        .spawn_monster(p(front + 2, 10), "mon_zombie_hulk")
        .unwrap();
    let mut w = fresh.clone();
    let id = spawn(&mut w, "car", 80);
    let hp = w.monsters()[0].hp;
    start(&mut w, id);
    let hit = (0..3).any(|_| w.vehicle_action(id, drive(0, 1)).unwrap().collision);
    assert!(hit && w.monsters()[0].hp < hp);
    resume(fresh, &w);
}

/// Reject bad group references, cyclic templates and missing mounts before
/// a campaign can even allocate a vehicle id.
#[test]
fn invalid_assembly_data() {
    for rows in [
        json!([{"type":"vehicle_group","id":"bad","vehicles":[["missing",1]]}]),
        json!([{"type":"vehicle_part","id":"loop","copy-from":"loop"}]),
        json!([{"type":"vehicle","id":"bad","parts":[{"x":0,"y":0,"part":"missing"}]}]),
    ] {
        assert!(VehicleCatalog::from_json(&rows.to_string()).is_err());
    }
}

fn road_world() -> World<'static> {
    let mut w = square(120, p(117, 58), Some(p(113, 60)));
    w.enable_vehicles(checkout().1, Calendar::default())
        .unwrap();
    let people = CommunityCatalog::from_json(
        &json!([
            {"type":"faction","id":"camp","name":"camp","likes_u":2,"respects_u":1},
            {"type":"npc_class","id":"helper","name":"helper","job_description":"guard"},
            {"type":"npc","id":"friend","name_suffix":"friend","class":"helper","faction":"camp"}
        ])
        .to_string(),
    )
    .unwrap();
    w.enable_community(&people).unwrap();
    w
}

fn parked_neighbor(w: &mut World<'static>, wall: Option<Point>) {
    w.enter_zone("frontier/1/0", Some(square(24, p(15, 15), wall)))
        .unwrap();
    w.enter_zone("valley", None).unwrap();
}

fn restore_road(w: &World<'_>) -> World<'static> {
    let mut restored = road_world();
    restored
        .restore_snapshot(&serde_json::from_slice(&bytes(w)).unwrap(), |id| {
            assert_eq!(id, "frontier/1/0");
            Ok(square(24, p(15, 15), None))
        })
        .unwrap();
    assert_eq!(bytes(&restored), bytes(w));
    restored
}

/// Back into a wall, then drive the damaged car, a recruited follower and
/// a filled bottle over a road seam. Restore while moving and reverse home.
#[test]
fn passengers_cargo_and_power_cross_a_road_twice() {
    let plan = Frontier::new(42);
    let mut w = road_world();
    parked_neighbor(&mut w, None);
    let id = w.spawn_vehicle("car", p(117, 60), East, 50).unwrap();
    let passenger = w.spawn_npc("friend", p(116, 58)).unwrap();
    w.interact_npc(passenger, NpcAction::Follow).unwrap();
    bag(&mut w);
    let bottle = w.place_single_by_id(p(118, 58), "bottle_plastic").unwrap();
    let water = w
        .place_liquid(bottle, checkout().0.item_kind("water_clean").unwrap(), 2)
        .unwrap();
    w.vehicle_action(id, Store(bottle)).unwrap();
    start(&mut w, id);
    assert!(w.is_vehicle_passenger(passenger));
    let rider_hp = w.npc(passenger).unwrap().hp;
    let collision = plan.drive_vehicle(&mut w, checkout().3, 0, -1).unwrap();
    assert!(collision.collision);
    assert_eq!(w.npc(passenger).unwrap().hp, rider_hp - 1);
    w.vehicle_action(id, Start).unwrap();
    let before = w.vehicle(id).unwrap().clone();
    let hp = |v: &crt_core::vehicles::Vehicle| v.parts.iter().map(|p| p.hp).collect::<Vec<_>>();
    let report = plan.drive_vehicle(&mut w, checkout().3, 0, 1).unwrap();
    assert_eq!(
        (report.edge, report.moved, report.elapsed),
        (Some(East), 6, 600)
    );
    assert_eq!(report.new_region, None);
    assert_eq!(w.active_zone(), "frontier/1/0");
    let v = w.boarded_vehicle().unwrap();
    assert_eq!(v.id, id);
    assert_eq!(v.speed, 1);
    assert_eq!(v.origin.x, 3);
    assert_eq!(hp(&before), hp(v));
    assert!(before.fuel("gasoline") > v.fuel("gasoline"));
    assert!(before.battery_j < v.battery_j);
    assert_eq!(v.cargo, [bottle]);
    let npc = w.npc(passenger).unwrap();
    assert_eq!(npc.zone, v.zone);
    assert!(v.occupies(npc.position));
    assert_ne!(w.player(), npc.position);
    let mut w = restore_road(&w);
    let mut bogus: Value = serde_json::from_slice(&bytes(&w)).unwrap();
    bogus["vehicles"]["passengers"]["1"] = json!([0, 0]);
    let mut fresh = road_world();
    let original = bytes(&fresh);
    assert!(fresh
        .restore_snapshot(&serde_json::from_value(bogus).unwrap(), |_| Ok(square(
            24,
            p(15, 15),
            None
        )))
        .is_err());
    assert_eq!(bytes(&fresh), original);
    w.vehicle_action(id, Brake).unwrap();
    let fuel = w.vehicle(id).unwrap().fuel("gasoline");
    let report = plan.drive_vehicle(&mut w, checkout().3, 0, -1).unwrap();
    assert_eq!(report.edge, Some(West));
    assert_eq!(w.player(), p(117, 60));
    assert_eq!(w.active_zone(), "valley");
    let mut w = restore_road(&w);
    assert_eq!(w.vehicles().count(), 1);
    let car = w.boarded_vehicle().unwrap();
    assert_eq!(hp(car), hp(&before));
    assert!(car.fuel("gasoline") < fuel);
    assert_eq!(car.speed, -1);
    assert_eq!(w.npc(passenger).unwrap().zone, "valley");
    assert_eq!(w.npc(passenger).unwrap().hp, rider_hp - 1);
    for action in [Brake, Stop, Exit, Retrieve(bottle)] {
        w.vehicle_action(id, action).unwrap();
    }
    assert_eq!(w.contents(bottle).unwrap().id, water);
    assert!(w.cargo_item(bottle).is_none());
    assert!(w.vehicle_at(w.npc(passenger).unwrap().position).is_none());
    assert!(!w.is_vehicle_passenger(passenger));
    restore_road(&w);
}

/// A blocked non-driver mount, a parked bicycle and a living NPC each
/// reject the crossing without changing actors, fuel, map or clock.
#[test]
fn blocked_arrivals_restore_the_entire_previous_world() {
    let plan = Frontier::new(42);
    for blocker in [0, 1, 2] {
        let mut w = road_world();
        let mut dest = square(24, p(15, 15), None);
        let entry = plan
            .entry(RegionCoord::new(1, 0), dest.map(), East)
            .unwrap();
        let at = p(2, entry.y + 1);
        if blocker == 0 {
            dest = square(24, p(15, 15), Some(at));
        }
        w.enter_zone("frontier/1/0", Some(dest)).unwrap();
        if blocker == 1 {
            w.spawn_vehicle("bicycle", at, East, 0).unwrap();
        }
        if blocker == 2 {
            w.spawn_npc("friend", at).unwrap();
        }
        w.enter_zone("valley", None).unwrap();
        let id = w.spawn_vehicle("car", p(117, 60), East, 50).unwrap();
        start(&mut w, id);
        let saved = bytes(&w);
        let e = plan.drive_vehicle(&mut w, checkout().3, 0, 1).unwrap_err();
        assert!(e.to_string().contains("blocked vehicle entrance"), "{e:#}");
        assert_eq!(bytes(&w), saved);
    }
}

/// A real BN site must be generated once. Regenerate only the map baseline
/// when loading, then reverse to the original gate with the same vehicle id.
#[test]
fn first_arrival_uses_the_seeded_frontier() {
    let plan = Frontier::new(42);
    let mut w = road_world();
    let id = w
        .spawn_vehicle("bicycle_electric", p(118, 59), East, 80)
        .unwrap();
    start(&mut w, id);
    assert!(plan.drive_vehicle(&mut w, checkout().3, 0, 1).is_err());
    let mut w = square(120, p(118, 59), None);
    w.enable_vehicles(checkout().1, Calendar::default())
        .unwrap();
    let mut fresh = w.clone();
    let id = w
        .spawn_vehicle("bicycle_electric", p(118, 60), East, 80)
        .unwrap();
    start(&mut w, id);
    let report = plan.drive_vehicle(&mut w, checkout().3, 0, 1).unwrap();
    let dest = RegionCoord::new(1, 0);
    assert_eq!(w.active_zone(), dest.zone_id());
    let generated = plan.generate(checkout().0, checkout().3, dest).unwrap();
    assert_eq!(
        report.new_region.as_deref(),
        Some(generated.map_id.as_str())
    );
    let count = w.vehicles().count();
    let at = plan.entry(dest, &generated.generated.map, East).unwrap();
    let other = World::from_frontier(generated.generated, generated.seed, at).unwrap();
    fresh
        .restore_snapshot(&serde_json::from_slice(&bytes(&w)).unwrap(), |_| {
            Ok(other.clone())
        })
        .unwrap();
    assert_eq!(bytes(&fresh), bytes(&w));
    fresh.vehicle_action(id, Brake).unwrap();
    plan.drive_vehicle(&mut fresh, checkout().3, 0, -1).unwrap();
    assert_eq!(fresh.active_zone(), "valley");
    fresh.vehicle_action(id, Brake).unwrap();
    assert!(plan
        .drive_vehicle(&mut fresh, checkout().3, 0, 1)
        .unwrap()
        .new_region
        .is_none());
    assert_eq!(fresh.vehicles().count(), count);
    assert_eq!(fresh.boarded_vehicle().unwrap().id, id);
}

/// An F-35's forward side frame borders the nose at every diagonal heading.
/// Check BN vehicle.cpp's rotated mounts on the real hull and reload both rule sets.
#[test]
fn diagonal_fighter_frames_stay_beside_the_nose() {
    use crt_core::{Direction::*, Wave};
    let old = Wave::of_release("0.277.0").unwrap();
    for wave in [old, Wave::CURRENT] {
        let mut initial = plain(p(1, 1), None);
        initial.enable_wave(wave).unwrap();
        initial
            .enable_vehicles(checkout().1, Calendar::default())
            .unwrap();
        // BN rotate_to_world at 45, 135, 225 and 315 degrees.
        for (facing, frame, nose) in [
            (SouthEast, p(22, 21), p(22, 22)),
            (SouthWest, p(18, 21), p(18, 22)),
            (NorthWest, p(18, 19), p(18, 18)),
            (NorthEast, p(22, 19), p(22, 18)),
        ] {
            let mut w = initial.clone();
            let id = w
                .spawn_vehicle("plane_f35_lightning", p(20, 20), facing, 80)
                .unwrap();
            let restored = resume(initial.clone(), &w);
            for world in [&w, &restored] {
                let jet = world.vehicle(id).unwrap();
                let mut squares = std::collections::HashSet::new();
                for part in &jet.parts {
                    let at = jet.position(part.offset).unwrap();
                    assert_eq!(jet.mount_at(at), Some(part.offset));
                    assert_eq!(world.vehicle_at(at).unwrap().id, id);
                    squares.insert(at);
                }
                assert_eq!(squares.len(), 42);
                assert_eq!(jet.mount_at(nose), Some([2, 0]));
                if wave == old {
                    assert!(!squares.contains(&frame));
                    if facing == SouthWest {
                        assert_eq!(jet.position([1, 1]), Some(p(19, 20)));
                    }
                } else {
                    assert!(
                        squares.contains(&frame),
                        "{facing:?} frame missing at {frame:?}"
                    );
                    let side = if matches!(facing, SouthWest | NorthEast) {
                        1
                    } else {
                        -1
                    };
                    assert_eq!(jet.mount_at(frame), Some([1, side]));
                }
            }
        }
    }
}

/// A diagonal RV must reserve its outer front corner and put its side seat on
/// the same row as the driver. Try the same placement with and without a wall.
#[test]
fn diagonal_rv_reserves_its_full_width() {
    let yard = |wall| {
        let mut world = plain(p(1, 1), wall);
        world.enable_wave(crt_core::Wave::CURRENT).unwrap();
        world
            .enable_vehicles(checkout().1, Calendar::default())
            .unwrap();
        world
    };
    let corner = p(23, 22);
    let mut blocked = yard(Some(corner));
    let err = blocked
        .spawn_vehicle("rv", p(20, 20), SouthEast, 80)
        .unwrap_err();
    assert_eq!(err.to_string(), format!("blocked vehicle mount {corner:?}"));
    assert_eq!(blocked.vehicles().count(), 0);

    let mut open = yard(None);
    let id = open.spawn_vehicle("rv", p(20, 20), SouthEast, 80).unwrap();
    let restored = resume(yard(None), &open);
    let van = restored.vehicle(id).unwrap();
    assert!(van.occupies(corner));
    assert_eq!(van.mount_at(corner), Some([2, -1]));
    assert_eq!(van.position([0, 2]), Some(p(18, 20)));
    assert!(restored
        .mount_part_list(p(18, 20))
        .iter()
        .any(|&(_, part)| part == "seat"));
}

/// A full turn on the eight-direction lattice must never merge distinct
/// mounts. Exercise the live turn, high-speed braking and local edge stop.
#[test]
fn diagonal_mounts_and_stopping_distance() {
    let plan = Frontier::new(42);
    let mut w = game();
    let id = spawn(&mut w, "bicycle_electric", 90);
    start(&mut w, id);
    plan.drive_vehicle(&mut w, checkout().3, 1, 1).unwrap();
    assert_eq!(w.boarded_vehicle().unwrap().facing, SouthEast);
    assert_eq!(w.player(), p(11, 11));
    let mut w = resume(game(), &w);
    for _ in 0..3 {
        plan.drive_vehicle(&mut w, checkout().3, 0, 1).unwrap();
    }
    let charge = w.vehicle(id).unwrap().battery_j;
    assert_eq!(w.vehicle_action(id, Brake).unwrap().moved, 2);
    assert_eq!(w.vehicle(id).unwrap().speed, 2);
    assert_eq!(w.vehicle_action(id, Brake).unwrap().moved, 0);
    assert_eq!(w.vehicle(id).unwrap().battery_j, charge);
    let mut car = game();
    let id = car.spawn_vehicle("car", p(30, 30), East, 20).unwrap();
    let mut v = car.vehicle(id).unwrap().clone();
    let distinct = v
        .parts
        .iter()
        .map(|part| part.offset)
        .collect::<std::collections::HashSet<_>>()
        .len();
    for d in crt_core::Direction::ALL {
        v.facing = d;
        assert_eq!(
            v.parts
                .iter()
                .map(|p| v.position(p.offset).unwrap())
                .collect::<std::collections::HashSet<_>>()
                .len(),
            distinct
        );
    }
    let mut edge = plain(p(61, 9), None);
    edge.enable_vehicles(checkout().1, Calendar::default())
        .unwrap();
    let id = edge.spawn_vehicle("bicycle", p(62, 10), East, 0).unwrap();
    start(&mut edge, id);
    let report = edge.vehicle_action(id, drive(0, 1)).unwrap();
    assert_eq!(report.edge, Some(East));
    assert!(!report.collision);
    assert_eq!((edge.vehicle(id).unwrap().speed, edge.hp()), (0, 100));
}

/// Check a real headlamp's forward cone, shadow behind a wall, power draw
/// and opaque vehicle panels as both sight and projectile obstacles.
#[test]
fn working_headlamps_and_panels_affect_rays() {
    let mut w = plain(p(9, 9), Some(p(14, 10)));
    w.enable_vehicles(checkout().1, Calendar::default())
        .unwrap();
    let id = spawn(&mut w, "bicycle_electric", 50);
    assert!(!w.vehicle_illuminates(p(13, 10)));
    let before = w.vehicle(id).unwrap().battery_j;
    w.vehicle_action(id, ToggleLights).unwrap();
    assert!(w.vehicle_illuminates(p(13, 10)));
    assert!(!w.vehicle_illuminates(p(15, 10)));
    assert!(!w.vehicle_illuminates(p(6, 10)));
    assert!(w.vehicle(id).unwrap().battery_j < before);
    w.vehicle_action(id, ToggleLights).unwrap();
    assert!(!w.vehicle_illuminates(p(13, 10)));
    let custom=VehicleCatalog::from_json(&json!([
        {"type":"vehicle_part","id":"panel","item":"frame","durability":40,"flags":["OPAQUE","OBSTACLE"]},
        {"type":"vehicle","id":"barrier","parts":[{"x":0,"y":0,"part":"panel"}]}
    ]).to_string()).unwrap();
    let mut w = plain(p(9, 9), None);
    w.enable_vehicles(&custom, Calendar::default()).unwrap();
    w.spawn_vehicle("barrier", p(11, 9), East, 0).unwrap();
    assert!(w.sees(w.player(), p(11, 9)));
    assert!(w.map().sees(w.player(), p(12, 9)));
    assert!(!w.sees(w.player(), p(12, 9)));
    assert_eq!(w.projectile_path(p(12, 9)), [p(10, 9), p(11, 9)]);
}

/// An obstacle to the side of a diagonal wheel trajectory blocks its
/// swept corner even though the nominal destination cell is empty.
#[test]
fn diagonal_steering_cannot_clip_a_wall() {
    let mut w = plain(p(9, 9), Some(p(12, 11)));
    w.enable_vehicles(checkout().1, Calendar::default())
        .unwrap();
    let id = spawn(&mut w, "bicycle", 0);
    start(&mut w, id);
    let report = Frontier::new(42)
        .drive_vehicle(&mut w, checkout().3, 1, 1)
        .unwrap();
    assert!(report.collision);
    assert_eq!(report.moved, 0);
    assert_eq!(w.player(), p(10, 10));
    assert_eq!(w.vehicle(id).unwrap().speed, 0);
    assert!(w.vehicle_at(p(12, 11)).is_none());
}

/// One engine tick starts this motorcycle but cannot clear all three
/// mounts. A late failure must also discard the newly generated map.
#[test]
fn insufficient_fuel_cannot_commit_a_partial_crossing() {
    let plan = Frontier::new(42);
    let mut w = square(120, p(118, 59), None);
    w.enable_vehicles(checkout().1, Calendar::default())
        .unwrap();
    let id = w
        .spawn_vehicle("motorcycle_cross", p(118, 60), East, 0)
        .unwrap();
    let tank = w.place_single_by_id(p(119, 59), "jerrycan").unwrap();
    w.place_liquid(tank, checkout().0.item_kind("gasoline").unwrap(), 100)
        .unwrap();
    w.vehicle_action(
        id,
        Refuel {
            item: tank,
            amount: 4,
        },
    )
    .unwrap();
    start(&mut w, id);
    let before = bytes(&w);
    let err = plan.drive_vehicle(&mut w, checkout().3, 0, 1).unwrap_err();
    assert_eq!(
        err.downcast_ref::<crt_core::vehicles::DriveRefusal>(),
        Some(&crt_core::vehicles::DriveRefusal::OutOfFuel),
        "{err:#}"
    );
    assert_eq!(bytes(&w), before);
    assert_eq!(w.visited_zones().count(), 1);
    assert_eq!(w.vehicle(id).unwrap().fuel("gasoline"), 4);
}

/// A reproducible road sweep attempts every cardinal exit on genuine
/// generated sites. Blocked approaches and failed returns must be atomic.
#[test]
#[ignore = "seeded vehicle frontier sweep"]
fn seeded_road_vehicle_sweep() {
    use crt_core::Direction::{East, North, South, West};
    let (mut attempted, mut reached, mut returned) = (0, 0, 0);
    let mut reasons = BTreeMap::new();
    for seed in 0..32 {
        let plan = Frontier::new(seed);
        let initial = plan
            .generate(checkout().0, checkout().3, RegionCoord::VALLEY)
            .unwrap();
        for (dir, back) in [(East, West), (North, South), (West, East), (South, North)] {
            let map = &initial.generated.map;
            let gate = plan.exit(RegionCoord::VALLEY, map, dir).unwrap();
            let centre = gate.neighbor(back).unwrap();
            let Some(at) = crt_core::Direction::ALL
                .into_iter()
                .filter_map(|d| centre.neighbor(d))
                .find(|&p| {
                    p != gate && Some(p) != centre.neighbor(back) && map.standing_cost(p).is_some()
                })
            else {
                continue;
            };
            let mut w = World::new(map.clone(), at).unwrap();
            w.enable_vehicles(checkout().1, Calendar::default())
                .unwrap();
            let Ok(id) = w.spawn_vehicle("bicycle_electric", centre, dir, 90) else {
                continue;
            };
            attempted += 1;
            start(&mut w, id);
            let before = bytes(&w);
            let report = match plan.drive_vehicle(&mut w, checkout().3, 0, 1) {
                Ok(report) => report,
                Err(e) => {
                    let message = e.to_string();
                    let reason = message.split(" at ").next().unwrap();
                    *reasons.entry(reason.to_owned()).or_insert(0) += 1;
                    assert_eq!(bytes(&w), before);
                    continue;
                }
            };
            reached += 1;
            assert_eq!(report.edge, Some(dir));
            assert!(report.new_region.is_some());
            assert_eq!(w.visited_zones().count(), 2);
            w.vehicle_action(id, Brake).unwrap();
            let saved = bytes(&w);
            let Ok(report) = plan.drive_vehicle(&mut w, checkout().3, 0, -1) else {
                assert_eq!(bytes(&w), saved);
                continue;
            };
            returned += 1;
            assert_eq!(report.edge, Some(back));
            assert_eq!(w.active_zone(), "valley");
            assert_eq!(w.player(), centre);
            assert_eq!(w.boarded_vehicle().unwrap().id, id);
        }
    }
    eprintln!(
        "vehicle frontier sweep {attempted} attempted, {reached} reached, {returned} returned"
    );
    eprintln!("rejected crossings {reasons:?}");
    assert_eq!((attempted, reached, returned), (118, 90, 90));
}

/// A 90-degree building rotation moves both the sector-local vehicle
/// origin and its off-center mount before adding the floor offset.
#[test]
fn rotated_sibling_vehicles_keep_their_mounts() {
    use crt_core::overmap::SiteSection;
    let catalog = VehicleCatalog::from_json(
        &json!([
            {"type":"vehicle_part","id":"frame","item":"frame","durability":40},
            {"type":"vehicle","id":"sample","parts":[{"x":1,"y":0,"part":"frame"}]},
            {"type":"mapgen","om_terrain":[["left","right"]],"object":{"place_vehicles":[
                {"vehicle":"sample","x":5,"y":6,"status":0},
                {"vehicle":"sample","x":27,"y":3,"rotation":90,"status":0}
            ]}}
        ])
        .to_string(),
    )
    .unwrap();
    let mut w = plain(p(9, 9), None);
    w.enable_vehicles(&catalog, Calendar::default()).unwrap();
    let floor = [
        SiteSection {
            map: "left".into(),
            origin: p(0, 0),
            turns: 0,
        },
        SiteSection {
            map: "right".into(),
            origin: p(24, 0),
            turns: 1,
        },
    ];
    assert_eq!(
        w.populate_vehicle_sections(Some(&floor), 53).unwrap(),
        [1, 2]
    );
    assert_eq!(w.vehicle_at(p(6, 6)).unwrap().facing, East);
    let v = w.vehicle_at(p(43, 3)).unwrap();
    assert_eq!((v.origin, v.facing), (p(44, 3), West));
    assert!(w
        .populate_vehicle_sections(Some(&floor), 54)
        .unwrap()
        .is_empty());
    assert_eq!(w.vehicles().count(), 2);
}

/// At night the headlamp must illuminate an unseen tile immediately,
/// record its terrain, then leave only the memory after lights go out.
#[test]
fn headlights_change_real_sight_and_memory() {
    let clock = Calendar::new(15, 0, 91).unwrap();
    let mut w = plain(p(9, 9), None);
    w.enable_vehicles(checkout().1, clock).unwrap();
    let id = spawn(&mut w, "bicycle_electric", 70);
    w.enable_senses(clock).unwrap();
    let ahead = p(21, 10);
    assert!(!w.can_see(ahead) && w.remembered(ahead).is_none());
    w.vehicle_action(id, ToggleLights).unwrap();
    assert_eq!(w.light_at(ahead), 100);
    assert!(w.can_see(ahead) && w.remembered(ahead).is_some());
    w.vehicle_action(id, ToggleLights).unwrap();
    assert!(!w.can_see(ahead) && w.remembered(ahead).is_some());
}

/// A headlight of BN has a bonus of 8000 and a cone of 45 degrees. It fades
/// with the distance: 8000 / (30 e^1.15) = 84 and 8000 / (45 e^1.73) = 31.
/// Older games light a quarter of the circle evenly for twelve squares.
#[test]
fn a_headlight_reaches_far_in_a_narrow_cone() {
    // A night without a moon.
    let clock = Calendar::new(0, 0, 91).unwrap();
    let light = |wave| {
        let mut w = plain(p(9, 9), None);
        w.enable_wave(crt_core::Wave::of_release(wave).unwrap())
            .unwrap();
        w.enable_vehicles(checkout().1, clock).unwrap();
        let id = spawn(&mut w, "bicycle_electric", 70);
        w.enable_senses(clock).unwrap();
        w.vehicle_action(id, ToggleLights).unwrap();
        // The lamp is at (11, 10).
        [p(41, 10), p(56, 10), p(17, 12), p(17, 13), p(17, 15)].map(|at| w.light_at(at))
    };
    assert_eq!(light("0.211.0"), [84, 31, 255, 1, 1]);
    assert_eq!(light("0.210.0"), [1, 1, 100, 100, 100]);
    assert_eq!(light("0.209.0"), [1, 1, 100, 100, 100]);
}

/// Even an open neighboring street cannot enter a hospital through an
/// absent east gate. The stopped transfer must preserve every vehicle bit.
#[test]
fn hospital_has_no_vehicle_entrance_on_its_east_side() {
    use crt_core::overmap::Building;
    let (data, _, _, maps) = checkout();
    let sites = data.site_catalog().unwrap();
    let hospital = Building::new(&sites, data, maps, "hospital", 42).unwrap();
    assert!(hospital.gate(East).is_none());
    let plan = Frontier::new(42);
    let coord = RegionCoord::new(2, 0);
    let mut w = road_world();
    let gate = plan
        .exit(coord, square(24, p(7, 7), None).map(), West)
        .unwrap();
    let at = p(1, gate.y - 1);
    w.enter_zone(&Building::REGION.zone_id(), Some(square(24, p(4, 4), None)))
        .unwrap();
    w.enter_zone(&coord.zone_id(), Some(square(24, at, None)))
        .unwrap();
    let id = w
        .spawn_vehicle("bicycle_electric", p(1, gate.y), West, 90)
        .unwrap();
    start(&mut w, id);
    let before = bytes(&w);
    let err = plan
        .drive_with_site(&mut w, maps, Some(&hospital), drive(0, 1))
        .unwrap_err();
    assert!(err.to_string().contains("blocked road entrance"), "{err}");
    assert_eq!(bytes(&w), before);
    let report = plan.drive_vehicle(&mut w, maps, 0, 1).unwrap();
    assert_eq!(report.edge, Some(West));
}

fn workshop() -> World<'static> {
    let mut w = game();
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_settlement(Calendar::default()).unwrap();
    w.enable_vehicle_assembly().unwrap();
    w
}

/// The first frame uses construction rules, while each extension actually
/// needs the specified tool charges. Rejected work must not consume anything.
#[test]
fn start_and_extend_a_chassis_from_real_frames() {
    let mut w = workshop();
    let recipes = checkout().2;
    let skills = BTreeMap::from([("mechanics".into(), 2)]);
    let sites = [p(10, 9), p(10, 10)];
    let bench = p(8, 9);
    let frame = w.place_single_by_id(bench, "foldframe").unwrap();
    let second = w.place_single_by_id(bench, "foldframe").unwrap();
    let battery = w.place_single_by_id(bench, "medium_battery_cell").unwrap();
    w.set_initial_charge(battery, 100).unwrap();

    assert_eq!(w.initial_frames(), vec![("folding_frame", "foldframe")]);
    for (at, name) in [
        (w.player(), "folding_frame"),
        (bench, "folding_frame"),
        (sites[0], "frame_vertical"),
        (p(12, 8), "folding_frame"),
    ] {
        let before = bytes(&w);
        assert!(w.build_vehicle(at, name, recipes, &skills).is_err());
        assert_eq!(bytes(&w), before);
    }
    let (id, report) = w
        .build_vehicle(sites[0], "folding_frame", recipes, &skills)
        .unwrap();
    assert_eq!(report.elapsed, 60000);
    assert!(w.instance(frame).is_none());
    let extend = |offset| Install {
        part: "folding_frame".to_owned(),
        offset,
    };
    let before = bytes(&w);
    assert!(w
        .vehicle_work(id, extend([0, 1]), recipes, &skills)
        .is_err());
    assert_eq!(bytes(&w), before);
    w.place_single_by_id(bench, "goggles_welding").unwrap();
    w.place_single_by_id(bench, "welder").unwrap();
    let before = bytes(&w);
    assert!(w
        .vehicle_work(id, extend([-1, 1]), recipes, &skills)
        .is_err());
    assert!(w
        .vehicle_work(id, extend([0, 1]), recipes, &BTreeMap::new())
        .is_err());
    assert_eq!(bytes(&w), before);
    let report = w
        .vehicle_work(id, extend([0, 1]), recipes, &skills)
        .unwrap();
    assert_eq!(report.elapsed, 360_000);
    assert_eq!(w.battery(battery).unwrap().charges, 50);
    assert!(w.instance(second).is_none());
    assert_eq!(w.vehicle_at(sites[1]).unwrap().id, id);
    let mut w = resume(workshop(), &w);
    let saw = w.place_single_by_id(bench, "hacksaw").unwrap();
    assert!(w.instance(saw).is_some());
    let report = w.vehicle_work(id, Remove(1), recipes, &skills).unwrap();
    assert_eq!(report.produced.len(), 1);
    assert_eq!(
        w.item_id(w.instance(report.produced[0]).unwrap().kind),
        "foldframe"
    );
    assert!(w.vehicle_at(sites[1]).is_none());
    resume(workshop(), &w);
}

/// Folding replaces a whole vehicle with one weighted item. Walk with the
/// package, resume, refuse an obstructed placement, then deploy and drive.
#[test]
fn folding_keeps_mounts_weight_identity_and_placement_atomic() {
    let mut w = workshop();
    let id = spawn(&mut w, "bicycle_plastic", 0);
    let original = w.vehicle(id).unwrap().parts.clone();
    start(&mut w, id);
    let before = bytes(&w);
    assert!(w.fold_vehicle(id).is_err());
    assert_eq!(bytes(&w), before);
    w.vehicle_action(id, Stop).unwrap();
    w.vehicle_action(id, Exit).unwrap();
    let item = w.fold_vehicle(id).unwrap().produced[0];
    assert!(w.vehicles().next().is_none());
    assert!(w.vehicle_at(p(10, 10)).is_none());
    let pack = w.instance(item).unwrap();
    let size = w.dimensions(pack);
    assert!(size.0 > 1_000_000 && size.1 > 10_000);
    let mut w = resume(workshop(), &w);
    assert_eq!(w.pickup_preview(item), Outcome::NoStorage);
    let pos = w.player().neighbor(West).unwrap();
    let bag = w.place_single_by_id(pos, "duffelbag").unwrap();
    assert!(matches!(w.apply(Action::Pickup(bag)), Outcome::PickedUp(_)));
    if !w.instance(bag).unwrap().equipped {
        assert!(matches!(
            w.apply(Action::ToggleInstance(bag)),
            Outcome::Worn(_)
        ));
    }
    assert_eq!(w.apply(Action::Pickup(item)), Outcome::PickedUp(pack.kind));
    let old = w.player();
    let _ = w.apply(Action::Step(West));
    assert_ne!(old, w.player());
    assert_eq!(w.dimensions(w.instance(item).unwrap()), size);
    let mut w = resume(workshop(), &w);
    let before = bytes(&w);
    assert!(w.unfold_vehicle(id, w.player()).is_err());
    assert_eq!(bytes(&w), before);
    let origin = w.player().neighbor(South).unwrap();
    w.unfold_vehicle(id, origin).unwrap();
    assert!(w.instance(item).is_none());
    assert_eq!(w.vehicle(id).unwrap().parts, original);
    assert_eq!(w.vehicle_at(origin).unwrap().id, id);
    start(&mut w, id);
    assert_eq!(w.vehicle_action(id, drive(0, 1)).unwrap().moved, 1);
    resume(workshop(), &w);
}

/// An ordinary bicycle has rigid frames. A forged link or detached mount
/// in a custom vehicle snapshot must not turn an unrelated item into a bike.
#[test]
fn reject_rigid_folds_or_forged_assembly_snapshots() {
    let mut w = workshop();
    let id = spawn(&mut w, "bicycle", 0);
    let before = bytes(&w);
    assert!(w.fold_vehicle(id).is_err());
    assert_eq!(bytes(&w), before);
    let mut w = workshop();
    w.place_single_by_id(p(8, 9), "foldframe").unwrap();
    let (id, _) = w
        .build_vehicle(p(10, 9), "folding_frame", checkout().2, &BTreeMap::new())
        .unwrap();
    let item = w.fold_vehicle(id).unwrap().produced[0];
    let saved: Value = serde_json::from_slice(&bytes(&w)).unwrap();
    for n in 0..3 {
        let mut invalid = saved.clone();
        let v = &mut invalid["vehicles"]["vehicles"][0];
        match n {
            0 => v["folded_item"] = json!(item + 1),
            1 => {
                let mut detached = v["parts"][0].clone();
                detached["offset"] = json!([2, 0]);
                v["parts"].as_array_mut().unwrap().push(detached);
            }
            _ => v["parts"][0]["part"] = json!("saddle"),
        }
        let mut target = workshop();
        let before = bytes(&target);
        assert!(target
            .restore_snapshot(&serde_json::from_value(invalid).unwrap(), |_| Ok(plain(
                p(9, 9),
                None
            )))
            .is_err());
        assert_eq!(bytes(&target), before);
    }
}

/// A folded vehicle in a second vehicle occupies its real volume after a
/// reload. Unloading must restore the exact same transferable package.
#[test]
fn folded_chassis_uses_real_cargo_space() {
    let mut w = workshop();
    let host = spawn(&mut w, "bicycle", 0);
    let bag = w.place_single_by_id(p(8, 9), "duffelbag").unwrap();
    w.place_single_by_id(p(8, 9), "foldframe").unwrap();
    let (id, _) = w
        .build_vehicle(p(9, 8), "folding_frame", checkout().2, &BTreeMap::new())
        .unwrap();
    let item = w.fold_vehicle(id).unwrap().produced[0];
    let pack = w.instance(item).unwrap();
    let size = w.dimensions(pack);
    assert!(size.1 > 0);
    w.vehicle_action(host, Store(item)).unwrap();
    assert_eq!(w.vehicle_storage(host).unwrap().0, size.1);
    assert!(w.folded_vehicles().next().is_none());
    let mut w = resume(workshop(), &w);
    assert_eq!(w.vehicle_storage(host).unwrap().0, size.1);
    let before = bytes(&w);
    assert!(w.unfold_vehicle(id, p(9, 8)).is_err());
    assert_eq!(bytes(&w), before);
    assert!(matches!(w.apply(Action::Pickup(bag)), Outcome::PickedUp(_)));
    if !w.instance(bag).unwrap().equipped {
        assert!(matches!(
            w.apply(Action::ToggleInstance(bag)),
            Outcome::Worn(_)
        ));
    }
    w.vehicle_action(host, Retrieve(item)).unwrap();
    assert_eq!(w.dimensions(w.instance(item).unwrap()), size);
    assert!(!w.consume(pack.kind));
    w.unfold_vehicle(id, p(9, 8)).unwrap();
    assert_eq!(w.vehicle_at(p(9, 8)).unwrap().id, id);
    resume(workshop(), &w);
}

/// Damage in a saved custom frame must survive packing. Only a qualified
/// repair with three pieces of scrap and a charged welder restores its HP.
#[test]
fn custom_frame_damage_survives_folding_until_repaired() {
    let mut w = workshop();
    let bench = p(8, 9);
    for part in ["welder", "goggles_welding", "foldframe"] {
        w.place_single_by_id(bench, part).unwrap();
    }
    let battery = w.place_single_by_id(bench, "medium_battery_cell").unwrap();
    w.set_initial_charge(battery, 100).unwrap();
    let skills = BTreeMap::from([("mechanics".into(), 3)]);
    let recipes = checkout().2;
    let (id, _) = w
        .build_vehicle(p(10, 9), "folding_frame", recipes, &skills)
        .unwrap();
    let mut damaged: Value = serde_json::from_slice(&bytes(&w)).unwrap();
    damaged["vehicles"]["vehicles"][0]["parts"][0]["hp"] = json!(19);
    let mut w = workshop();
    w.restore_snapshot(&serde_json::from_value(damaged).unwrap(), |_| Ok(game()))
        .unwrap();
    w.fold_vehicle(id).unwrap();
    let mut w = resume(workshop(), &w);
    w.unfold_vehicle(id, p(9, 8)).unwrap();
    assert_eq!(w.vehicle(id).unwrap().parts[0].hp, 19);
    let before = bytes(&w);
    assert!(w.vehicle_work(id, Repair(0), recipes, &skills).is_err());
    assert_eq!(bytes(&w), before);
    let scrap = [0; 3].map(|_| w.place_single_by_id(bench, "scrap").unwrap());
    let report = w.vehicle_work(id, Repair(0), recipes, &skills).unwrap();
    assert_eq!(report.elapsed, 360_000);
    assert_eq!(w.vehicle(id).unwrap().parts[0].hp, 50);
    assert_eq!(w.battery(battery).unwrap().charges, 50);
    assert!(scrap.iter().all(|&object| w.instance(object).is_none()));
    resume(workshop(), &w);
}

/// A parked bicycle and the survivor experience the same weather here.
/// Check that the cargo drink continues to age while its map is inactive.
#[test]
fn food_temperature_follows_cargo_through_a_parked_zone() {
    let make = || {
        let mut w = game();
        w.enable_needs().unwrap();
        w.enable_environment(Calendar::default(), 42).unwrap();
        w.enable_food_temperature().unwrap();
        w
    };
    let mut w = make();
    let id = spawn(&mut w, "bicycle", 0);
    let milk = checkout().0.item_kind("milk").unwrap();
    let mut create = || {
        let host = w
            .place_single_by_id(w.player().neighbor(East).unwrap(), "bottle_plastic")
            .unwrap();
        w.place_liquid(host, milk, 1).unwrap();
        host
    };
    let bottle = create();
    let other = create();
    w.vehicle_action(id, Store(bottle)).unwrap();
    w.enter_zone("town", Some(plain(p(9, 9), None))).unwrap();
    w.advance_time(20_321).unwrap();
    let mut w = resume(make(), &w);
    w.enter_zone("valley", None).unwrap();
    bag(&mut w);
    w.vehicle_action(id, Retrieve(bottle)).unwrap();
    let age = w.food(bottle).unwrap().age_seconds;
    assert_eq!(age, w.food(other).unwrap().age_seconds);
    assert_ne!(age, w.elapsed_moves() / 100);
    resume(make(), &w);
}

/// Taking the controls puts the survivor aboard, and nothing is hauled there.
#[test]
fn boarding_a_vehicle_ends_a_haul() {
    let mut w = game();
    w.enable_wave(crt_core::Wave::CURRENT).unwrap();
    let id = spawn(&mut w, "bicycle", 0);
    let kind = w.map().catalog().item_kind("rock").unwrap();
    let rock = w.give_starting_item(kind).unwrap();
    let here = w.player();
    w.apply(Action::Drop {
        id: rock,
        count: 1,
        position: here,
    });
    assert!(w.toggle_haul().unwrap(), "{:?}", w.haul_check());
    start(&mut w, id);
    assert!(w.boarded_vehicle().is_some());
    assert!(!w.hauling());
}
