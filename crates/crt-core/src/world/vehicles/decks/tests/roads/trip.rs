//! Who is where in the double-decker bus: at a border, at the stairs, and
//! under the eyes of the survivor.
use super::*;
use crate::{overmap::Frontier, vehicles::VehicleWork};
use std::collections::BTreeMap;

const NEXT: RegionCoord = RegionCoord::new(2, 0);

/// What: a friend and a zombie upstairs cross a road border with the bus.
/// Why: the upper floor of the new region does not exist when the bus arrives,
/// and a rider without a floor would be lost. How: visit the next region, put
/// both upstairs, drive over the border, and compare the mounts under them.
#[test]
fn a_border_keeps_everybody_upstairs() {
    let (mut w, id) = crowd();
    w.player = Point { x: 30, y: 50 };
    w.enter_zone(&NEXT.zone_id(), Some(region(&[]))).unwrap();
    w.enter_zone(&REGION.zone_id(), None).unwrap();
    let mounts = |w: &World<'_>| {
        let deck = w.vehicle(2).unwrap();
        let zombie = &w.monsters_in(&deck.zone)[0];
        let friend = w.npc(id).unwrap();
        assert_eq!(friend.zone, deck.zone);
        [friend.position, zombie.position].map(|at| deck.mount_at(at).unwrap())
    };
    let before = mounts(&w);
    start(&mut w);
    let side = |x| Some(Point { x, y: START.y });
    let action = VehicleAction::Drive {
        steer: 0,
        throttle: 1,
    };
    let crossed = (0..40).any(|_| {
        let report = Frontier::new(42).drive_with_gates(&mut w, &checkout().1, action, |_| {
            Some([None, side(SIDE - 1), None, side(0)])
        });
        report.unwrap().edge.is_some()
    });
    assert!(crossed);
    assert_eq!(w.active_zone(), NEXT.zone_id());
    assert_joined(&w);
    assert_eq!(mounts(&w), before);
}

/// What: a friend and a zombie upstairs go up a ramp with the bus and down
/// again. Why: on the ramp each deck takes the floor that the next one leaves,
/// and nobody visited the floor above that. How: put a ramp under the bus and
/// a road over it, drive up and back, and compare the mounts under them.
#[test]
fn a_ramp_lifts_every_deck_by_one_floor() {
    let (mut w, id) = crowd();
    let top = START.x + 8;
    for (x, y) in (0..SIDE).flat_map(|x| (20..40).map(move |y| (x, y))) {
        let road = if x < top {
            "t_ramp_down_low"
        } else {
            "t_pavement"
        };
        w.edit_floor(&upstairs(), Point { x, y }, cell(road))
            .unwrap();
        if x == top {
            w.edit_floor(&REGION.zone_id(), Point { x, y }, cell("t_ramp_up_high"))
                .unwrap();
        }
    }
    let mounts = |w: &World<'_>| {
        let deck = w.vehicle(2).unwrap();
        let friend = w.npc(id).unwrap();
        assert_eq!(friend.zone, deck.zone);
        let zombies = w.monsters_in(&deck.zone).iter();
        let zombie = zombies.filter_map(|m| deck.mount_at(m.position)).next();
        [deck.mount_at(friend.position), zombie]
    };
    let before = mounts(&w);
    assert!(before.iter().all(Option::is_some));
    start(&mut w);
    let high = LevelCoord {
        region: REGION,
        z: 2,
    };
    for (throttle, floors) in [
        (1, [upstairs(), high.zone_id()]),
        (-1, [REGION.zone_id(), upstairs()]),
    ] {
        assert!((0..40).any(|_| {
            drive(&mut w, 0, throttle);
            w.active_zone() == floors[0]
        }));
        assert_eq!([1, 2].map(|v| w.vehicle(v).unwrap().zone.clone()), floors);
        assert_joined(&w);
        assert_eq!(mounts(&w), before);
    }
}

/// What: the holds upstairs have the temperature of the air, also when nobody
/// was up there. Why: that floor has no map, which the vehicle window and the
/// spoiling of food asked for. How: list the holds of a new bus and wait.
#[test]
fn the_holds_upstairs_are_as_cold_as_the_air() {
    let mut w = fresh(true);
    w.enter_zone(&REGION.zone_id(), Some(region(&[]))).unwrap();
    w.spawn_vehicle("bus_double_decker", START, Direction::East, 100)
        .unwrap();
    assert!(w.zone_map(&upstairs()).is_none());
    let air = w.weather().unwrap().temperature_c;
    let holds = w.cargo_holds(2);
    assert!(!holds.is_empty());
    assert!(holds
        .iter()
        .all(|h| h.temperature.temperature_c == air.round() as i16));
    w.apply(Action::Wait);
}

/// What: a friend on the landing steps aside, and somebody who does not
/// follow the survivor blocks the stairs. Why: BN lets a friendly NPC make
/// room. How: put somebody on the landing, first as a stranger and then as
/// one of the followers, and climb.
#[test]
fn a_friend_makes_room_on_the_landing() {
    let (mut w, id) = crowd();
    let landing = stairs(&w);
    w.player = landing;
    w.npc_mut(id).position = landing;
    assert_eq!(
        w.vehicle_stairs(Vertical::Up),
        Some(Err(StairBlock::Occupied))
    );
    w.npc_mut(id).faction = "your_followers".into();
    assert_eq!(w.ally_at_landing(Vertical::Up), Some(id));
    w.climb_vehicle(Vertical::Up, None, None).unwrap();
    assert_eq!(w.player, landing);
    let friend = w.npc(id).unwrap();
    assert_eq!(friend.zone, upstairs());
    assert_ne!(friend.position, landing);
    assert!(w.deck_holds(&upstairs(), friend.position));
}

/// What: the floor of the upper deck hides the deck below, and the street
/// beside the bus can be seen from above. Why: BN blocks sight and shots with
/// an unbroken floor part. How: list what the survivor sees on lower floors,
/// break the floor beside them, and look for that square.
#[test]
fn a_deck_floor_hides_what_is_below() {
    let mut w = bus(&[]);
    go_up(&mut w);
    let deck = w.vehicle(2).unwrap();
    let beside = w.deck_square_beside(deck, w.player).unwrap();
    let mount = deck.mount_at(beside).unwrap();
    let seen = w.openings();
    assert!(!seen.is_empty(), "nothing is seen beside the bus");
    assert!(!seen.iter().any(|o| w.deck_floor_at(&upstairs(), o.at)));
    let data = w.parts_data().clone();
    for p in &mut w.vehicle_mut(2).parts {
        if p.offset == mount && data.part_def(p).has_flag("BOARDABLE") {
            p.hp = 0;
        }
    }
    w.refresh_vehicle_sight();
    assert!(w.openings().iter().any(|o| o.at == beside));
}

/// What: every state of a trip opens again as it was: up and down, a seat
/// taken out and built in, a thing on the deck, the drive, broken parts and a
/// border. Why: each check of a save must hold for all that the game can do.
/// How: play the trip with a friend and reload after every action.
#[test]
fn a_whole_trip_opens_again_after_every_action() {
    let mut w = bus(&[]);
    w.player = Point { x: 30, y: 50 };
    w.enter_zone(&NEXT.zone_id(), Some(region(&[]))).unwrap();
    w.enter_zone(&REGION.zone_id(), None).unwrap();
    let id = w
        .spawn_npc("refugee_UyenTran", Point { x: 30, y: 45 })
        .unwrap();
    w.npc_mut(id).duty = Duty::Follow;
    w.player = stairs(&w);
    w.refresh_vehicle_sight();
    let mut w = Trip(reload(&w));
    w.act(|w| w.climb_vehicle(Vertical::Up, None, None));

    // Work upstairs: stand on the aisle beside the seat so the toolbox stays
    // on the deck floor when the seat is removed, then reinstall it.
    let data = &checkout().0;
    let recipes = data.recipe_catalog().unwrap();
    let skills = BTreeMap::from([("mechanics".to_owned(), 10)]);
    let deck = w.0.vehicle(2).unwrap();
    let (index, offset, left) = deck
        .parts
        .iter()
        .enumerate()
        .find_map(|(i, p)| {
            (p.part == "seat").then(|| {
                let at = deck.position(p.offset).unwrap();
                let beside = Direction::ALL.into_iter().find_map(|d| {
                    let q = at.neighbor(d)?;
                    let m = deck.mount_at(q)?;
                    deck.parts
                        .iter()
                        .any(|r| r.offset == m && r.part.starts_with("aisle"))
                        .then_some(q)
                })?;
                Some((i, p.offset, beside))
            })?
        })
        .unwrap();
    w.step_to(left);
    let [toolbox, rock] = ["toolbox", "rock"].map(|id| data.item_kind(id).unwrap());
    w.act(|w| w.insert_items(toolbox, 1, Some(left)));
    w.act(|w| w.vehicle_work(2, VehicleWork::Remove(index), recipes, &skills));
    let part = "seat".to_owned();
    w.act(|w| w.vehicle_work(2, VehicleWork::Install { part, offset }, recipes, &skills));
    w.act(|w| w.insert_items(rock, 1, Some(left)));
    let foot = stairs(&w.0);
    w.step_to(foot);
    w.act(|w| w.climb_vehicle(Vertical::Down, None, None));

    // The drive, with a look upstairs under way.
    let wheel = |w: &World<'_>| w.vehicle(1).unwrap().seat(w.parts_data()).unwrap();
    let seat_at = wheel(&w.0);
    w.step_to(seat_at);
    for action in [VehicleAction::Board, VehicleAction::Start] {
        w.act(|w| w.vehicle_action(1, action));
    }
    let ahead = VehicleAction::Drive {
        steer: 0,
        throttle: 1,
    };
    for _ in 0..3 {
        w.act(|w| w.vehicle_action(1, ahead));
    }
    w.act(|w| w.vehicle_action(1, VehicleAction::Release));
    let foot = stairs(&w.0);
    w.step_to(foot);
    w.act(|w| w.climb_vehicle(Vertical::Up, None, None));
    w.wait();
    w.act(|w| w.climb_vehicle(Vertical::Down, None, None));
    while w.0.vehicle(1).unwrap().speed != 0 {
        w.wait();
    }

    // A part breaks on each deck, a seat with it.
    for (deck, part) in [(1, "seat"), (2, "seat"), (2, "frame_horizontal")] {
        let parts = &w.0.vehicle(deck).unwrap().parts;
        let i = parts.iter().rposition(|p| p.part == part).unwrap();
        w.act(|w| w.damage_vehicle_part(deck, i, crate::DamageType::Bash, 9999));
    }
    if w.0.boarded_vehicle().is_some() && !w.0.passenger_only() {
        if w.0.vehicle(1).unwrap().engine_on {
            w.act(|w| w.vehicle_action(1, VehicleAction::Stop));
        }
        w.act(|w| w.vehicle_action(1, VehicleAction::Exit));
    }
    let seat_at = wheel(&w.0);
    w.step_to(seat_at);
    w.act(|w| w.vehicle_action(1, VehicleAction::Board));
    if !w.0.vehicle(1).unwrap().engine_on {
        w.act(|w| w.vehicle_action(1, VehicleAction::Start));
    }

    // Over the border, and back upstairs.
    let side = |x| Some(Point { x, y: START.y });
    let mut crossed = false;
    for _ in 0..40 {
        let gates = |_: &_| Some([None, side(SIDE - 1), None, side(0)]);
        let report =
            w.act(|w| Frontier::new(42).drive_with_gates(w, &checkout().1, ahead, |z| gates(&z)));
        crossed |= report.edge.is_some();
        if crossed {
            break;
        }
    }
    assert!(crossed);
    assert_eq!(w.0.active_zone(), NEXT.zone_id());
    assert_joined(&w.0);
    let ground = REGION.zone_id();
    let mut lies = |zone: &str| w.0.swap_floor(zone, |w| w.items_at(left).len());
    assert_eq!((lies(&upstairs()), lies(&ground)), (Some(0), Some(2)));
}

/// A game that is saved and opened after every action.
struct Trip(World<'static>);

impl Trip {
    fn step_to(&mut self, at: Point) {
        self.0.player = at;
        self.0.refresh_vehicle_sight();
        self.0.observe();
    }

    fn act<T>(&mut self, act: impl FnOnce(&mut World<'static>) -> anyhow::Result<T>) -> T {
        let result = act(&mut self.0).unwrap();
        self.0 = reload(&self.0);
        result
    }

    fn wait(&mut self) {
        self.act(|w| {
            w.apply(Action::Wait);
            Ok(())
        });
    }
}
