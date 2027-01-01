//! A system that exists only in tests uses every column of the table: a
//! machine that counts what happens to it, burns 30 watts, runs on a dynamo,
//! floats and passes damage on from part to part.
use super::*;
use crate::{
    crafting::RecipeCatalog,
    overmap::{Frontier, RegionCoord},
    vehicles::{
        damage::Blow,
        VehicleAction::{Board, Drive, Start},
        VehiclePart, VehicleWork,
    },
    Calendar, Catalog, Cell, DamageType, Direction,
    Direction::East,
    MapLibrary, MOVES_PER_TURN,
};
use serde_json::{json, Value};
use std::{collections::BTreeMap, sync::OnceLock};

/// What the machine remembers.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub(in crate::world::vehicles) struct Drill {
    on: bool,
    departures: u32,
    turns: u32,
    squares: u32,
    crossings: u32,
    /// The squares of each finished drive.
    arrivals: Vec<u8>,
    /// Moves of time that the machine has seen go by.
    passed: u64,
    broken: Vec<BrokenPart>,
    /// Vehicles and parts to hit from outside in the next step of a drive.
    aims: Vec<(u32, usize)>,
}

thread_local! {
    static POWER_CHECKS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// A row with no draw counts visits to the power hooks.
pub(in crate::world::vehicles) const IDLE: System = System {
    name: "idle",
    wave: 2,
    load: |_, _| {
        POWER_CHECKS.with(|checks| checks.set(checks.get() + 1));
        0
    },
    ..System::NONE
};

pub(in crate::world::vehicles) const DRILL: System = System {
    name: "drill",
    wave: 2,
    reads: &["drill_factor"],
    check: Some(|case| {
        if let Some(drill) = &case.vehicle.systems.drill {
            let powered = case.saved.supplied(case.vehicle);
            ensure!(!drill.on || powered, "a drill without power");
            ensure!(drill.passed <= case.world.elapsed_moves(), "a future drill");
        }
        for part in &case.vehicle.parts {
            let mounted = case.data.parts().contains_key(&part.part);
            let count = part.systems.drill.unwrap_or(1);
            ensure!(mounted && (1..=9).contains(&count), "an impossible drill");
        }
        Ok(())
    }),
    depart: |_, v, ride| {
        let wheels = v
            .working(ride.data)
            .filter(|(_, d)| d.flags.contains("WHEEL"));
        ensure!(
            wheels.count() > 0
                || (v.is_remote() && v.has_drone_rotors(ride.data))
                || v.has_lift(ride.data)
                || v.is_boat_only(ride.data),
            "a drive without wheels, rotors or lift"
        );
        note(v, |drill| drill.departures += 1);
        Ok(())
    },
    step: |world, v, _, step| {
        let mut aims = vec![];
        note(v, |drill| {
            match step {
                Step::Turn => drill.turns += 1,
                Step::Square => drill.squares += 1,
                Step::Crossing => drill.crossings += 1,
            }
            aims = std::mem::take(&mut drill.aims);
        });
        for (vehicle, part) in aims {
            // As a monster that explodes under the wheels would do.
            let broken = world.damage_vehicle_part(vehicle, part, DamageType::True, 500)?;
            ensure!(broken.is_empty(), "reported before the end of the drive");
        }
        Ok(())
    },
    arrive: |_, v, ride| {
        note(v, |drill| drill.arrivals.push(ride.report.moved));
        Ok(())
    },
    pass: |world, id, start| {
        let time = world.elapsed_moves() - start;
        note(world.vehicle_mut(id), |drill| drill.passed += time);
    },
    load: |v, _| {
        let on = v.systems.drill.as_ref().is_some_and(|drill| drill.on);
        if on {
            30
        } else {
            0
        }
    },
    supply: |_, v, data, second| {
        v.working(data)
            .any(|(_, d)| d.flags.contains("DRILL_DYNAMO"))
            .then(|| [0, 100, 10][(second / 60 % 3) as usize])
    },
    dark: |v| note(v, |drill| drill.on = false),
    ground: |world, v, map, at| {
        let data = &world.fleet.as_ref()?.data;
        let deep = crate::world::vehicles::afloat(map, at);
        v.working(data)
            .any(|(_, d)| d.flags.contains("DRILL_HULL"))
            .then_some(if deep {
                Ground::Open(6)
            } else {
                Ground::Barred
            })
    },
    rest: crate::world::vehicles::afloat,
    broken: |world, part| {
        note(world.vehicle_mut(part.vehicle), |drill| {
            drill.broken.push(part.clone());
        });
        let v = world.vehicle(part.vehicle).unwrap();
        assert_eq!(v.parts[part.part].hp, 0, "reported, but still whole");
        if v.parts[part.part].part == "fuse" {
            // Both neighbours, so that each fuse is also hit again later.
            for next in [part.part.wrapping_sub(1), part.part + 1] {
                let _ = world.damage_vehicle_part(part.vehicle, next, DamageType::Heat, 500);
            }
        }
    },
    detach: |v, part| {
        ensure!(v.parts[part].systems.drill.is_none(), "drill in use");
        Ok(())
    },
};

fn note(v: &mut Vehicle, change: impl FnOnce(&mut Drill)) {
    if let Some(drill) = &mut v.systems.drill {
        change(drill);
    }
}

fn data() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        let things = json!([
            {"type":"terrain","id":"t_road","name":"road","symbol":".","move_cost":2,
                "flags":["TRANSPARENT","FLAT"]},
            {"type":"terrain","id":"t_lake","name":"lake","symbol":"~","move_cost":8,
                "flags":["TRANSPARENT","LIQUID","SWIMMABLE","DEEP_WATER"]},
            {"type":"GENERIC","id":"plate","name":"plate","volume":"1 L","weight":"10 kg"},
            {"type":"GENERIC","id":"generic_folded_vehicle","name":"folded vehicle",
                "volume":"1 L","weight":"1 kg","use_action":["UNFOLD_GENERIC"]},
            {"type":"MAGAZINE","id":"pack","name":"pack","volume":"1 L","weight":"5 kg",
                "ammo_type":"battery","capacity":500,"flags":["RECHARGE"]}
        ]);
        Catalog::from_json(&things.to_string()).unwrap()
    })
}

fn cars(factor: u32) -> VehicleCatalog {
    let part = |id: &str, item: &str, location: &str, flags: Value| {
        json!({"type":"vehicle_part","id":id,"item":item,"symbol":"#","durability":100,
            "location":location,"flags":flags,"folded_volume":"1 L",
            "requirements":{"install":{"time":100},"removal":{"time":100}}})
    };
    let mut motor = part("motor", "plate", "", json!(["ENGINE"]));
    motor["power"] = json!(50);
    motor["fuel_type"] = json!("battery");
    motor["energy_consumption"] = json!(40);
    motor["drill_factor"] = json!(factor);
    let body = json!(["frame", "seat", "wheel", "motor", "pack"]);
    let with = |more: &str| {
        let mut parts = body.clone();
        parts.as_array_mut().unwrap().push(json!(more));
        parts
    };
    let model = |id: &str, parts: Value| {
        json!({"type":"vehicle","id":id,"name":id,"parts":[
            {"x":0,"y":0,"parts":parts},{"x":-1,"y":0,"parts":["frame","wheel"]}]})
    };
    let rows = json!([
        part("frame", "plate", "structure", json!(["FOLDABLE", "MOUNTABLE"])),
        part("seat", "plate", "", json!(["FOLDABLE", "BOARDABLE", "SEAT", "CONTROLS"])),
        part("wheel", "plate", "", json!(["WHEEL", "STEERABLE"])),
        part("pack", "pack", "", json!([])),
        part("dynamo", "plate", "", json!(["DRILL_DYNAMO"])),
        part("hull", "plate", "", json!(["FOLDABLE", "DRILL_HULL"])),
        part("fuse", "plate", "", json!([])),
        motor,
        model("cart", body.clone()),
        model("mill", with("dynamo")),
        model("boat", with("hull")),
        {"type":"vehicle","id":"raft","name":"raft","parts":[
            {"x":0,"y":0,"parts":["frame","seat","hull"]}]},
        {"type":"vehicle","id":"bomb","name":"bomb","parts":[
            {"x":0,"y":0,"parts":["fuse","fuse","fuse","frame","fuse"]}]}
    ]);
    VehicleCatalog::from_json(&rows.to_string()).unwrap()
}

fn p(x: u16, y: u16) -> Point {
    Point { x, y }
}

/// Dry land in the west, a lake from column 20 on.
fn shore(wave: Option<Wave>, factor: u32) -> World<'static> {
    let cell = |id| Cell {
        terrain: data().terrain(id).unwrap(),
        furniture: None,
    };
    let row = |x| cell(if x < 20 { "t_road" } else { "t_lake" });
    let cells = (0..40 * 40).map(|i| row(i % 40)).collect();
    let mut w = World::new(Map::from_cells(data(), 40, 40, cells), p(5, 4)).unwrap();
    if let Some(wave) = wave {
        w.enable_wave(wave).unwrap();
    }
    w.enable_vehicles(&cars(factor), Calendar::default())
        .unwrap();
    w.enable_vehicle_assembly().unwrap();
    w
}

/// A shore with one vehicle beside the player.
fn parked(model: &str) -> World<'static> {
    let mut w = shore(Some(Wave::CURRENT), 1);
    w.spawn_vehicle(model, p(5, 5), East, 100).unwrap();
    w.vehicle_mut(1).systems.drill = Some(Drill::default());
    w
}

fn save(w: &World<'_>) -> Value {
    serde_json::to_value(w.snapshot().unwrap()).unwrap()
}

fn load(mut fresh: World<'static>, saved: &Value) -> Result<World<'static>> {
    let saved = serde_json::from_value(saved.clone())?;
    fresh.restore_snapshot(&saved, |_| unreachable!())?;
    Ok(fresh)
}

fn drill<'a>(w: &'a World<'_>) -> &'a Drill {
    w.vehicle(1).unwrap().systems.drill.as_ref().unwrap()
}

fn go(w: &mut World<'_>, steer: i8) -> VehicleReport {
    w.vehicle_action(1, Drive { steer, throttle: 1 }).unwrap()
}

/// Every row must say when its rules begin and must not share its name. A row
/// without a wave would run in games that are older than the system.
#[test]
fn every_row_has_a_name_and_a_wave() {
    let names: std::collections::BTreeSet<_> = SYSTEMS.iter().map(|row| row.name).collect();
    assert_eq!(names.len(), SYSTEMS.len());
    assert!(SYSTEMS.iter().all(|row| !row.name.is_empty()));
    // Wave 2 brought the table.
    assert!(SYSTEMS.iter().all(|row| row.wave >= 2));
    assert!(keeper("drill").is_ok());
    assert!(keeper("nobody").is_err());
}

/// The hooks of a drive see each turn, square and end once, and what they
/// write into the moving copy is still there afterwards. Saving after every
/// action gives the same vehicle as playing on.
#[test]
fn a_drive_calls_each_hook_in_step_and_survives_a_save() {
    let mut w = parked("cart");
    for action in [Board, Start] {
        w.vehicle_action(1, action).unwrap();
    }
    let mut resumed = w.clone();
    let mut squares = 0;
    let mut finished = vec![];
    for (n, steer) in [0, 1, 0].into_iter().enumerate() {
        let report = go(&mut w, steer);
        squares += u32::from(report.moved);
        finished.push(report.moved);
        let seen = drill(&w);
        assert_eq!(seen.departures as usize, n + 1);
        // One action turns by 90 degrees in two steps.
        assert_eq!(seen.turns, if n == 0 { 0 } else { 2 });
        assert_eq!(seen.squares, squares);
        assert_eq!(seen.arrivals, finished);
        assert_eq!(seen.crossings, 0);

        go(&mut resumed, steer);
        let saved = save(&resumed);
        resumed = load(shore(Some(Wave::CURRENT), 1), &saved).unwrap();
        assert_eq!(save(&resumed), save(&w));
    }
    assert!(squares > 3);
    assert_eq!(drill(&w).passed, w.elapsed_moves());
}

/// A campaign from before the wave never calls a row, also when a vehicle has
/// its parts, and refuses a save that brings the state along.
#[test]
fn an_older_campaign_has_no_systems() {
    let newer = save(&parked("mill"));
    for wave in [
        None,
        Wave::of_release("0.207.0"),
        Wave::of_release("0.208.0"),
    ] {
        let mut w = shore(wave, 1);
        w.spawn_vehicle("mill", p(5, 5), East, 0).unwrap();
        w.spawn_vehicle("boat", p(5, 8), East, 0).unwrap();
        w.advance_time(MOVES_PER_TURN * 600).unwrap();
        assert_eq!(w.vehicle(1).unwrap().battery_j, 0);
        let saved = save(&w);
        assert!(!saved.to_string().contains("systems"));
        assert_eq!(save(&load(shore(wave, 1), &saved).unwrap()), saved);

        let mut mixed = saved.clone();
        mixed["vehicles"]["vehicles"][0]["systems"] =
            newer["vehicles"]["vehicles"][0]["systems"].clone();
        let error = load(shore(wave, 1), &mixed).unwrap_err();
        assert!(error.to_string().contains("rules of wave 2"), "{error}");
        mixed["vehicles"]["vehicles"][0]["systems"] = json!({});
        mixed["vehicles"]["vehicles"][0]["parts"][0]["systems"] = json!({"drill": 3});
        let error = load(shore(wave, 1), &mixed).unwrap_err();
        assert!(error.to_string().contains("rules of wave 2"), "{error}");
    }
}

/// A row's own check sees every vehicle of a save, and a field that no build
/// knows is refused before that.
#[test]
fn a_save_must_explain_the_state_of_a_system() {
    let mut w = parked("cart");
    w.vehicle_mut(1).systems.drill.as_mut().unwrap().on = true;
    w.vehicle_mut(1).parts[2].systems.drill = Some(4);
    let good = save(&w);
    let fresh = || shore(Some(Wave::CURRENT), 1);
    assert_eq!(save(&load(fresh(), &good).unwrap()), good);
    for (place, value) in [
        ("/battery_j", json!(0)),
        ("/systems/drill/passed", json!(1)),
        ("/systems/other", json!(1)),
        ("/parts/2/systems/drill", json!(10)),
        ("/parts/2/systems/other", json!(1)),
    ] {
        let mut bad = good.clone();
        let vehicle = &mut bad["vehicles"]["vehicles"][0];
        let (parent, key) = place.rsplit_once('/').unwrap();
        vehicle.pointer_mut(parent).unwrap()[key] = value;
        assert!(load(fresh(), &bad).is_err(), "{place}");
    }
}

/// An idle cart needs no power scans during a long wait. Count the calls
/// over sixty separate turns, then switch on a load and check its charge.
#[test]
fn idle_cart_skips_power_hooks_until_a_load_starts() {
    let mut w = shore(Some(Wave::CURRENT), 1);
    w.spawn_vehicle("cart", p(5, 5), East, 100).unwrap();
    let charge = w.vehicle(1).unwrap().battery_j;
    POWER_CHECKS.with(|checks| checks.set(0));
    for _ in 0..60 {
        w.advance_time(MOVES_PER_TURN).unwrap();
    }
    assert_eq!(POWER_CHECKS.with(std::cell::Cell::get), 0);
    assert_eq!(w.vehicle(1).unwrap().battery_j, charge);
    w.vehicle_mut(1).systems.drill = Some(Drill {
        on: true,
        ..Drill::default()
    });
    w.advance_time(MOVES_PER_TURN).unwrap();
    assert_eq!(POWER_CHECKS.with(std::cell::Cell::get), 1);
    assert_eq!(w.vehicle(1).unwrap().battery_j, charge - 30);
}

/// The dynamo gives 0, 100 and 10 watts in turn, one minute each, and the
/// machine takes 30. One long wait, many short ones across the minutes and a
/// save in between must end with the same charge, alone and on a cable.
#[test]
fn loads_and_sources_do_not_depend_on_how_time_is_cut() {
    for cabled in [false, true] {
        let mut w = parked("mill");
        if cabled {
            w.spawn_vehicle("cart", p(5, 8), East, 0).unwrap();
        }
        let v = w.vehicle_mut(1);
        v.battery_j = 9000;
        v.systems.drill.as_mut().unwrap().on = true;
        if cabled {
            join(&mut w);
        }
        let mut short = w.clone();
        w.advance_time(MOVES_PER_TURN * 420).unwrap();
        for seconds in [1, 58, 7, 120, 54, 100, 80] {
            short.advance_time(MOVES_PER_TURN * seconds).unwrap();
            if !cabled {
                short = load(shore(Some(Wave::CURRENT), 1), &save(&short)).unwrap();
            }
        }
        // Seven minutes: 9000 - 1800 + 4200 - 1200 - 1800 + 4200 - 1200 - 1800.
        let total: u64 = w.vehicles().map(|v| v.battery_j).sum();
        assert_eq!(total, 9600, "cabled {cabled}");
        assert!(drill(&w).on);
        assert_eq!(save(&w), save(&short));
    }
}

/// Lay a cable between the first two vehicles without its spool.
fn join(w: &mut World<'_>) {
    let link =
        json!({"a":1,"b":2,"mount_a":[0,0],"mount_b":[0,0],"item":1,"cable":"wire","reach":9});
    let cables = json!({"rules":0,"links":[link]});
    w.fleet.as_mut().unwrap().state.cables = Some(serde_json::from_value(cables).unwrap());
}

/// An empty battery switches the machine off for good, alone and on a cable,
/// and so does the loss of the battery by damage.
#[test]
fn a_blackout_switches_a_system_off() {
    for cabled in [false, true] {
        let mut w = parked("cart");
        w.spawn_vehicle("cart", p(5, 8), East, 0).unwrap();
        if cabled {
            join(&mut w);
        }
        let v = w.vehicle_mut(1);
        v.battery_j = 90;
        v.systems.drill.as_mut().unwrap().on = true;
        w.advance_time(MOVES_PER_TURN * 2).unwrap();
        assert!(drill(&w).on);
        w.advance_time(MOVES_PER_TURN * 2).unwrap();
        assert!(!drill(&w).on);
        assert_eq!(w.vehicle(1).unwrap().battery_j, 0);
    }
    let mut w = parked("cart");
    w.vehicle_mut(1).systems.drill.as_mut().unwrap().on = true;
    let broken = w.damage_vehicle_part(1, 4, DamageType::Bash, 200).unwrap();
    assert_eq!(broken.len(), 1);
    assert!(!drill(&w).on);
    load(shore(Some(Wave::CURRENT), 1), &save(&w)).unwrap();
}

/// A hull floats and runs aground, a cart does the opposite, and a save on the
/// lake opens again. Without the row the same save has a vehicle in deep water.
#[test]
fn a_system_decides_which_ground_carries_a_vehicle() {
    let at = |w: &World<'_>, model: &str, x| {
        let mut v = Vehicle::new(9, model, "valley", p(x, 5), East);
        let cars = &w.fleet.as_ref().unwrap().data;
        let mounts = &cars.prototypes()[model].parts;
        v.parts = mounts
            .iter()
            .map(|m| VehiclePart::new(&m.part, m.offset, 100))
            .collect();
        w.rolling_cost(&v, w.map(), p(x, 5))
    };
    let w = shore(Some(Wave::CURRENT), 1);
    assert_eq!((at(&w, "cart", 5), at(&w, "cart", 25)), (Some(2), None));
    assert_eq!((at(&w, "boat", 5), at(&w, "boat", 25)), (None, Some(6)));
    let old = shore(None, 1);
    assert_eq!((at(&old, "boat", 5), at(&old, "boat", 25)), (Some(2), None));

    let mut w = parked("boat");
    w.vehicle_mut(1).origin = p(25, 5);
    w.refresh_vehicle_sight();
    w.player = p(25, 5);
    for action in [Board, Start] {
        w.vehicle_action(1, action).unwrap();
    }
    assert_eq!(go(&mut w, 0).moved, 1);
    let saved = save(&w);
    let mut w = load(shore(Some(Wave::CURRENT), 1), &saved).unwrap();
    assert_eq!(go(&mut w, 0).moved, 2);
    let mut plain = saved.clone();
    let vehicle = &mut plain["vehicles"]["vehicles"][0];
    vehicle.as_object_mut().unwrap().remove("systems");
    assert!(load(shore(None, 1), &plain).is_err());

    // Turn round by two right angles and run onto the beach.
    let mut crash = go(&mut w, 1);
    for steer in [1, 0, 0, 0, 0] {
        if !crash.collision {
            crash = go(&mut w, steer);
        }
    }
    assert!(crash.collision);
    assert_eq!(w.vehicle(1).unwrap().origin.x, 20);
}

/// Where a vehicle may drive is a stricter question than where it may lie. A
/// boat that stands on the beach or loses its hull on the lake cannot drive,
/// but the game got there by its own rules, so each save must open again.
#[test]
fn a_vehicle_that_cannot_drive_where_it_lies_can_still_be_saved() {
    let fresh = || shore(Some(Wave::CURRENT), 1);
    let again = |w: &World<'_>| {
        let saved = save(w);
        let resumed = load(fresh(), &saved).unwrap();
        assert_eq!(save(&resumed), saved);
        resumed
    };
    let mut w = again(&parked("boat"));
    for action in [Board, Start] {
        w.vehicle_action(1, action).unwrap();
    }
    let stuck = go(&mut w, 0);
    assert_eq!((stuck.moved, stuck.collision), (0, true));
    again(&w);

    // Only what floats can be set down on the lake.
    let mut w = fresh();
    assert!(w.spawn_vehicle("cart", p(25, 5), East, 100).is_err());
    w.spawn_vehicle("boat", p(25, 5), East, 100).unwrap();
    w.player = p(25, 4);
    for action in [Board, Start] {
        w.vehicle_action(1, action).unwrap();
    }
    assert_eq!(go(&mut w, 0).moved, 1);
    let hull = 5;
    let broken = w.damage_vehicle_part(1, hull, DamageType::Bash, 500);
    assert_eq!(broken.unwrap()[0].part, hull);
    let mut w = again(&w);
    let stuck = go(&mut w, 0);
    assert_eq!((stuck.moved, stuck.collision), (0, true));
    again(&w);
}

/// Unfolding a raft and adding a frame to it ask the same question as driving:
/// both work on the lake with a hull and fail without one.
#[test]
fn a_boat_can_be_unfolded_and_extended_on_the_water() {
    let recipes = RecipeCatalog::default();
    let frame = || VehicleWork::Install {
        part: "frame".into(),
        offset: [0, 1],
    };
    for floats in [true, false] {
        let mut w = shore(Some(Wave::CURRENT), 1);
        w.spawn_vehicle("raft", p(18, 5), East, 0).unwrap();
        w.player = p(19, 5);
        w.place_single_by_id(p(19, 4), "plate").unwrap();
        w.fold_vehicle(1).unwrap();
        if !floats {
            w.vehicle_mut(1).parts[2].hp = 0;
        }
        let unfolded = w.unfold_vehicle(1, p(20, 5));
        assert_eq!(unfolded.is_ok(), floats, "{unfolded:?}");
        if floats {
            let added = w.vehicle_work(1, frame(), &recipes, &BTreeMap::new());
            added.unwrap();
            assert!(w.vehicle(1).unwrap().occupies(p(20, 6)));
        }
        let saved = save(&w);
        load(shore(Some(Wave::CURRENT), 1), &saved).unwrap();
    }
}

/// What: a carried package unfolds under the survivor from the use menu. Why:
/// BN `iuse::unfold_generic`. How: fold a raft on land, take the package,
/// refuse it where another raft lies, use it on the free road and load the save.
#[test]
fn a_package_unfolds_under_the_survivor() {
    const ACTION: &str = "UNFOLD_GENERIC";
    let mut w = shore(Some(Wave::CURRENT), 1);
    w.spawn_vehicle("raft", p(5, 5), East, 0).unwrap();
    let item = w.fold_vehicle(1).unwrap().produced[0];
    assert!(w.use_device(item, ACTION, false).is_err(), "not carried");
    let taken = w.pickup(item);
    assert!(matches!(taken, crate::Outcome::PickedUp(_)), "{taken:?}");

    let mut full = w.clone();
    full.spawn_vehicle("raft", p(4, 4), East, 0).unwrap();
    full.player = p(4, 4);
    let refused = full.use_device(item, ACTION, false).unwrap();
    assert_eq!(refused, Err(crate::DeviceDenial::NoRoom));

    // A swimmer unfolds it on the deep water below.
    let mut swims = w.clone();
    swims.player = water(&w);
    for mut w in [w, swims] {
        let lines = w.use_device(item, ACTION, false).unwrap().unwrap();
        assert_eq!(lines, [crate::DeviceLine::Unfolded(1)]);
        assert!(w.vehicle(1).unwrap().occupies(w.player));
        assert!(w.instance(item).is_none());
        let saved = save(&w);
        let resumed = load(shore(Some(Wave::CURRENT), 1), &saved).unwrap();
        assert_eq!(save(&resumed), saved);
    }
}

fn water(w: &World) -> Point {
    let all = (0..24).flat_map(|y| (0..24).map(move |x| p(x, y)));
    let mut deep = all.filter(|&at| super::super::afloat(&w.map, at));
    deep.next().expect("a lake")
}

/// Sail over the edge of the map onto the lake of the next one. The hooks see
/// one crossing and no square, their state moves along, and the row decides on
/// the squares beyond the edge too: dry land there turns the boat back.
#[test]
fn a_boat_crosses_the_edge_of_a_map() {
    let next = |terrain: &str| {
        let cell = Cell {
            terrain: data().terrain(terrain).unwrap(),
            furniture: None,
        };
        let map = Map::from_cells(data(), 24, 24, vec![cell; 24 * 24]);
        World::new(map, p(12, 12)).unwrap()
    };
    let gates = |at: RegionCoord| {
        let (west, east) = (p(0, 5), p(39, 5));
        Some(if at == RegionCoord::VALLEY {
            [None, Some(east), None, None]
        } else {
            [None, None, None, Some(west)]
        })
    };
    for terrain in ["t_lake", "t_road"] {
        let mut w = shore(Some(Wave::CURRENT), 1);
        w.enter_zone("frontier/1/0", Some(next(terrain))).unwrap();
        w.enter_zone("valley", None).unwrap();
        w.spawn_vehicle("boat", p(39, 5), East, 100).unwrap();
        w.vehicle_mut(1).systems.drill = Some(Drill::default());
        w.player = p(39, 4);
        for action in [Board, Start] {
            w.vehicle_action(1, action).unwrap();
        }
        let before = save(&w);
        let forward = Drive {
            steer: 0,
            throttle: 1,
        };
        let maps = MapLibrary::default();
        let sailed = Frontier::new(42).drive_with_gates(&mut w, &maps, forward, gates);
        if terrain == "t_road" {
            let error = sailed.unwrap_err().to_string();
            assert!(error.contains("entrance by terrain"), "{error}");
            assert_eq!(save(&w), before);
            continue;
        }
        let report = sailed.unwrap();
        assert_eq!(report.edge, Some(East));
        let v = w.vehicle(1).unwrap();
        assert_eq!((v.zone.as_str(), v.origin), ("frontier/1/0", p(1, 5)));
        let seen = drill(&w);
        assert_eq!((seen.departures, seen.crossings, seen.squares), (1, 1, 0));
        assert_eq!(seen.arrivals, [report.moved]);

        let saved = save(&w);
        let mut resumed = shore(Some(Wave::CURRENT), 1);
        let snapshot = serde_json::from_value(saved.clone()).unwrap();
        resumed
            .restore_snapshot(&snapshot, |_| Ok(next("t_lake")))
            .unwrap();
        assert_eq!(save(&resumed), saved);
        assert_eq!(go(&mut resumed, 0).moved, 2);
        assert_eq!(drill(&resumed).squares, 2);
    }
}

/// Each fuse sets off its neighbours, which hit back at it. Every part still
/// breaks and is reported once, so the chain ends.
#[test]
fn a_chain_of_broken_parts_reports_each_once() {
    let mut w = parked("bomb");
    let broken = w.damage_vehicle_part(1, 1, DamageType::Heat, 500).unwrap();
    let order: Vec<_> = broken.iter().map(|b| b.part).collect();
    // The frame passes nothing on, so the last fuse stays whole.
    assert_eq!(order, [1, 0, 2, 3]);
    assert_eq!(drill(&w).broken, broken);
    assert_eq!(w.vehicle(1).unwrap().parts[4].hp, 100);
    let again = w.damage_vehicle_part(1, 1, DamageType::Heat, 500).unwrap();
    assert!(again.is_empty());
    load(shore(Some(Wave::CURRENT), 1), &save(&w)).unwrap();
}

/// A crash reports its broken parts in the action and calls the hook after
/// the vehicle is back in the world. The other cart breaks by the same call.
#[test]
fn a_crash_tells_the_systems_of_both_vehicles() {
    let mut w = parked("cart");
    w.spawn_vehicle("cart", p(12, 5), East, 100).unwrap();
    w.vehicle_mut(2).systems.drill = Some(Drill::default());
    for id in [1, 2] {
        for part in &mut w.vehicle_mut(id).parts {
            part.hp = part.hp.min(if part.part == "wheel" { 5 } else { 100 });
        }
    }
    for action in [Board, Start] {
        w.vehicle_action(1, action).unwrap();
    }
    let mut report = go(&mut w, 0);
    assert!(report.broken.is_empty());
    while !report.collision {
        report = go(&mut w, 0);
    }
    let hit: Vec<_> = report.broken.iter().map(|b| (b.vehicle, b.part)).collect();
    // The rear mount of the parked cart, the front mount of the moving one.
    assert_eq!(hit, [(2, 6), (1, 2)]);
    assert_eq!(drill(&w).broken, report.broken[1..]);
    let other = w.vehicle(2).unwrap().systems.drill.as_ref().unwrap();
    assert_eq!(other.broken, report.broken[..1]);
    assert_eq!(report.broken[0].position, p(11, 5));
}

/// A part in use can be neither taken off nor folded away, and a machine that
/// runs keeps the vehicle from being folded. Each time only the reason goes
/// away, and the same work then succeeds.
#[test]
fn a_system_can_hold_on_to_its_part() {
    let recipes = RecipeCatalog::default();
    let mut w = shore(Some(Wave::CURRENT), 1);
    w.spawn_vehicle("raft", p(5, 5), East, 0).unwrap();
    let hull = 2;
    let remove = |w: &mut World<'_>| {
        w.vehicle_work(1, VehicleWork::Remove(hull), &recipes, &BTreeMap::new())
    };
    w.vehicle_mut(1).parts[hull].systems.drill = Some(1);
    let before = save(&w);
    let error = remove(&mut w).unwrap_err();
    assert_eq!(error.to_string(), "drill in use");
    let error = w.fold_vehicle(1).unwrap_err();
    assert_eq!(error.to_string(), "drill in use");
    assert_eq!(save(&w), before);
    w.vehicle_mut(1).parts[hull].systems = PartSystems::default();
    assert_eq!(remove(&mut w.clone()).unwrap().produced.len(), 1);

    let machine = |on| {
        Some(Drill {
            on,
            ..Drill::default()
        })
    };
    w.vehicle_mut(1).systems.drill = machine(true);
    let error = w.fold_vehicle(1).unwrap_err();
    assert!(error.to_string().starts_with("switch off"), "{error}");
    w.vehicle_mut(1).systems.drill = machine(false);
    assert_eq!(w.fold_vehicle(1).unwrap().produced.len(), 1);
}

/// The rules of a game cover the BN fields that its systems read. An older
/// game is bound to none of them, so the same change leaves it alone.
#[test]
fn a_field_binds_only_games_that_read_it() {
    assert_eq!(cars(1).0.hash, cars(2).0.hash);
    let rules = |wave, factor| save(&shore(wave, factor))["vehicles"]["rules"].clone();
    assert_eq!(rules(None, 1), rules(None, 2));
    assert_ne!(rules(Some(Wave::CURRENT), 1), rules(Some(Wave::CURRENT), 2));
    let saved = save(&parked("cart"));
    assert!(load(shore(Some(Wave::CURRENT), 2), &saved).is_err());
    let cars = cars(7);
    let motor = &cars.parts()["motor"];
    assert_eq!(motor.extra.get("drill_factor").unwrap(), Some(7u32));
    assert_eq!(motor.extra.get::<u32>("power").unwrap(), None);
    assert!(motor.extra.get::<String>("drill_factor").is_err());
}

/// A blow that a hook strikes at the moving vehicle waits until the drive is
/// over, like every other one.
#[test]
fn parts_struck_during_an_action_wait_for_its_end() {
    let mut w = parked("cart");
    let cars = cars(1);
    let mut v = w.vehicle(1).unwrap().clone();
    let blow = Blow::new(DamageType::True, 100, 50);
    w.strike_part(&mut v, &cars, 2, blow);
    w.strike_part(&mut v, &cars, 2, blow);
    assert_eq!((v.parts[2].hp, drill(&w).broken.len()), (0, 0));
    v.facing = Direction::South;
    *w.vehicle_mut(1) = v;
    let broken = w.settle_broken_parts();
    assert_eq!(broken.len(), 1);
    assert_eq!(drill(&w).broken, broken);
    assert!(w.settle_broken_parts().is_empty());
}

/// Something in the world, such as a monster that explodes under the wheels,
/// can hit any vehicle by the public function while one is driving. The drive
/// works on a copy, so the blows land at its end. Each part stays broken, is
/// told to the systems once and is in the report of the action.
#[test]
fn a_blow_from_outside_during_a_drive_is_neither_lost_nor_doubled() {
    let (motor, pack) = (3, 4);
    let mut w = parked("cart");
    w.spawn_vehicle("cart", p(12, 9), East, 100).unwrap();
    w.vehicle_mut(2).systems.drill = Some(Drill::default());
    for action in [Board, Start] {
        w.vehicle_action(1, action).unwrap();
    }
    let aims = vec![(1, motor), (2, pack), (1, motor)];
    w.vehicle_mut(1).systems.drill.as_mut().unwrap().aims = aims;
    let report = go(&mut w, 0);
    assert_eq!((report.moved, report.collision), (1, false));
    let named: Vec<_> = report.broken.iter().map(|b| (b.vehicle, b.part)).collect();
    assert_eq!(named, [(1, motor), (2, pack)]);
    for (id, part) in named {
        let v = w.vehicle(id).unwrap();
        assert_eq!(v.parts[part].hp, 0);
        let told = &v.systems.drill.as_ref().unwrap().broken;
        assert_eq!(told, &report.broken[id as usize - 1..id as usize]);
    }
    let v = w.vehicle(1).unwrap();
    assert_eq!((v.speed, v.engine_on), (0, false));
    assert_eq!(w.vehicle(2).unwrap().battery_j, 0);
    assert!(w
        .damage_vehicle_part(1, motor, DamageType::True, 500)
        .unwrap()
        .is_empty());
    // Between two actions a blow lands at once again.
    let later = w.damage_vehicle_part(1, pack, DamageType::True, 500);
    assert_eq!(later.unwrap().len(), 1);
    load(shore(Some(Wave::CURRENT), 1), &save(&w)).unwrap();
}

/// A gate, a falling roof or a flung body can crash into the vehicle that is
/// driving, for example when a monster under its wheels explodes. The drive
/// works on a copy, so the test puts an old copy back and then looks for the
/// damage: it must come after that, with each broken part told once.
#[test]
fn a_crash_from_outside_during_an_action_waits_for_its_end() {
    let mut w = parked("cart");
    let copy = w.vehicle(1).unwrap().clone();
    w.hold_blows();
    assert!(w.gate_impact(p(5, 5), 500));
    assert_eq!((w.vehicle(1).unwrap(), drill(&w).broken.len()), (&copy, 0));
    *w.vehicle_mut(1) = copy;
    let broken = w.release_blows();
    assert!(!broken.is_empty());
    assert_eq!(drill(&w).broken, broken);
    for part in broken {
        assert_eq!(w.vehicle(1).unwrap().parts[part.part].hp, 0);
    }
}
