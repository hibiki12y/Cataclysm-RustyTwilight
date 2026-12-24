//! The Hub elevator carries the vehicles on its platform, as the player rides
//! it with `[`.
use crt_core::{
    community::NpcAction, overmap::RegionCoord, Action, Direction, Outcome, Point, Survivor,
};

use crate::{
    client::tests::{assert_same, checkout},
    controls::{
        panels::tests::{frames, reload},
        Session,
    },
    mission::{Mission, Start},
};

const TOP: Point = Point { x: 39, y: 20 };

/// A game at the Hub elevator with clearance.
fn at_the_lift() -> Mission<'static> {
    ride_up(start())
}

/// The same from a game that a save can start from: the walk to the Hub is
/// made after the session began.
fn session_at_the_lift() -> Session<'static> {
    let mut game = Session::new(start());
    game.mission = ride_up(game.mission.clone());
    game
}

fn start() -> Mission<'static> {
    let (data, maps) = checkout();
    Start {
        campaign: true,
        seed: Some(42),
        survivor: Some(Survivor::new(data)),
        quest_id: Some("MISSION_ROBOFAC_INTERCOM_3"),
        ..Default::default()
    }
    .build(data, Some(maps))
    .unwrap()
}

fn ride_up(mut game: Mission<'static>) -> Mission<'static> {
    let (data, _) = checkout();
    let home = game.world.player();
    game.world
        .give_starting_item(data.item_kind("template_photonics").unwrap())
        .unwrap();
    game.world.interact_npc(1, NpcAction::Accept).unwrap();
    // Skip the long walk. The first of the two roads is really crossed, so
    // that the maps of the save stay connected.
    let region = RegionCoord::new(2, 0);
    let site = game.campaign.as_ref().unwrap().field_route[&region].clone();
    let valley = game.world.active_zone().to_owned();
    let exit = game.region_exit(Direction::East).expect("a road east");
    game.world
        .enter_zone_at(&region.zone_id(), Some(site.fresh(0).unwrap()), TOP)
        .unwrap();
    game.world.enter_zone_at(&valley, None, exit).unwrap();
    game.cross_boundary(Direction::East).unwrap();
    game.world.enter_zone_at(&valley, None, home).unwrap();
    let report = NpcAction::Complete {
        skills: Default::default(),
    };
    game.world.interact_npc(1, report).unwrap();
    game.world
        .enter_zone_at(&region.zone_id(), None, TOP)
        .unwrap();
    game.world.populate_residents(site.sections(0), 42).unwrap();
    if game.world.vehicles_enabled() {
        game.world
            .populate_vehicle_sections(site.sections(0), 42)
            .unwrap();
    }
    game
}

fn park(mission: &mut Mission<'static>, at: Point) -> bool {
    mission
        .world
        .spawn_vehicle("bicycle", at, Direction::North, 100)
        .is_ok()
}

/// The squares of the platform other than the one of the player, or the
/// squares around it.
fn platform(mission: &Mission<'static>) -> Vec<Point> {
    let tiles = mission.world.elevator_tiles(mission.world.player());
    assert!(tiles.len() > 1, "the player stands on the platform");
    let tiles = tiles.iter().map(|&(x, y)| Point { x, y });
    tiles.filter(|&p| p != mission.world.player()).collect()
}

/// A platform square from which the bicycle stays on the platform.
fn inside(base: &Mission<'static>) -> Point {
    platform(base)
        .into_iter()
        .find(|&p| {
            let mut mission = base.clone();
            park(&mut mission, p) && {
                let mut game = Session::new(mission);
                game.key('[').is_ok()
            }
        })
        .expect("a place for the bicycle")
}

/// A platform square from which the bicycle reaches across the edge.
fn across(base: &Mission<'static>) -> Point {
    platform(base)
        .into_iter()
        .find(|&p| {
            let mut mission = base.clone();
            park(&mut mission, p) && {
                let mut game = Session::new(mission);
                game.key('[')
                    .is_err_and(|e| e.to_string().contains("here is blocking"))
            }
        })
        .expect("a place across the edge")
}

fn bicycle_floors(game: &Session) -> Vec<String> {
    let vehicles = game.mission.world.vehicles();
    vehicles
        .filter(|v| v.prototype == "bicycle")
        .map(|v| v.zone.clone())
        .collect()
}

fn refused(game: &mut Session<'static>, english: &str, korean: &str) {
    let world = |game: &Session| serde_json::to_value(game.mission.world.snapshot().unwrap());
    let before = world(game).unwrap();
    assert!(game.key('[').is_err());
    assert!(world(game).unwrap() == before, "nothing moved");
    let screens = frames(game);
    assert!(screens.iter().any(|f| f.contains(english)), "{screens:#?}");
    assert!(screens.iter().any(|f| f.contains(korean)), "{screens:#?}");
}

/// The bicycle rides down and up again with the player, and a save in between
/// keeps it. Why: BN `elevator::move_vehicles`.
#[test]
fn a_vehicle_on_the_platform_rides_the_hub_elevator() {
    let base = at_the_lift();
    let at = inside(&base);
    let mut game = session_at_the_lift();
    assert!(park(&mut game.mission, at));
    let above = bicycle_floors(&game);
    game.key('[').unwrap();
    assert_eq!(game.mission.world.elevation(), -2);
    let below = bicycle_floors(&game);
    assert_ne!(above, below);
    assert_eq!(below, [game.mission.world.active_zone()]);
    frames(&game);
    let mut game = reload(&game);
    assert_eq!(bicycle_floors(&game), below);
    game.key(']').unwrap();
    assert_eq!(bicycle_floors(&game), above);
    assert_same(&game, &reload(&game), ());
}

/// A vehicle across the edge of the platform stops the ride: nothing moves and
/// the reason shows in both languages. Why: BN `warn_blocking`.
#[test]
fn a_vehicle_across_the_edge_blocks_the_hub_elevator() {
    let base = at_the_lift();
    let at = across(&base);
    let mut mission = base.clone();
    assert!(park(&mut mission, at));
    let mut game = Session::new(mission);
    refused(&mut game, "here is blocking", "여기서");
}

/// A vehicle that waits on the platform below stops the ride too.
#[test]
fn a_vehicle_at_the_destination_blocks_the_hub_elevator() {
    let base = at_the_lift();
    let at = inside(&base);
    // Ride once to learn the floor and the landing, then park there before
    // another ride.
    let mut game = Session::new(base.clone());
    game.key('[').unwrap();
    let below = game.mission.world.active_zone().to_owned();
    let landing = game.mission.world.player();
    let mut mission = base.clone();
    let shift = |n: u16, from: u16, to: u16| n + to - from;
    let under = Point {
        x: shift(at.x, TOP.x, landing.x),
        y: shift(at.y, TOP.y, landing.y),
    };
    let region = RegionCoord::new(2, 0);
    let site = &mission.campaign.as_ref().unwrap().field_route[&region];
    let floor = site.fresh(-2).unwrap();
    let above = mission.world.active_zone().to_owned();
    mission
        .world
        .enter_zone_at(&below, Some(floor), landing)
        .unwrap();
    assert!(park(&mut mission, under));
    mission.world.enter_zone_at(&above, None, TOP).unwrap();
    let mut game = Session::new(mission);
    refused(&mut game, "at the destination floor", "도착 층에서");
}
