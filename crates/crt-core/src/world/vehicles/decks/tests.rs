//! Decks at rest, with small data. `roads` drives the bus of the game.
use super::{super::VehicleCatalog, *};
use crate::{
    overmap::{LevelCoord, RegionCoord, Vertical},
    Calendar, Catalog, Direction, MapSpec, Survivor, Wave,
};
use serde_json::{json, Value};
use std::sync::OnceLock;

mod build;
mod roads;

fn data() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        let tile = |id: &str, cost: u32, flags: &[&str]| {
            json!({"type":"terrain","id":id,"name":id,"symbol":".","move_cost":cost,"flags":flags})
        };
        let item = |id: &str, kg: u32| {
            json!({"type":"GENERIC","id":id,"name":id,"symbol":"*","weight":kg * 1000,"volume":4})
        };
        Catalog::from_json(
            &json!([
                tile("t_floor", 2, &["FLAT", "TRANSPARENT"]),
                tile("t_open_air", 2, &["NO_FLOOR", "TRANSPARENT"]),
                tile("t_rock", 0, &[]),
                tile("t_wall", 0, &["WALL"]),
                {"type":"furniture","id":"f_chair","name":"chair","symbol":"#","move_cost_mod":1,"required_str":4,"flags":["TRANSPARENT"]},
                item("frame", 10),
                item("light", 1),
                item("lead", 1000),
                {"type":"GENERIC","id":"tire","name":"tire","symbol":"*","weight":13800,"volume":4},
                {"type":"base_weather","id":"default","spring_temp":20,"summer_temp":20,"autumn_temp":20,"winter_temp":20,"base_wind":"0 km/h","base_wind_season_variation":100,"temperature_noise_amplitude":0,"temperature_daily_amplitude":0,"weather_types":["clear"]},
                {"type":"weather_type","id":"clear","precip":"none"}
            ])
            .to_string(),
        )
        .unwrap()
    })
}

/// A minute with bare hands.
fn quick() -> Value {
    json!({"install":{"time":"1 m"},"removal":{"time":"1 m"}})
}

fn part(id: &str, location: &str, flags: &[&str]) -> Value {
    json!({"type":"vehicle_part","id":id,"name":id,"item":"light","location":location,
        "symbol":"x","durability":100,"flags":flags,"requirements":quick()})
}

fn cars() -> VehicleCatalog {
    let at = |x: i32, z: i32, parts: &[&str]| json!({"x":x,"y":0,"z":z,"parts":parts});
    let mut rows = json!([
        {"type":"vehicle_part","id":"frame","name":"frame","item":"frame","location":"structure",
         "symbol":"+","durability":100,"flags":["INITIAL_PART", "FOLDABLE"],"requirements":quick()},
        part("aisle", "center", &["AISLE", "BOARDABLE"]),
        part("seat", "center", &["SEAT", "BOARDABLE"]),
        part("wheel", "under", &["WHEEL", "STEERABLE"]),
        {"type":"vehicle_part","id":"tower_wheel","name":"tower wheel","item":"tire","location":"under",
         "symbol":"x","durability":100,"flags":["WHEEL"],"requirements":quick()},
        part("hull", "under", &["FLOATS"]),
        {"type":"vehicle_part","id":"ballast","name":"ballast","item":"lead","location":"center",
         "symbol":"x","durability":100,"requirements":quick()},
        part("roof", "roof", &["ROOF"]),
        part("stairs", "center", &["AISLE", "BOARDABLE", "VEHICLE_STAIRS_UP"]),
        part("landing", "center", &["AISLE", "BOARDABLE", "VEHICLE_STAIRS_DOWN"]),
        {"type":"vehicle_part","id":"trunk","name":"trunk","item":"light","location":"on_floor",
         "symbol":"x","durability":100,"flags":["CARGO"],"size":"100 L","requirements":quick()},
        part("rack", "on_roof", &["BIKE_RACK_VEH", "MULTISQUARE"]),
        {"type":"vehicle","id":"flat","name":"Flat","parts":[at(0,0,&["frame","seat","wheel"])]},
        {"type":"vehicle","id":"carrier","name":"Carrier","parts":[
            at(0,0,&["frame","seat","wheel","rack"])]},
        {"type":"vehicle","id":"ferry","name":"Ferry","parts":[
            at(0,0,&["frame","hull"]), at(0,1,&["frame"])]},
        {"type":"vehicle","id":"laden_ferry","name":"Ferry","parts":[
            at(0,0,&["frame","hull"]), at(0,1,&["frame","ballast"])]},
        {"type":"vehicle","id":"tent","name":"Tent","parts":[at(0,0,&["frame"]), at(0,1,&["frame"])]},
        {"type":"vehicle","id":"bus","name":"Bus","parts":[
            at(0,0,&["frame","seat","wheel"]), at(1,0,&["frame","stairs","wheel"]),
            at(0,1,&["frame","aisle","trunk","roof"]), at(1,1,&["frame","landing","roof"])]}
    ]);
    let squares = |z: i32| (0..9).map(move |i| (i % 3, i / 3, z));
    for top in 0..7 {
        let parts: Vec<_> = (0..=top)
            .flat_map(squares)
            .map(|(x, y, z)| {
                let wheel = z == 0 && x != 1 && y != 1;
                let parts: &[_] = if wheel {
                    &["frame", "tower_wheel"]
                } else {
                    &["frame"]
                };
                json!({"x":x,"y":y,"z":z,"parts":parts})
            })
            .collect();
        let tower =
            json!({"type":"vehicle","id":format!("tower_{top}"),"name":"Tower","parts":parts});
        rows.as_array_mut().unwrap().push(tower);
    }
    VehicleCatalog::from_json(&rows.to_string()).unwrap()
}

const HOME: Point = Point { x: 5, y: 5 };

fn yard(wave: Wave) -> World<'static> {
    let spec: MapSpec =
        serde_json::from_value(json!({"rows": vec!["............"; 12], "fill_ter": "t_floor"}))
            .unwrap();
    let mut w = World::new(spec.build(data()).unwrap(), Point { x: 0, y: 0 }).unwrap();
    w.enable_wave(wave).unwrap();
    w.set_survivor(Survivor::new(data())).unwrap();
    w.enable_injuries().unwrap();
    w.enable_settlement(Calendar::default()).unwrap();
    w.enable_vehicles(&cars(), Calendar::default()).unwrap();
    w.enable_vehicle_cables().unwrap();
    w.enable_vehicle_assembly().unwrap();
    w
}

fn parked(wave: Wave) -> (World<'static>, u32) {
    let mut w = yard(wave);
    let id = w.spawn_vehicle("bus", HOME, Direction::East, 0).unwrap();
    (w, id)
}

fn upstairs() -> String {
    LevelCoord {
        region: RegionCoord::new(0, 0),
        z: 1,
    }
    .zone_id()
}

/// What: a vehicle of two decks is one vehicle on two floors. Why: code that
/// asks for a square of a floor must never see the other deck. How: put one
/// down and ask both decks for their floor, pose and parts.
#[test]
fn each_deck_lies_on_its_own_floor() {
    let (w, id) = parked(Wave::CURRENT);
    let decks: Vec<_> = w.decks(id).collect();
    assert_eq!(decks.len(), 2);
    let [base, upper] = [decks[0], decks[1]];
    assert_eq!((base.id, base.level(), base.base()), (id, 0, id));
    assert_eq!((upper.level(), upper.base()), (1, id));
    assert_eq!(
        (base.zone.as_str(), upper.zone.clone()),
        ("valley", upstairs())
    );
    assert_eq!((upper.origin, upper.facing), (base.origin, base.facing));
    assert!(base.parts.iter().all(|p| p.part != "roof"));
    assert!(upper.parts.iter().all(|p| p.part != "wheel"));
    assert_eq!(w.vehicle_at(HOME).unwrap().id, id);
    // Asked from any deck, the answer is the same vehicle.
    assert!(w.decks(upper.id).map(|v| v.id).eq([id, upper.id]));
}

/// A double-decker has two real profiles, with no empty space between
/// them. The plan on either floor must report the same drag and mass.
#[test]
fn the_bus_overview_uses_the_real_width_of_each_deck() {
    let (w, id) = parked(Wave::CURRENT);
    let upper = w.decks(id).last().unwrap().id;
    let overview = w.vehicle_overview(id).unwrap();
    assert_eq!(w.vehicle_overview(upper).unwrap(), overview);
    assert!((0.1..10.0).contains(&overview.performance.air_drag));
    assert_eq!(overview.mass_kg, 49.0);
}

/// What: a flat vehicle has one deck and nothing new in its save. Why: saves
/// of flat vehicles stay readable by the same release. How: look for the
/// field in the written record.
#[test]
fn a_flat_vehicle_writes_nothing_new() {
    let mut w = yard(Wave::CURRENT);
    let id = w.spawn_vehicle("flat", HOME, Direction::East, 0).unwrap();
    assert_eq!(w.decks(id).count(), 1);
    let v = serde_json::to_value(w.vehicle(id).unwrap()).unwrap();
    assert!(v.get("systems").is_none(), "{v}");
}

/// What: a game that began before decks never gets one and refuses any save
/// containing deck state. Why: released worlds (including 0.222.0) must keep
/// their pre-deck rules and reject forged deck fields. How: check spawning on
/// 0.210.0 and 0.222.0, and load a Wave::CURRENT deck snapshot into a 0.222.0 world.
#[test]
fn an_older_game_has_no_vehicle_with_decks() {
    for rel in ["0.210.0", "0.222.0"] {
        let wave = Wave::of_release(rel).unwrap();
        let mut w = yard(wave);
        assert!(w.spawn_vehicle("bus", HOME, Direction::East, 0).is_err());
        assert!(w.spawn_vehicle("flat", HOME, Direction::East, 0).is_ok());
    }
    let (w, _) = parked(Wave::CURRENT);
    let snap = w.snapshot().unwrap();
    let mut old = yard(Wave::of_release("0.222.0").unwrap());
    let err = format!(
        "{:#}",
        old.restore_snapshot(&snap, |_| unreachable!()).unwrap_err()
    );
    assert!(
        err.contains("rule") || err.contains("wave") || err.contains("deck"),
        "{err}"
    );
}

/// What: a save keeps the decks before anybody was upstairs. Why: that floor
/// has no map yet. How: load a snapshot and compare the records.
#[test]
fn decks_survive_a_save_before_anybody_was_upstairs() {
    let (w, id) = parked(Wave::CURRENT);
    let snap = w.snapshot().unwrap();
    let mut next = yard(Wave::CURRENT);
    next.restore_snapshot(&snap, |_| unreachable!()).unwrap();
    let shape = |w: &World<'_>| w.decks(id).cloned().collect::<Vec<_>>();
    assert_eq!(shape(&next), shape(&w));
}

/// What: each way in which the decks of a save can disagree is refused with
/// its reason. Why: a deck out of line loses who is on it. How: break one
/// field of a good save at a time and read the error.
#[test]
fn a_save_with_broken_decks_names_the_reason() {
    let (mut w, id) = parked(Wave::CURRENT);
    w.spawn_vehicle("flat", Point { x: 9, y: 9 }, Direction::East, 0)
        .unwrap();
    let whole = serde_json::to_value(w.snapshot().unwrap()).unwrap();
    assert_eq!(w.decks(id).map(|v| v.id).collect::<Vec<_>>(), [1, 2]);
    let deck = |base: u32, level: u8| json!({"deck":{"base":base,"level":level}});
    let above = |above: u32| json!({"deck":{"base":1,"level":0,"above":above}});
    let cases = [
        (2, "facing", json!(Direction::South), "decks apart"),
        (2, "origin", json!({"x":4,"y":5}), "decks apart"),
        (2, "zone", json!("level/0/0/2"), "on a wrong floor"),
        (2, "zone", json!("valley"), "obstructed mount"),
        (2, "engine_on", json!(true), "unattended engine"),
        (2, "folded_item", json!(u64::MAX), "folded"),
        (2, "systems", deck(1, 2), "out of order"),
        (2, "systems", deck(1, 0), "out of order"),
        (3, "systems", deck(3, 1), "without a lowest deck"),
        (2, "systems", deck(3, 1), "out of order"),
        (3, "systems", deck(7, 1), "missing lowest deck"),
        (2, "systems", json!({}), "out of order"),
        (1, "systems", json!({}), "without a lowest deck"),
        (1, "systems", deck(1, 0), "without another one"),
        (1, "systems", above(1), "out of order"),
        (1, "systems", above(3), "out of order"),
        (1, "systems", above(7), "missing upper deck"),
        (3, "systems", deck(1, 1), "no other one carries"),
    ];
    for (vehicle, field, wrong, reason) in cases {
        let mut forged = whole.clone();
        forged["vehicles"]["vehicles"][vehicle - 1][field] = wrong.clone();
        let forged = serde_json::from_value(forged).expect(field);
        let mut next = yard(Wave::CURRENT);
        let refused = next.restore_snapshot(&forged, |_| unreachable!());
        let said = format!("{:#}", refused.unwrap_err());
        assert!(said.contains(reason), "{vehicle} {field} {wrong}: {said}");
    }
}

/// What: a save with disconnected decks (prototype, custom raised, or 3-deck
/// middle gap) is refused on load. Why: every deck must touch its neighbors in
/// 3D so no floating chassis can survive save editing. How: shift deck mounts
/// off their supporting deck in valid saves and assert `restore_snapshot` fails.
#[test]
fn a_save_with_disconnected_decks_is_refused() {
    let refuse = |forged: Value, expected: &str| {
        let snap = serde_json::from_value(forged).unwrap();
        let mut next = yard(Wave::CURRENT);
        let said = format!(
            "{:#}",
            next.restore_snapshot(&snap, |_| unreachable!())
                .unwrap_err()
        );
        assert!(said.contains(expected), "{said}");
    };

    // 1. Prototype bus: shift every upper-deck part away from deck 0's [0..=1, 0].
    let (w, _) = parked(Wave::CURRENT);
    let mut forged = serde_json::to_value(w.snapshot().unwrap()).unwrap();
    for part in forged["vehicles"]["vehicles"][1]["parts"]
        .as_array_mut()
        .unwrap()
    {
        let x = part["offset"][0].as_i64().unwrap();
        part["offset"][0] = json!(x + 4);
    }
    refuse(forged, "disconnected vehicle decks");

    // 2. Custom raised deck (`prototype: "none"`): shift its frame off [0, 0].
    let mut w = yard(Wave::CURRENT);
    let id = w.spawn_vehicle("flat", HOME, Direction::East, 0).unwrap();
    let beside = Point { x: 5, y: 6 };
    w.place_single_by_id(beside, "frame").unwrap();
    w.player = beside;
    w.refresh_vehicle_sight();
    w.vehicle_work(
        id,
        crate::vehicles::VehicleWork::Raise {
            part: "frame".into(),
            offset: [0, 0],
        },
        &crate::crafting::RecipeCatalog::default(),
        &std::collections::BTreeMap::new(),
    )
    .unwrap();
    let mut forged = serde_json::to_value(w.snapshot().unwrap()).unwrap();
    forged["vehicles"]["vehicles"][1]["parts"][0]["offset"] = json!([3, 0]);
    refuse(forged, "disconnected vehicle decks");

    // 3. 3-deck vehicle: deck 2 sits at [3, 0] while deck 1 only has [0..=1, 0].
    let (mut w, id) = parked(Wave::CURRENT);
    let up = w.decks(id).nth(1).unwrap().id;
    walk_to_stairs(&mut w);
    w.climb_vehicle(Vertical::Up, None, None).unwrap();
    w.place_single_by_id(HOME, "frame").unwrap();
    let roof = w
        .vehicle(up)
        .unwrap()
        .parts
        .iter()
        .position(|p| p.part == "roof" && p.offset == [0, 0])
        .unwrap();
    w.vehicle_work(
        up,
        crate::vehicles::VehicleWork::Remove(roof),
        &crate::crafting::RecipeCatalog::default(),
        &std::collections::BTreeMap::new(),
    )
    .unwrap();
    w.vehicle_work(
        up,
        crate::vehicles::VehicleWork::Raise {
            part: "frame".into(),
            offset: [0, 0],
        },
        &crate::crafting::RecipeCatalog::default(),
        &std::collections::BTreeMap::new(),
    )
    .unwrap();
    let mut forged = serde_json::to_value(w.snapshot().unwrap()).unwrap();
    forged["vehicles"]["vehicles"][2]["parts"][0]["offset"] = json!([3, 0]);
    refuse(forged, "disconnected vehicle decks");
}

/// What: a save with upper-deck-only forbidden systems (autopilot, autodrive,
/// ignition, coast, tow line), wheels/floats on an upper deck, speed mismatch,
/// racked decks, or a vehicle racked onto a multi-deck carrier is refused with
/// its specific error. Why: motion, locks, wheels, tows and bike racks belong
/// strictly to the lowest deck or single-deck vehicles. How: inject each
/// forbidden state into a valid save and verify `restore_snapshot` rejects it.
#[test]
fn a_save_refuses_forbidden_upper_deck_systems_and_parts() {
    let (mut w, _) = parked(Wave::CURRENT);
    w.spawn_vehicle("carrier", Point { x: 9, y: 9 }, Direction::East, 0)
        .unwrap();
    // Visit upstairs so upper-deck zone checks pass and system checks run.
    walk_to_stairs(&mut w);
    w.climb_vehicle(Vertical::Up, None, None).unwrap();
    w.climb_vehicle(Vertical::Down, None, None).unwrap();
    let whole = serde_json::to_value(w.snapshot().unwrap()).unwrap();
    let refuse = |forged: Value, expected: &str| {
        let snap = serde_json::from_value(forged).unwrap();
        let mut next = yard(Wave::CURRENT);
        let said = format!(
            "{:#}",
            next.restore_snapshot(&snap, |_| unreachable!())
                .unwrap_err()
        );
        assert!(
            said.contains(expected),
            "expected '{expected}', got: {said}"
        );
    };

    // Upper deck speed disagrees with lowest deck.
    let mut forged = whole.clone();
    forged["vehicles"]["vehicles"][1]["speed"] = json!(1);
    refuse(forged, "motion");

    // Upper deck with autopilot, autodrive, ignition, or coast.
    for (name, payload, expected) in [
        (
            "autopilot",
            json!({"cruise": 1}),
            "autopilot on an upper deck",
        ),
        (
            "autodrive",
            json!({"stop_reason": "arrived"}),
            "autodrive on an upper deck",
        ),
        (
            "ignition",
            json!({"locked": true}),
            "ignition state on an upper deck",
        ),
        (
            "coast",
            json!({"velocity": 100}),
            "invalid coasting vehicle",
        ),
    ] {
        let mut forged = whole.clone();
        forged["vehicles"]["vehicles"][1]["systems"][name] = payload;
        refuse(forged, expected);
    }

    // Wheel or flotation part forged onto an upper deck.
    for part in ["wheel", "hull"] {
        let mut forged = whole.clone();
        forged["vehicles"]["vehicles"][1]["parts"]
            .as_array_mut()
            .unwrap()
            .push(json!({"part": part, "offset": [0, 0], "hp": 100, "charges": 0}));
        refuse(forged, "wheels or floats on an upper deck");
    }

    // Multi-deck vehicle racked onto a valid carrier on the same floor.
    // `carrier` has its `rack` at part index 3 on `"valley"`, so `check_racked`
    // accepts the carrier and `decks::check` catches the racked deck itself.
    let mut forged = whole.clone();
    forged["vehicles"]["vehicles"][0]["systems"]["racked"] = json!({"carrier": 3, "parts": [3]});
    refuse(forged, "folded or racked vehicle deck");

    // Another vehicle racked onto a multi-deck carrier (even with a valid rack part).
    let mut forged = whole.clone();
    forged["vehicles"]["vehicles"][0]["parts"]
        .as_array_mut()
        .unwrap()
        .push(json!({"part": "rack", "offset": [0, 0], "hp": 100, "charges": 0}));
    let rack_idx = forged["vehicles"]["vehicles"][0]["parts"]
        .as_array()
        .unwrap()
        .len()
        - 1;
    forged["vehicles"]["vehicles"][2]["systems"] =
        json!({"racked": {"carrier": 1, "parts": [rack_idx]}});
    refuse(forged, "invalid rack carrier");

    // Tow line attached to an upper deck.
    let mut forged = whole.clone();
    forged["vehicles"]["cables"]["tows"] = json!([{
        "tower": 2,
        "towed": 3,
        "item": 1,
        "cable": "rope_6",
        "pull": "front"
    }]);
    refuse(forged, "tow line on an upper deck");

    // Boarded as driver on an upper deck mount without controls.
    walk_to_stairs(&mut w);
    w.climb_vehicle(Vertical::Up, None, None).unwrap();
    let mut forged = serde_json::to_value(w.snapshot().unwrap()).unwrap();
    forged["vehicles"]["boarded"] = json!(2);
    forged["vehicles"]["passenger_only"] = json!(false);
    refuse(forged, "invalid vehicle driver");
}

/// What: a save whose survivor, friend or cargo is not on the deck's own floor
/// does not open. Why: nobody may hang in the air beside a deck. How: move the
/// boarded survivor to the wrong deck, and the survivor beside the deck.
#[test]
fn a_save_keeps_everybody_on_their_deck() {
    let (mut w, _) = parked(Wave::CURRENT);
    walk_to_stairs(&mut w);
    w.climb_vehicle(Vertical::Up, None, None).unwrap();
    let refused = |forged: Value| {
        let forged = serde_json::from_value(forged).unwrap();
        let mut next = yard(Wave::CURRENT);
        let said = next.restore_snapshot(&forged, |_| unreachable!());
        format!("{:#}", said.unwrap_err())
    };
    let save = |w: &World<'_>| serde_json::to_value(w.snapshot().unwrap()).unwrap();
    let at = std::mem::replace(&mut w.player, Point { x: 9, y: 9 });
    let said = refused(save(&w));
    assert!(said.contains("survivor in the air"), "{said}");
    w.player = at;
    let mut forged = save(&w);
    forged["vehicles"]["boarded"] = json!(1);
    let said = refused(forged);
    assert!(said.contains("driver"), "{said}");
}

fn reload(w: &World<'static>) -> World<'static> {
    let snap = w.snapshot().unwrap();
    let mut next = yard(Wave::CURRENT);
    next.restore_snapshot(&snap, |_| unreachable!()).unwrap();
    assert_eq!(
        serde_json::to_value(next.snapshot().unwrap()).unwrap(),
        serde_json::to_value(&snap).unwrap()
    );
    next
}

const STAIRS: Point = Point { x: 6, y: 5 };

fn walk_to_stairs(w: &mut World<'static>) {
    w.player = STAIRS;
    w.refresh_vehicle_sight();
}

/// What: the survivor goes up and down in a standing bus, and a save on each
/// deck opens. Why: the upper floor does not exist before. How: climb both
/// ways, and look at floor, square, cost and the reloaded game.
#[test]
fn the_survivor_climbs_both_ways() {
    let (mut w, id) = parked(Wave::CURRENT);
    walk_to_stairs(&mut w);
    assert_eq!(w.vehicle_stairs(Vertical::Down), None);
    assert!(matches!(w.vehicle_stairs(Vertical::Up), Some(Ok(_))));
    let before = w.elapsed_moves();
    w.climb_vehicle(Vertical::Up, None, None).unwrap();
    assert_eq!((w.active_zone(), w.player), (upstairs().as_str(), STAIRS));
    assert_eq!(w.elapsed_moves() - before, 100);
    assert!(w.boarded_vehicle().is_none());
    assert!(w.foothold(HOME).is_some());
    // Beside the deck there is only air.
    assert!(w
        .map()
        .at(Point { x: 5, y: 7 })
        .unwrap()
        .terrain
        .flags
        .contains("NO_FLOOR"));
    let mut w = reload(&w);
    w.climb_vehicle(Vertical::Down, None, None).unwrap();
    assert_eq!((w.active_zone(), w.player), ("valley", STAIRS));
    assert_eq!(w.vehicle_at(STAIRS).unwrap().id, id);
    reload(&w);
}

/// What: stairs without a working counterpart lead nowhere and say why. Why:
/// BN does nothing then, and the survivor needs a reason. How: break the
/// stairs, the frame above and put a roof on the lower end.
#[test]
fn broken_or_covered_stairs_name_the_reason() {
    let (mut w, id) = parked(Wave::CURRENT);
    walk_to_stairs(&mut w);
    let upper = w.decks(id).nth(1).unwrap().id;
    let broken = |w: &World<'_>, deck: u32, part: &str| {
        let mut w = w.clone();
        let parts = &mut w.vehicle_mut(deck).parts;
        let hit = parts
            .iter_mut()
            .find(|p| p.part == part && p.offset == [1, 0]);
        hit.unwrap().hp = 0;
        w.refresh_vehicle_sight();
        w.vehicle_stairs(Vertical::Up)
    };
    for (deck, part) in [
        (id, "stairs"),
        (id, "frame"),
        (upper, "landing"),
        (upper, "frame"),
    ] {
        assert_eq!(
            broken(&w, deck, part),
            Some(Err(StairBlock::Broken)),
            "{part}"
        );
    }
    let mut lone = w.clone();
    lone.vehicle_mut(upper)
        .parts
        .retain(|p| p.part != "landing");
    assert_eq!(
        lone.vehicle_stairs(Vertical::Up),
        Some(Err(StairBlock::Unpaired))
    );
    w.player = HOME;
    assert_eq!(w.vehicle_stairs(Vertical::Up), None);
}

/// What: each deck on top makes a vehicle less stable. Why: BN compares the
/// width of the wheel base with the height of the mass. How: towers of three by
/// three frames on four wheels, against the values that BN 10803 gives for
/// the same masses.
#[test]
fn a_tower_loses_its_stability() {
    for (top, percent) in [100, 65, 30, 19, 14, 11, 9].into_iter().enumerate() {
        let mut w = yard(Wave::CURRENT);
        let model = format!("tower_{top}");
        let id = w.spawn_vehicle(&model, HOME, Direction::East, 0).unwrap();
        assert_eq!(w.decks(id).count(), top + 1);
        assert_eq!(w.vehicle_stability(id), Some(percent), "{model}");
    }
}

/// What: a load upstairs sinks a boat, though only the lowest deck carries it.
/// Why: BN takes the buoyancy from the lowest deck and the mass from all. How:
/// compare two ferries with one hull, one of them with lead upstairs.
#[test]
fn a_load_upstairs_sinks_the_ferry() {
    let ferry = |model| {
        let mut w = yard(Wave::CURRENT);
        let id = w.spawn_vehicle(model, HOME, Direction::East, 0).unwrap();
        let lift = w.vehicle_water_metrics(id).unwrap().max_buoyancy_n;
        (w.vehicle_can_float(id), lift)
    };
    let (empty, laden) = (ferry("ferry"), ferry("laden_ferry"));
    assert_eq!((empty.0, laden.0), (Some(true), Some(false)));
    assert!(empty.1 > 0. && empty.1 == laden.1);
}

/// What: a wall on the upper floor leaves no room for a bus. Why: BN places a
/// vehicle only where all decks fit. How: put a wall over an empty square, try
/// to place the bus there, and try again without the wall.
#[test]
fn a_wall_above_leaves_no_room() {
    let (mut w, _) = parked(Wave::CURRENT);
    walk_to_stairs(&mut w);
    for dir in [Vertical::Up, Vertical::Down] {
        w.climb_vehicle(dir, None, None).unwrap();
    }
    let at = Point { y: 9, ..HOME };
    for (terrain, fits) in [("t_wall", false), ("t_open_air", true)] {
        let cell = crate::Cell {
            terrain: data().terrain(terrain).unwrap(),
            furniture: None,
        };
        w.edit_floor(&upstairs(), at, cell).unwrap();
        let count = w.vehicles().count();
        let placed = w.spawn_vehicle("bus", at, Direction::East, 0);
        assert_eq!(placed.is_ok(), fits);
        assert_eq!(w.vehicles().count(), count + if fits { 2 } else { 0 });
    }
}

/// What: the survivor cannot drag a vehicle or furniture up the stairs. Why:
/// BN refuses it. How: take hold of a cart beside the stairs, try, and let go.
/// Then do the same with a chair.
#[test]
fn nothing_is_dragged_up_the_stairs() {
    let (mut w, _) = parked(Wave::CURRENT);
    walk_to_stairs(&mut w);
    let beside = Point { x: 7, y: 5 };
    let cart = w.spawn_vehicle("flat", beside, Direction::East, 0).unwrap();
    w.grab_vehicle(cart, 0).unwrap();
    assert_eq!(
        w.vehicle_stairs(Vertical::Up),
        Some(Err(StairBlock::Dragging))
    );
    assert!(w.climb_vehicle(Vertical::Up, None, None).is_err());
    w.release_vehicle_grab();
    let mut around = Direction::ALL
        .into_iter()
        .filter_map(|d| w.player().neighbor(d));
    let chair = around.find(|&p| w.vehicle_at(p).is_none()).unwrap();
    let cell = crate::Cell {
        furniture: Some(data().furniture("f_chair").unwrap()),
        ..w.map().at(chair).unwrap()
    };
    let zone = w.active_zone().to_owned();
    w.edit_floor(&zone, chair, cell).unwrap();
    w.grab_furniture(chair).unwrap();
    assert_eq!(
        w.vehicle_stairs(Vertical::Up),
        Some(Err(StairBlock::Dragging))
    );
    w.release_furniture().unwrap();
    w.climb_vehicle(Vertical::Up, None, None).unwrap();
}
