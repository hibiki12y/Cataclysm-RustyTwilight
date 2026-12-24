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
    w.build_ramp(LOW, RampKind::Low, true).unwrap();
    w.build_ramp(HIGH, RampKind::High, true).unwrap();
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

/// What: BN asks for a low end beside the high end, and `check_empty` for a
/// wooden ramp. How: try both against a site that fails them; nothing changes.
#[test]
fn a_high_end_alone_or_an_occupied_site_is_refused() {
    let mut w = two_floors(&FLAT, &FLAT, Wave::CURRENT);
    assert!(w.build_ramp(HIGH, RampKind::High, false).is_err());
    assert_eq!(w.map().at(HIGH).unwrap().terrain.id, "t_floor");
    w.build_ramp(LOW, RampKind::Low, false).unwrap();
    assert!(w.build_ramp(LOW, RampKind::Low, true).is_err());
    w.build_ramp(HIGH, RampKind::High, false).unwrap();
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
    assert!(w.build_ramp(LOW, RampKind::Low, false).is_err());
    step(&mut w, Direction::North);
    assert_eq!(step(&mut w, Direction::East), Outcome::Moved);
    assert_eq!((w.active_zone(), w.player()), (lower_id().as_str(), HIGH));
    assert!(w.validate_layered_zones().is_err());
}
