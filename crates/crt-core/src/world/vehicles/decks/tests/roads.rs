//! The double-decker bus of BN on open pavement.
use super::{super::super::VehicleAction, *};
use crate::{catalog::checkout::checkout, community::Duty, Action, Cell, Map};

mod helm;
mod losses;
mod trip;

const SIDE: u16 = 64;
const START: Point = Point { x: 30, y: 30 };

fn cell(terrain: &str) -> Cell<'static> {
    Cell {
        terrain: checkout().0.terrain(terrain).unwrap(),
        furniture: None,
    }
}

/// Far from the bus.
const ZOMBIE: (Point, &str) = (Point { x: 4, y: 60 }, "mon_zombie");

fn field(rows: &[(Point, &str)]) -> World<'static> {
    let mut cells = vec![cell("t_pavement"); usize::from(SIDE) * usize::from(SIDE)];
    for (at, terrain) in rows {
        cells[usize::from(at.y) * usize::from(SIDE) + usize::from(at.x)] = cell(terrain);
    }
    let map = Map::from_cells(&checkout().0, SIDE, SIDE, cells);
    World::new(map, Point { x: 0, y: 0 }).unwrap()
}

fn region(rows: &[(Point, &str)]) -> World<'static> {
    let mut w = field(rows);
    w.spawn_monster(ZOMBIE.0, ZOMBIE.1).unwrap();
    w
}

/// The wide valley has no upper floors, so the bus stands in the next region.
fn valley() -> World<'static> {
    fresh(false)
}

fn fresh(weather: bool) -> World<'static> {
    let data = &checkout().0;
    let mut w = field(&[]);
    w.set_survivor(Survivor::new(data)).unwrap();
    w.seed_combat(42);
    w.enable_wave(Wave::CURRENT).unwrap();
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_monster_tactics().unwrap();
    w.enable_advanced_tactics().unwrap();
    w.enable_ranged().unwrap();
    w.enable_settlement(Calendar::default()).unwrap();
    w.enable_lifecycle(42).unwrap();
    if weather {
        w.enable_needs().unwrap();
        w.enable_environment(Calendar::default(), 42).unwrap();
        w.enable_food_temperature().unwrap();
    }
    w.enable_senses(Calendar::default()).unwrap();
    w.enable_community(data.community_catalog().unwrap())
        .unwrap();
    w.enable_vehicles(data.vehicle_catalog().unwrap(), Calendar::default())
        .unwrap();
    if weather {
        w.enable_vehicle_refrigeration().unwrap();
    }
    w.enable_vehicle_cables().unwrap();
    w.enable_traps(42).unwrap();
    w.enable_vehicle_hazards(42).unwrap();
    w
}

const REGION: RegionCoord = RegionCoord::new(1, 0);

fn upstairs() -> String {
    LevelCoord {
        region: REGION,
        z: 1,
    }
    .zone_id()
}

fn road(rows: &[(Point, &str)]) -> World<'static> {
    let mut w = valley();
    w.enter_zone(&REGION.zone_id(), Some(region(rows))).unwrap();
    w
}

fn bus(rows: &[(Point, &str)]) -> World<'static> {
    let mut w = road(rows);
    w.spawn_vehicle("bus_double_decker", START, Direction::East, 100)
        .unwrap();
    w
}

/// The mount of the stairs, and the square on which it is now.
fn stairs(w: &World<'_>) -> Point {
    let v = w.vehicle(1).unwrap();
    let part = v
        .working(w.parts_data())
        .find(|(_, d)| d.has_flag("VEHICLE_STAIRS_UP"))
        .unwrap()
        .0;
    v.position(part.offset).unwrap()
}

fn go_up(w: &mut World<'static>) {
    w.player = stairs(w);
    w.climb_vehicle(Vertical::Up, None, None).unwrap();
}

fn drive(w: &mut World<'static>, steer: i8, throttle: i8) -> crate::vehicles::VehicleReport {
    w.vehicle_action(1, VehicleAction::Drive { steer, throttle })
        .unwrap()
}

fn start(w: &mut World<'static>) {
    let v = w.vehicle(1).unwrap();
    w.player = v.seat(w.parts_data()).unwrap();
    for action in [VehicleAction::Board, VehicleAction::Start] {
        w.vehicle_action(1, action).unwrap();
    }
}

/// Both decks in one pose on neighbouring floors.
fn assert_joined(w: &World<'_>) {
    let decks: Vec<_> = w.decks(1).collect();
    let pose = |v: &Vehicle| (v.origin, v.facing, v.speed);
    assert_eq!(decks.len(), 2);
    assert_eq!(pose(decks[0]), pose(decks[1]));
    let over = w.deck_zone(&decks[0].zone, 1);
    assert_eq!(over.as_ref(), Some(&decks[1].zone));
}

fn reload(w: &World<'static>) -> World<'static> {
    let snap = w.snapshot().unwrap();
    let mut next = valley();
    next.restore_snapshot(&snap, |_| Ok(region(&[]))).unwrap();
    let [new, old] = [&next.snapshot().unwrap(), &snap].map(|s| serde_json::to_value(s).unwrap());
    assert_eq!(changed("", &new, &old), None);
    next
}

/// The first path at which two saves differ, which reads better than both.
fn changed(path: &str, new: &Value, old: &Value) -> Option<String> {
    if new == old {
        return None;
    }
    match (new, old) {
        (Value::Object(a), Value::Object(b)) => (a.keys().chain(b.keys())).find_map(|k| {
            let [a, b] = [a, b].map(|m| m.get(k).unwrap_or(&Value::Null));
            changed(&format!("{path}/{k}"), a, b)
        }),
        (Value::Array(a), Value::Array(b)) if a.len() == b.len() => (a.iter().zip(b).enumerate())
            .find_map(|(i, (a, b))| changed(&format!("{path}/{i}"), a, b)),
        _ => Some(format!("{path}: {new} instead of {old}")),
    }
}

/// Two seats upstairs.
fn seats(w: &World<'_>) -> [Point; 2] {
    let deck = w.vehicle(2).unwrap();
    let mut seats = deck
        .working(w.parts_data())
        .filter(|(_, d)| d.has_flag("SEAT"))
        .filter_map(|(p, _)| deck.position(p.offset));
    [seats.next().unwrap(), seats.next().unwrap()]
}

/// An upper deck with a friend and a zombie on it, and the survivor below.
fn crowd() -> (World<'static>, u32) {
    let mut w = bus(&[]);
    let id = w
        .spawn_npc("refugee_UyenTran", Point { x: 2, y: 60 })
        .unwrap();
    go_up(&mut w);
    w.climb_vehicle(Vertical::Down, None, None).unwrap();
    let [seat, other] = seats(&w);
    let slot = w.zombies[0].spawn_index;
    let ground = REGION.zone_id();
    w.rehouse_monster(&ground, slot, (&upstairs(), other))
        .unwrap();
    let n = w.npc_mut(id);
    (n.zone, n.position, n.duty) = (upstairs(), seat, Duty::Follow);
    (w, id)
}

/// What: the upper deck follows every step and turn with who stands on it,
/// also on a floor that nobody sees. Why: BN moves all parts of a vehicle at
/// once. How: put a friend and a zombie upstairs, drive and turn, and compare the
/// mount under each of them before and after.
#[test]
fn who_is_upstairs_rides_along() {
    let (mut w, id) = crowd();
    let mounts = |w: &World<'_>| {
        let deck = w.vehicle(2).unwrap();
        let n = w.npc(id).unwrap();
        let zombie = &w.monsters_in(&deck.zone)[0];
        assert_eq!(n.zone, deck.zone);
        (deck.mount_at(n.position), deck.mount_at(zombie.position))
    };
    let before = mounts(&w);
    assert!(before.0.is_some() && before.1.is_some());
    start(&mut w);
    let from = w.vehicle(1).unwrap().origin;
    for (steer, throttle) in [(0, 1), (1, 1), (1, 0), (0, 1), (-1, 0), (0, 1)] {
        let report = drive(&mut w, steer, throttle);
        assert!(!report.collision);
        assert_joined(&w);
        assert_eq!(mounts(&w), before);
    }
    assert_ne!(w.vehicle(1).unwrap().origin, from);
}

/// What: the survivor goes upstairs in a rolling bus, which rolls on without
/// a driver, and comes down again. Why: BN releases the wheel and keeps him
/// aboard. How: climb at speed, wait, and look at the pose, the rider and a
/// save made upstairs.
#[test]
fn the_bus_rolls_on_while_the_driver_is_upstairs() {
    let mut w = bus(&[]);
    start(&mut w);
    drive(&mut w, 0, 1);
    drive(&mut w, 0, 1);
    w.vehicle_action(1, VehicleAction::Release).unwrap();
    w.player = stairs(&w);
    w.refresh_vehicle_sight();
    let origin = w.vehicle(1).unwrap().origin;
    w.climb_vehicle(Vertical::Up, None, None).unwrap();
    assert_eq!(w.boarded_vehicle().unwrap().id, 2);
    assert!(w.passenger_only() && w.is_aboard(1));
    let mount = w.vehicle(2).unwrap().mount_at(w.player);
    for _ in 0..3 {
        w.apply(Action::Wait);
        assert_joined(&w);
        assert_eq!(w.vehicle(2).unwrap().mount_at(w.player), mount);
    }
    assert_ne!(w.vehicle(1).unwrap().origin, origin);
    let mut w = reload(&w);
    w.climb_vehicle(Vertical::Down, None, None).unwrap();
    assert_eq!(w.boarded_vehicle().unwrap().id, 1);
    assert_eq!(w.player, stairs(&w));
    reload(&w);
}

/// What: a wall on the upper floor stops the bus and hurts it, and the floor
/// of a bridge only stops it. Why: BN checks every deck on its own floor, and
/// a floor over a part that has another part below does no damage. How: make
/// the upper floor, put each in the way, and drive.
#[test]
fn walls_and_bridges_above_stop_the_bus() {
    for (terrain, hurt) in [("t_brick_wall", true), ("t_pavement", false)] {
        let mut w = bus(&[]);
        go_up(&mut w);
        w.climb_vehicle(Vertical::Down, None, None).unwrap();
        let nose = w.vehicle(1).unwrap();
        let nose = nose.parts.iter().filter_map(|p| nose.position(p.offset));
        let x = nose.map(|p| p.x).max().unwrap() + 2;
        for y in 0..SIDE {
            w.edit_floor(&upstairs(), Point { x, y }, cell(terrain))
                .unwrap();
        }
        let health = |w: &World<'_>| -> u32 {
            let decks = w.decks(1).flat_map(|v| &v.parts);
            decks.map(|p| u32::from(p.hp)).sum()
        };
        start(&mut w);
        let before = health(&w);
        let hit = (0..4).any(|_| {
            w.vehicle_action(
                1,
                VehicleAction::Drive {
                    steer: 0,
                    throttle: 1,
                },
            )
            .is_ok_and(|r| r.collision)
        });
        assert!(hit, "{terrain}");
        assert_eq!(health(&w) < before, hurt, "{terrain}");
        assert_eq!(w.vehicle(1).unwrap().speed, 0);
        assert_joined(&w);
    }
}

/// What: a thing on the deck floor stays in the air where the bus was and
/// falls to the ground. Why: BN does not move things that lie on a vehicle
/// floor. How: drop one upstairs, drive away, and look below.
#[test]
fn what_lies_on_a_deck_falls_behind() {
    let mut w = bus(&[]);
    go_up(&mut w);
    let at = w.player;
    let kind = w.map().catalog().item_kind("rock").unwrap();
    w.insert_items(kind, 1, Some(at)).unwrap();
    w.climb_vehicle(Vertical::Down, None, None).unwrap();
    assert!(w.items_at(at).is_empty());
    start(&mut w);
    for _ in 0..8 {
        drive(&mut w, 0, 1);
    }
    let v = w.vehicle(1).unwrap();
    assert!(!v.occupies(at));
    assert_eq!(w.items_at(at).len(), 1);
}

/// What: the bus of the game is stable when empty. Why: BN lowers the top
/// speed of a vehicle that carries its mass high. How: compare with the value
/// that BN shows for the empty double-decker.
#[test]
fn the_empty_bus_is_stable() {
    let w = bus(&[]);
    assert_eq!(w.vehicle_stability(1), Some(100));
    assert_eq!(w.vehicle_stability(2), Some(100));
}

/// Give the turn back until `done`, for at most 24 turns as in BN's test.
fn wait_until(w: &mut World<'static>, done: impl Fn(&World<'_>) -> bool) -> bool {
    (0..24).any(|_| {
        w.apply(Action::Wait);
        done(w)
    })
}

/// What: a friend comes along when the survivor changes decks, and comes down
/// alone when the survivor has left the bus. Why: BN followers walk through
/// vehicle stairs. How: go up with a friend beside the stairs, then stand on
/// the road while the friend is upstairs.
#[test]
fn a_friend_uses_the_stairs() {
    let (mut w, id) = crowd();
    // The survivor is below, in the bus.
    assert!(wait_until(&mut w, |w| w.npc(id).unwrap().zone == w.active_zone()));
    reload(&w);
    w.climb_vehicle(Vertical::Up, None, None).unwrap();
    assert!(wait_until(&mut w, |w| w.npc(id).unwrap().zone == upstairs()));
    let at = w.npc(id).unwrap().position;
    assert!(w.deck_holds(&upstairs(), at));
    let mut w = reload(&w);
    w.climb_vehicle(Vertical::Down, None, None).unwrap();
    // Back upstairs, as if the friend had been too far away.
    w.npc_mut(id).zone = upstairs();
    w.npc_mut(id).position = at;
    w.player = Point { x: 30, y: 40 };
    assert_eq!(w.npc(id).unwrap().duty, Duty::Follow);
    assert!(wait_until(&mut w, |w| w.npc(id).unwrap().zone == w.active_zone()));
}

/// What: broken vehicle stairs keep the friend upstairs. Why: BN removes the
/// route when a connector breaks. How: break the landing and wait.
#[test]
fn broken_stairs_hold_a_friend_back() {
    let (mut w, id) = crowd();
    let data = w.parts_data().clone();
    for p in &mut w.vehicle_mut(2).parts {
        if data.part_def(p).has_flag("VEHICLE_STAIRS_DOWN") {
            p.hp = 0;
        }
    }
    w.refresh_vehicle_sight();
    assert!(!wait_until(&mut w, |w| w.npc(id).unwrap().zone == w.active_zone()));
}

/// What: a zombie on the road follows the survivor up the vehicle stairs.
/// Why: in BN a creature that climbs stairs takes these too. How: let it see
/// the survivor in the open bus, go up, and wait for it.
#[test]
fn a_zombie_follows_up_the_vehicle_stairs() {
    let mut w = bus(&[]);
    let foot = stairs(&w);
    w.player = foot;
    let beside = w.vehicle(1).unwrap();
    let beside = beside
        .parts
        .iter()
        .filter_map(|p| beside.position(p.offset))
        .find(|&p| {
            p != foot
                && p.x.abs_diff(foot.x).max(p.y.abs_diff(foot.y)) == 1
                && w.foothold(p).is_some()
        })
        .unwrap();
    w.zombies[0].position = beside;
    w.refresh_vehicle_sight();
    w.apply(Action::Wait);
    w.climb_vehicle(Vertical::Up, None, None).unwrap();
    // It cannot come while the survivor stands on the landing.
    let deck = w.vehicle(2).unwrap();
    let off = deck
        .parts
        .iter()
        .filter_map(|p| deck.position(p.offset))
        .filter(|&p| w.foothold(p).is_some())
        .max_by_key(|p| p.x.abs_diff(foot.x))
        .unwrap();
    w.player = off;
    assert!(wait_until(&mut w, |w| !w.zombies.is_empty()));
    assert!(w.deck_holds(&upstairs(), w.zombies[0].position));
    reload(&w);
}

/// What: a save with an NPC floating in open air or a follower stranded off
/// the deck on an upper floor is refused. Why: only a deck supports people
/// above the ground, and followers on another floor must ride the same
/// vehicle. How: forge the NPC's coordinates in a valid double-decker save.
#[test]
fn a_save_refuses_npc_in_air_or_stranded_off_deck() {
    let (mut w, id) = crowd();
    let refuse = |forged: Value, expected: &str| {
        let snap = serde_json::from_value(forged).unwrap();
        let mut next = valley();
        let said = format!(
            "{:#}",
            next.restore_snapshot(&snap, |_| Ok(region(&[])))
                .unwrap_err()
        );
        assert!(
            said.contains(expected),
            "expected '{expected}', got: {said}"
        );
    };

    // 1. Move the NPC off the deck onto open air on `upstairs()`.
    let air = Point { x: 4, y: 4 };
    assert!(!w.deck_holds(&upstairs(), air));
    w.npc_mut(id).position = air;
    w.npc_mut(id).duty = Duty::Guard;
    let forged = serde_json::to_value(w.snapshot().unwrap()).unwrap();
    refuse(forged, "NPC in the air");

    // 2. Give `air` a solid floor on `upstairs()`, set duty to Follow while
    // the survivor is downstairs -> not in air, but stranded off any deck!
    let (mut w, id) = crowd();
    w.edit_floor(&upstairs(), air, cell("t_pavement")).unwrap();
    w.npc_mut(id).position = air;
    w.npc_mut(id).duty = Duty::Follow;
    let forged = serde_json::to_value(w.snapshot().unwrap()).unwrap();
    refuse(forged, "stranded follower");
}
