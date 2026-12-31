use std::sync::OnceLock;

use serde_json::json;

use super::*;
use crate::{
    overmap::{LevelCoord, RegionCoord},
    Action, Calendar, Catalog, Direction, MapSpec, Outcome, Survivor, Wave,
};

const STAND: Point = Point { x: 1, y: 1 };
const LOW: Point = Point { x: 1, y: 0 };
const HIGH: Point = Point { x: 2, y: 0 };
const FLAT: [&str; 2] = ["....", "...."];

fn data() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        let tile = |id: &str, flags: &[&str]| {
            json!({"type":"terrain","id":id,"name":id,"symbol":".","move_cost":2,"flags":flags})
        };
        Catalog::from_json(
            &json!([
                tile("t_floor", &["FLAT", "TRANSPARENT"]),
                tile("t_ramp_up_low", &["TRANSPARENT", "ROAD"]),
                tile("t_ramp_up_high", &["ROAD", "RAMP_UP"]),
                tile("t_ramp_down_low", &["TRANSPARENT", "ROAD", "RAMP_DOWN"]),
                tile("t_ramp_down_high", &["TRANSPARENT", "ROAD"]),
                {"type":"base_weather","id":"default","spring_temp":20,"summer_temp":20,"autumn_temp":20,"winter_temp":20,"base_wind":"0 km/h","base_wind_season_variation":100,"temperature_noise_amplitude":0,"temperature_daily_amplitude":0,"weather_types":["clear"]},
                {"type":"weather_type","id":"clear","precip":"none"}
            ])
            .to_string(),
        )
        .unwrap()
    })
}

fn floor(rows: &[&str], wave: Wave) -> World<'static> {
    let spec: MapSpec = serde_json::from_value(json!({
        "rows": rows,
        "fill_ter": "t_floor",
        "terrain": {"l":"t_ramp_up_low","h":"t_ramp_up_high","L":"t_ramp_down_low","H":"t_ramp_down_high"}
    }))
    .unwrap();
    let mut w = World::new(spec.build(data()).unwrap(), STAND).unwrap();
    w.enable_wave(wave).unwrap();
    w.set_survivor(Survivor::new(data())).unwrap();
    w.enable_injuries().unwrap();
    w.enable_settlement(Calendar::default()).unwrap();
    w
}

fn upper_id() -> String {
    let region = RegionCoord::new(0, 0);
    LevelCoord { region, z: 1 }.zone_id()
}

fn lower_id() -> String {
    LevelCoord::surface(RegionCoord::new(0, 0)).zone_id()
}

/// The ground floor is active and the floor above it has been visited.
fn two_floors(lower: &[&str], upper: &[&str], wave: Wave) -> World<'static> {
    let mut w = floor(lower, wave);
    w.enter_zone(&upper_id(), Some(floor(upper, wave))).unwrap();
    w.enter_zone(&lower_id(), None).unwrap();
    w
}

fn built() -> World<'static> {
    let mut w = two_floors(&FLAT, &FLAT, Wave::CURRENT);
    w.build_ramp(LOW, RampKind::Low).unwrap();
    w.build_ramp(HIGH, RampKind::High).unwrap();
    w
}

fn step(w: &mut World<'_>, direction: Direction) -> Outcome {
    w.apply(Action::Step(direction))
}

/// What: the two ends join the floors. How: build both, walk onto the low end
/// (same floor), onto the high end (up), and back onto the low end (down).
#[test]
fn the_two_ends_of_a_ramp_carry_a_walk_up_and_down() {
    let mut w = built();
    assert_eq!(w.map().at(LOW).unwrap().terrain.id, "t_ramp_up_low");
    let above = w.zone_map(&upper_id()).unwrap();
    assert_eq!(above.at(HIGH).unwrap().terrain.id, "t_ramp_down_high");
    assert_eq!(step(&mut w, Direction::North), Outcome::Moved);
    assert_eq!((w.active_zone(), w.player()), (lower_id().as_str(), LOW));
    let before = w.elapsed_moves();
    assert_eq!(step(&mut w, Direction::East), Outcome::Moved);
    assert_eq!((w.active_zone(), w.player()), (upper_id().as_str(), HIGH));
    assert!(w.elapsed_moves() > before);
    assert_eq!(step(&mut w, Direction::West), Outcome::Moved);
    assert_eq!((w.active_zone(), w.player()), (lower_id().as_str(), LOW));
}

/// What: a floor joined by ramps alone loads again and stays joined. How:
/// save while upstairs, pass the floor check of a restore, then walk down.
#[test]
fn a_ramp_crossing_survives_a_save_on_the_upper_floor() {
    let mut w = built();
    step(&mut w, Direction::North);
    step(&mut w, Direction::East);
    let snap = w.snapshot().unwrap();
    let mut next = floor(&FLAT, Wave::CURRENT);
    next.restore_snapshot(&snap, |_| Ok(floor(&FLAT, Wave::CURRENT)))
        .unwrap();
    next.validate_layered_zones().unwrap();
    assert_eq!(
        (next.active_zone(), next.player()),
        (upper_id().as_str(), HIGH)
    );
    assert_eq!(step(&mut next, Direction::West), Outcome::Moved);
    assert_eq!(
        (next.active_zone(), next.player()),
        (lower_id().as_str(), LOW)
    );
    assert_eq!(step(&mut next, Direction::East), Outcome::Moved);
    assert_eq!(next.active_zone(), upper_id());
}

/// What: BN asks for a low end beside the high end. How: ask the start check
/// of a high end alone, then beside a built low end.
#[test]
fn a_high_end_asks_for_a_low_end_beside_it() {
    let mut w = two_floors(&FLAT, &FLAT, Wave::CURRENT);
    assert!(w.ramp_ready(HIGH, RampKind::High).is_err());
    w.build_ramp(LOW, RampKind::Low).unwrap();
    w.ramp_ready(HIGH, RampKind::High).unwrap();
    assert_eq!(
        RampKind::from_special(Some("check_empty_ramp_high"), Some("done_ramp_high")),
        Some((RampKind::High, true))
    );
    assert_eq!(
        RampKind::from_special(Some("check_ramp_low"), Some("done_ramp_low")),
        Some((RampKind::Low, false))
    );
}

/// What: a monster upstairs holds the landing. How: put one there and walk;
/// the survivor stays below and no time passes.
#[test]
fn a_taken_landing_stops_the_climb() {
    let mut w = built();
    step(&mut w, Direction::North);
    w.enter_zone(&upper_id(), None).unwrap();
    w.spawn_zombie(
        HIGH,
        crate::ZombieStats {
            hp: 80,
            speed: 100,
            vision_night: 3,
            melee_dice: 1,
            melee_dice_sides: 1,
            attack_cost: 100,
        },
    )
    .unwrap();
    w.enter_zone(&lower_id(), None).unwrap();
    let before = w.elapsed_moves();
    assert_eq!(step(&mut w, Direction::East), Outcome::Blocked);
    assert_eq!((w.active_zone(), w.player()), (lower_id().as_str(), LOW));
    assert_eq!(w.elapsed_moves(), before);
}

/// What: a route does not cross a ramp square, for the step would leave the
/// floor. How: plan past the high end and to the high end itself.
#[test]
fn a_route_goes_round_a_ramp_but_can_end_on_it() {
    let mut w = built();
    step(&mut w, Direction::North);
    let beyond = Point { x: 3, y: 0 };
    let route = w.walking_route(beyond).unwrap();
    assert!(!route.squares.contains(&HIGH));
    assert!(w.walking_route(HIGH).is_some());
}

/// What: a campaign of an older release does not change. How: with the same
/// ramp tiles on both floors, a step stays on the floor and nothing is built.
#[test]
fn an_older_campaign_walks_over_ramps_on_the_same_floor() {
    let old = Wave::of_release("0.209.0").unwrap();
    let mut w = two_floors(&[".lh.", "...."], &[".LH.", "...."], old);
    assert!(w.build_ramp(LOW, RampKind::Low).is_err());
    step(&mut w, Direction::North);
    assert_eq!(step(&mut w, Direction::East), Outcome::Moved);
    assert_eq!((w.active_zone(), w.player()), (lower_id().as_str(), HIGH));
    assert!(w.validate_layered_zones().is_err());
}

fn bn_floor_with(
    rows: &[&str],
    at: Point,
    wave: Wave,
    spawn: Option<(Point, &str)>,
) -> World<'static> {
    let bn = crate::catalog::checkout::data();
    let spec: MapSpec = serde_json::from_value(json!({
        "rows": rows,
        "fill_ter": "t_floor",
        "terrain": {
            "l": "t_ramp_up_low",
            "h": "t_ramp_up_high",
            "L": "t_ramp_down_low",
            "H": "t_ramp_down_high",
            "r": "t_rock",
            "o": "t_open_air"
        }
    }))
    .unwrap();
    let spawns = spawn
        .into_iter()
        .map(|(p, id)| crate::Spawn::new(crate::SpawnKind::Monster, id, p, 1))
        .collect();
    let mut w = World::from_frontier(
        crate::GeneratedMap {
            map: spec.build(bn).unwrap(),
            spawns,
        },
        42,
        at,
    )
    .unwrap();
    w.enable_wave(wave).unwrap();
    let survivor = Survivor::new(bn);
    w.set_survivor(survivor).unwrap();
    let mut profile = crate::character::CharacterProfile::valley(survivor, 0);
    profile.skills.insert("survival".into(), 1);
    w.enable_training(&profile).unwrap();
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_needs().unwrap();
    w.enable_monster_tactics().unwrap();
    w.enable_advanced_tactics().unwrap();
    w.enable_lifecycle(42).unwrap();
    let calendar = Calendar::new(0, 12, 30).unwrap();
    w.enable_senses(calendar).unwrap();
    w.enable_mobility(0).unwrap();
    w.enable_environment(calendar, 42).unwrap();
    w.enable_thermoregulation().unwrap();
    w.enable_hazard_fields().unwrap();
    w.enable_web_fields().unwrap();
    w.enable_settlement(calendar).unwrap();
    w
}

fn bn_floor(rows: &[&str], at: Point, wave: Wave) -> World<'static> {
    bn_floor_with(rows, at, wave, None)
}

/// What: a rider carries a horse up and down a ramp and survives a save on
/// the upper floor, while an older release stays on the ground floor.
#[test]
fn a_mounted_survivor_rides_up_and_down_a_ramp_and_resumes() {
    let base = |wave| {
        let mut w = bn_floor_with(
            &["......", ".lh...", "......"],
            Point { x: 0, y: 1 },
            wave,
            Some((Point { x: 1, y: 1 }, "mon_horse")),
        );
        w.enable_animal_mounts(175).unwrap();
        w.enable_animal_care().unwrap();
        w.enable_mounted_travel().unwrap();
        w
    };
    let make = |wave| {
        let mut w = base(wave);
        let upper = bn_floor(&["......", ".LH...", "......"], Point { x: 0, y: 1 }, wave);
        w.enter_zone(&upper_id(), Some(upper)).unwrap();
        w.enter_zone(&lower_id(), None).unwrap();
        w
    };
    let mut w = make(Wave::CURRENT);
    for name in ["cattlefodder", "horse_tack"] {
        let id = w.place_single_by_id(Point { x: 1, y: 1 }, name).unwrap();
        assert!(matches!(w.pickup(id), Outcome::PickedUp(_)));
    }
    w.feed_animal(Direction::East).unwrap();
    w.toggle_animal_tack(Direction::East).unwrap();
    w.mount_animal(Direction::East).unwrap();
    assert!(w.is_riding());
    // Mounting placed the rider on LOW (1,1); one step east climbs HIGH (2,1).
    assert_eq!(w.player(), Point { x: 1, y: 1 });
    assert_eq!(step(&mut w, Direction::East), Outcome::Moved);
    assert_eq!(
        (w.active_zone(), w.player()),
        (upper_id().as_str(), Point { x: 2, y: 1 })
    );
    assert!(w.is_riding());

    let snap = w.snapshot().unwrap();
    let mut resumed = base(Wave::CURRENT);
    resumed
        .restore_snapshot(&snap, |id| {
            if id == upper_id() {
                Ok(bn_floor(
                    &["......", ".LH...", "......"],
                    Point { x: 0, y: 1 },
                    Wave::CURRENT,
                ))
            } else {
                Ok(base(Wave::CURRENT))
            }
        })
        .unwrap();
    assert!(resumed.is_riding());
    assert_eq!(step(&mut resumed, Direction::West), Outcome::Moved);
    assert_eq!(
        (resumed.active_zone(), resumed.player()),
        (lower_id().as_str(), Point { x: 1, y: 1 })
    );
    assert!(resumed.is_riding());

    let mut old = make(Wave::of_release("0.209.0").unwrap());
    for name in ["cattlefodder", "horse_tack"] {
        let id = old.place_single_by_id(Point { x: 1, y: 1 }, name).unwrap();
        assert!(matches!(old.pickup(id), Outcome::PickedUp(_)));
    }
    old.feed_animal(Direction::East).unwrap();
    old.toggle_animal_tack(Direction::East).unwrap();
    old.mount_animal(Direction::East).unwrap();
    assert_eq!(step(&mut old, Direction::East), Outcome::Moved);
    assert_eq!(old.active_zone(), lower_id());
    assert_eq!(old.player(), Point { x: 2, y: 1 });
}

/// What: a hostile monster pursues across a ramp in the direction of its flag
/// (up via high end, down via low end only), survives a save mid-pursuit, and
/// an older release refuses a snapshot with a one-way ramp passage.
#[test]
fn a_monster_pursues_across_a_ramp_and_resumes() {
    let base = |wave| {
        let mut w = bn_floor_with(
            &["......", ".lh...", "......"],
            Point { x: 1, y: 1 },
            wave,
            Some((Point { x: 0, y: 1 }, "mon_zombie")),
        );
        w.enable_layered_floors(None).unwrap();
        w
    };
    let mut w = base(Wave::CURRENT);
    let upper = bn_floor(
        &["......", ".LH...", "......"],
        Point { x: 1, y: 1 },
        Wave::CURRENT,
    );
    w.enter_zone(&upper_id(), Some(upper)).unwrap();
    w.enter_zone(&lower_id(), None).unwrap();
    // Wait once so the zombie acquires the player as a target, then climb.
    w.apply(Action::Wait);
    assert_eq!(step(&mut w, Direction::East), Outcome::Moved);
    assert_eq!(w.active_zone(), upper_id());
    assert_eq!(w.approaching_monsters(), 1);
    w.validate_layered_zones().unwrap();

    // Save and restore mid-pursuit, verifying closed-gate rejection too.
    let snap = w.snapshot().unwrap();
    let mut resumed = base(Wave::CURRENT);
    resumed
        .restore_snapshot(&snap, |id| {
            if id == upper_id() {
                Ok(bn_floor(
                    &["......", ".LH...", "......"],
                    Point { x: 1, y: 1 },
                    Wave::CURRENT,
                ))
            } else {
                Ok(base(Wave::CURRENT))
            }
        })
        .unwrap();
    assert_eq!(resumed.approaching_monsters(), 1);
    let mut old = base(Wave::of_release("0.209.0").unwrap());
    assert!(old
        .restore_snapshot(&snap, |_| {
            Ok(bn_floor(
                &["......", ".LH...", "......"],
                Point { x: 1, y: 1 },
                Wave::of_release("0.209.0").unwrap(),
            ))
        })
        .is_err());

    // Step two tiles east off (2,1) so the pursuing zombie can arrive with room to circle back.
    assert_eq!(step(&mut resumed, Direction::East), Outcome::Moved);
    assert_eq!(step(&mut resumed, Direction::East), Outcome::Moved);
    for _ in 0..20 {
        if !resumed.monsters().is_empty() {
            break;
        }
        resumed.apply(Action::Wait);
    }
    assert_eq!(resumed.monsters().len(), 1);
    assert_eq!(resumed.approaching_monsters(), 0);

    // Go around the zombie to the low end (1,1), descend to lower, and step
    // west off (1,1) so the zombie can pursue down through LOW.
    assert_eq!(step(&mut resumed, Direction::South), Outcome::Moved);
    assert_eq!(step(&mut resumed, Direction::West), Outcome::Moved);
    assert_eq!(step(&mut resumed, Direction::West), Outcome::Moved);
    assert_eq!(step(&mut resumed, Direction::West), Outcome::Moved);
    assert_eq!(step(&mut resumed, Direction::North), Outcome::Moved);
    assert_eq!(resumed.active_zone(), lower_id());
    assert_eq!(step(&mut resumed, Direction::West), Outcome::Moved);
    for _ in 0..20 {
        if !resumed.monsters().is_empty() {
            break;
        }
        resumed.apply(Action::Wait);
    }
    assert_eq!(resumed.monsters().len(), 1);
}

/// What: a vehicle drives up the high end of a ramp and down the low end on
/// the same coordinates, survives a save upstairs, and refuses a blocked
/// landing without changing either floor.
#[test]
fn a_vehicle_drives_up_and_down_a_ramp_and_resumes() {
    use crate::world::vehicles::{VehicleAction, VehicleCatalog};
    let vehicles = VehicleCatalog::load(
        &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json"),
    )
    .unwrap();
    let calendar = Calendar::new(0, 12, 30).unwrap();
    let make = |wave| {
        let mut w = bn_floor(&["......", ".lh...", "......"], Point { x: 1, y: 0 }, wave);
        let upper = bn_floor(&["......", ".LH...", "......"], Point { x: 1, y: 0 }, wave);
        w.enable_vehicles(&vehicles, calendar).unwrap();
        w.enter_zone(&upper_id(), Some(upper)).unwrap();
        w.enter_zone(&lower_id(), None).unwrap();
        w
    };
    let mut w = make(Wave::CURRENT);
    let vid = w
        .spawn_vehicle("bicycle", Point { x: 1, y: 1 }, Direction::East, 0)
        .unwrap();
    w.vehicle_action(vid, VehicleAction::Board).unwrap();
    w.vehicle_action(vid, VehicleAction::Start).unwrap();
    w.vehicle_action(
        vid,
        VehicleAction::Drive {
            steer: 0,
            throttle: 1,
        },
    )
    .unwrap();
    assert_eq!(w.active_zone(), upper_id());
    assert_eq!(w.vehicle(vid).unwrap().zone, upper_id());
    assert_eq!(w.vehicle(vid).unwrap().origin, Point { x: 2, y: 1 });
    assert_eq!(w.player(), Point { x: 2, y: 1 });

    let snap = w.snapshot().unwrap();
    let mut resumed = bn_floor(
        &["......", ".lh...", "......"],
        Point { x: 1, y: 0 },
        Wave::CURRENT,
    );
    resumed.enable_vehicles(&vehicles, calendar).unwrap();
    resumed
        .restore_snapshot(&snap, |id| {
            let rows = if id == upper_id() {
                ["......", ".LH...", "......"]
            } else {
                ["......", ".lh...", "......"]
            };
            Ok(bn_floor(&rows, Point { x: 1, y: 0 }, Wave::CURRENT))
        })
        .unwrap();
    assert_eq!(resumed.active_zone(), upper_id());
    assert_eq!(resumed.vehicle(vid).unwrap().zone, upper_id());
    resumed
        .vehicle_action(
            vid,
            VehicleAction::Drive {
                steer: 0,
                throttle: -1,
            },
        )
        .unwrap();
    resumed
        .vehicle_action(
            vid,
            VehicleAction::Drive {
                steer: 0,
                throttle: -1,
            },
        )
        .unwrap();
    assert_eq!(resumed.active_zone(), lower_id());
    assert_eq!(resumed.vehicle(vid).unwrap().zone, lower_id());
    assert_eq!(resumed.vehicle(vid).unwrap().origin, Point { x: 1, y: 1 });

    // A monster on the upper landing blocks the ramp drive cleanly.
    let mut blocked = make(Wave::CURRENT);
    blocked.enter_zone(&upper_id(), None).unwrap();
    blocked
        .spawn_monster(Point { x: 2, y: 1 }, "mon_zombie")
        .unwrap();
    blocked.enter_zone(&lower_id(), None).unwrap();
    let vid = blocked
        .spawn_vehicle("bicycle", Point { x: 1, y: 1 }, Direction::East, 0)
        .unwrap();
    blocked.vehicle_action(vid, VehicleAction::Board).unwrap();
    blocked.vehicle_action(vid, VehicleAction::Start).unwrap();
    assert!(blocked
        .vehicle_action(
            vid,
            VehicleAction::Drive {
                steer: 0,
                throttle: 1,
            },
        )
        .is_err());
    assert_eq!(blocked.active_zone(), lower_id());
    assert_eq!(blocked.vehicle(vid).unwrap().origin, Point { x: 1, y: 1 });

    // An unattended (autopilot) drive stops on the ramp without crossing.
    let mut auto = make(Wave::CURRENT);
    let vid = auto
        .spawn_vehicle("bicycle", Point { x: 1, y: 1 }, Direction::East, 0)
        .unwrap();
    auto.drive_autopilot_test(vid, &vehicles, 0, 2).unwrap();
    assert_eq!(auto.active_zone(), lower_id());
    assert_eq!(auto.vehicle(vid).unwrap().zone, lower_id());
    assert_eq!(auto.vehicle(vid).unwrap().origin, Point { x: 2, y: 1 });
    assert_eq!(auto.vehicle(vid).unwrap().speed, 0);

    // Closed-gate 0.209.0 drive stays on the ground floor over ramp tiles.
    let mut old = make(Wave::of_release("0.209.0").unwrap());
    let vid = old
        .spawn_vehicle("bicycle", Point { x: 1, y: 1 }, Direction::East, 0)
        .unwrap();
    old.vehicle_action(vid, VehicleAction::Board).unwrap();
    old.vehicle_action(vid, VehicleAction::Start).unwrap();
    old.vehicle_action(
        vid,
        VehicleAction::Drive {
            steer: 0,
            throttle: 1,
        },
    )
    .unwrap();
    assert_eq!(old.active_zone(), lower_id());
    assert_eq!(old.vehicle(vid).unwrap().zone, lower_id());
    assert_eq!(old.vehicle(vid).unwrap().origin, Point { x: 2, y: 1 });
}

/// What: raising a bare upper floor copies roofs from below, preserves them
/// across restore (including vehicle zone ledger), omits `bare` from snapshots
/// without raised floors, rejects tampered `bare` on `0.209.0`, and refuses
/// raising an unvisited `z = 0` surface from underground.
#[test]
fn bare_floor_copies_roofs_omits_default_and_refuses_z_zero() {
    use crate::world::vehicles::VehicleCatalog;
    let vehicles = VehicleCatalog::load(
        &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json"),
    )
    .unwrap();
    let calendar = Calendar::new(0, 12, 30).unwrap();
    let mut w = bn_floor(&["..", ".."], Point { x: 0, y: 0 }, Wave::CURRENT);
    w.enable_vehicles(&vehicles, calendar).unwrap();
    w.populate_vehicle_sections(None, 42).unwrap();
    let plain = serde_json::to_string(&w.snapshot().unwrap()).unwrap();
    assert!(!plain.contains("\"bare\""));
    let report = w
        .build_stairs(Point { x: 1, y: 0 }, super::super::StairKind::WoodUp)
        .unwrap();
    assert!(w.is_bare_floor(&report.to_zone));
    w.validate_vehicle_zones().unwrap();
    let snap = w.snapshot().unwrap();
    let mut restored = bn_floor(&["..", ".."], Point { x: 0, y: 0 }, Wave::CURRENT);
    restored.enable_vehicles(&vehicles, calendar).unwrap();
    restored.populate_vehicle_sections(None, 42).unwrap();
    restored
        .restore_snapshot(&snap, |_| unreachable!())
        .unwrap();
    restored.validate_vehicle_zones().unwrap();
    let upper = restored.zone_map(&report.to_zone).unwrap();
    assert_eq!(
        upper.at(Point { x: 1, y: 0 }).unwrap().terrain.id,
        "t_wood_stairs_down"
    );
    let roof = upper.at(Point { x: 0, y: 0 }).unwrap().terrain.id.as_str();
    assert_ne!(roof, "t_open_air");

    // A tampered 0.209.0 snapshot carrying `bare` must be refused in restore_settlement.
    let mut old = bn_floor(
        &["..", ".."],
        Point { x: 0, y: 0 },
        Wave::of_release("0.209.0").unwrap(),
    );
    let mut tampered = serde_json::to_value(old.snapshot().unwrap()).unwrap();
    tampered["settlement"]["zones"]["valley"]["bare"] = json!([2, 2]);
    let tampered: crate::WorldSnapshot = serde_json::from_value(tampered).unwrap();
    let err = old
        .restore_snapshot(&tampered, |_| unreachable!())
        .unwrap_err();
    assert!(
        err.to_string().contains("bare floor"),
        "unexpected error: {err}"
    );

    let bn = crate::catalog::checkout::data();
    let spec: MapSpec = serde_json::from_value(json!({
        "rows": [".r"],
        "fill_ter": "t_floor",
        "terrain": {"r": "t_rock"}
    }))
    .unwrap();
    let mut map = spec.build(bn).unwrap();
    map.set_elevation(-1);
    let mut cellar = World::new(map, Point { x: 0, y: 0 }).unwrap();
    cellar.enable_wave(Wave::CURRENT).unwrap();
    cellar.set_survivor(Survivor::new(bn)).unwrap();
    cellar.enable_injuries().unwrap();
    cellar.zones.active = Some(
        LevelCoord {
            region: RegionCoord::new(0, 0),
            z: -1,
        }
        .zone_id(),
    );
    cellar.enable_settlement(Calendar::default()).unwrap();
    assert!(cellar
        .build_stairs(Point { x: 1, y: 0 }, super::super::StairKind::MineUp)
        .is_err());
}

/// What: direct `build_ramp` checks `ramp_ready`, and both `build_ramp` and
/// `build_stairs` reject impassable destination furniture without changing
/// either floor.
#[test]
fn direct_build_checks_ramp_order_and_impassable_destination_furniture() {
    let bn = crate::catalog::checkout::data();
    let locker = bn.furniture("f_locker").unwrap();
    let floor_ter = bn.terrain("t_floor").unwrap();
    let mut w = bn_floor(&FLAT, Point { x: 0, y: 1 }, Wave::CURRENT);
    let upper = bn_floor(&FLAT, Point { x: 0, y: 1 }, Wave::CURRENT);
    w.enter_zone(&upper_id(), Some(upper)).unwrap();
    w.enter_zone(&lower_id(), None).unwrap();

    // Direct high ramp without an adjacent low ramp must fail.
    assert!(w.build_ramp(HIGH, RampKind::High).is_err());
    assert_eq!(w.map().at(HIGH).unwrap().terrain.id, "t_floor");

    // Impassable furniture upstairs blocks both build_ramp and build_stairs.
    w.enter_zone(&upper_id(), None).unwrap();
    w.set_site_tile(
        LOW,
        Cell {
            terrain: floor_ter,
            furniture: Some(locker),
        },
    );
    w.enter_zone(&lower_id(), None).unwrap();
    assert!(w.build_ramp(LOW, RampKind::Low).is_err());
    assert!(w
        .build_stairs(LOW, super::super::StairKind::WoodUp)
        .is_err());
    assert_eq!(w.map().at(LOW).unwrap().terrain.id, "t_floor");
    assert_eq!(
        w.zone_map(&upper_id()).unwrap().at(LOW).unwrap().terrain.id,
        "t_floor"
    );
}

/// What: a game opens again after a noise below went up a ramp. Why: a ramp is
/// a passage of its own for each way, and the check of a save looked for the
/// noise at the other one. How: walk up and down, call out, save and load.
#[test]
fn a_noise_that_went_up_a_ramp_opens_again() {
    let at = |x| Point { x, y: 1 };
    let lower = || {
        let mut w = bn_floor(&["......", ".lh...", "......"], at(0), Wave::CURRENT);
        w.enable_layered_floors(None).unwrap();
        w
    };
    let upper = || bn_floor(&["......", ".LH...", "......"], at(0), Wave::CURRENT);
    let mut w = lower();
    w.enter_zone(&upper_id(), Some(upper())).unwrap();
    w.enter_zone(&lower_id(), None).unwrap();
    for dir in [Direction::East, Direction::East, Direction::West] {
        assert_eq!(step(&mut w, dir), Outcome::Moved);
    }
    assert_eq!(w.active_zone(), lower_id());
    w.apply(Action::Wait);
    w.emit_sound(at(1), 90).unwrap();
    let snap = w.snapshot().unwrap();
    lower().restore_snapshot(&snap, |_| Ok(upper())).unwrap();
}

/// What: a chair is pushed up a ramp and pulled down again, as in BN. Why: up
/// it asks for half as much strength more, and a slope takes twice the time of
/// a flat step. How: take each step with the chair and once more without it;
/// the difference is the effort. Save and load between the steps.
#[test]
fn a_held_chair_goes_up_a_ramp_and_down_again() {
    let at = |x| Point { x, y: 1 };
    let lower = |wave| {
        let mut w = bn_floor(&["........", "...lh...", "........"], at(1), wave);
        w.enable_layered_floors(None).unwrap();
        w
    };
    let upper = |wave| bn_floor(&["........", "...LH...", "........"], at(1), wave);
    let make = |wave| {
        let mut w = lower(wave);
        w.enter_zone(&upper_id(), Some(upper(wave))).unwrap();
        w.enter_zone(&lower_id(), None).unwrap();
        let mut cell = w.map().at(at(2)).unwrap();
        cell.furniture = w.map().catalog().furniture("f_chair");
        w.edit_floor(&lower_id(), at(2), cell).unwrap();
        w.grab_furniture(at(2)).unwrap();
        w
    };
    let chair = |w: &World<'_>, up: bool, x| {
        let id = if up { upper_id() } else { lower_id() };
        let cell = w.zone_map(&id).unwrap().at(at(x)).unwrap();
        cell.furniture.is_some_and(|f| f.id == "f_chair")
    };
    let mut w = make(Wave::CURRENT);
    let need = w.held_furniture().unwrap().1.site.required_strength;
    let need = u64::from(need.unwrap());
    let climb = (need * 3).div_ceil(2) * 20;
    for (dir, me_up, me, up, x, effort) in [
        (Direction::East, false, 2, false, 3, need * 10),
        (Direction::East, false, 3, true, 4, climb),
        (Direction::East, true, 4, true, 5, need * 10),
        (Direction::East, true, 5, true, 6, need * 10),
        (Direction::West, true, 4, true, 5, need * 10),
        (Direction::West, false, 3, true, 4, need * 10),
        (Direction::West, false, 2, false, 3, need * 20),
        (Direction::West, false, 1, false, 2, need * 10),
    ] {
        let snap = w.snapshot().unwrap();
        let mut next = lower(Wave::CURRENT);
        next.restore_snapshot(&snap, |_| Ok(upper(Wave::CURRENT)))
            .unwrap();
        w = next;
        let before = w.elapsed_moves();
        let mut free = w.clone();
        free.release_furniture().unwrap();
        // The chair itself is an obstacle for a walk without it.
        let ahead = free.player().neighbor(dir).unwrap();
        for id in [lower_id(), upper_id()] {
            let mut cell = free.zone_map(&id).unwrap().at(ahead).unwrap();
            cell.furniture = None;
            free.edit_floor(&id, ahead, cell).unwrap();
        }
        assert_eq!(step(&mut free, dir), Outcome::Moved);
        assert_eq!(step(&mut w, dir), Outcome::Moved, "{dir:?} {me}");
        let floor = if me_up { upper_id() } else { lower_id() };
        assert_eq!((w.active_zone(), w.player()), (floor.as_str(), at(me)));
        assert!(chair(&w, up, x), "{dir:?} {me}");
        assert!(w.held_furniture().is_some(), "{dir:?} {me}");
        let walk = free.elapsed_moves() - before;
        assert_eq!(w.elapsed_moves() - before - walk, effort, "{dir:?} {me}");
    }

    // An older game keeps the chair off the ramp.
    let mut old = make(Wave::of_release("0.223.0").unwrap());
    let before = old.elapsed_moves();
    assert_eq!(step(&mut old, Direction::East), Outcome::Blocked);
    assert_eq!(old.elapsed_moves() - before, 50);
    assert!(chair(&old, false, 2));
}

/// What: a step to the side onto a ramp leaves the floor, so the hand opens
/// and the chair stays. How: stand on the low end with a chair to the north.
#[test]
fn a_climb_past_the_held_chair_opens_the_hand() {
    let low = Point { x: 3, y: 1 };
    let mut w = bn_floor(&["........", "...lh...", "........"], low, Wave::CURRENT);
    let upper = bn_floor(&["........", "...LH...", "........"], low, Wave::CURRENT);
    w.enter_zone(&upper_id(), Some(upper)).unwrap();
    w.enter_zone(&lower_id(), None).unwrap();
    let north = Point { x: 3, y: 0 };
    let mut cell = w.map().at(north).unwrap();
    cell.furniture = w.map().catalog().furniture("f_chair");
    w.edit_floor(&lower_id(), north, cell).unwrap();
    w.grab_furniture(north).unwrap();
    w.take_news();
    assert_eq!(step(&mut w, Direction::East), Outcome::Moved);
    assert_eq!(w.active_zone(), upper_id());
    assert!(w.held_furniture().is_none());
    assert!(w.take_news().contains(&crate::WorldNews::HandsOff));
    let below = w.zone_map(&lower_id()).unwrap();
    assert!(below.at(north).unwrap().furniture.is_some());
}
