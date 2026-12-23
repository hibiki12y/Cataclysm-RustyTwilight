//! What the doors need from inside the crate: a monster or a resident on a
//! chosen vehicle square and a trap under one.
use super::*;
use crate::{
    catalog::checkout::data as catalog,
    community::{CommunityCatalog, NpcAction},
    Action, Calendar, Cell,
    Direction::{East, North, South},
    Outcome, Survivor, TrapPlacement, Wave,
};
use serde_json::{json, Value};

const START: Point = Point { x: 10, y: 12 };
const DOOR: Point = Point { x: 10, y: 11 };
const SEAT: Point = Point { x: 10, y: 10 };

/// A door south of the driver's seat, walls all round both, and an engine.
fn cab() -> VehicleCatalog {
    let part = |id: &str, location: &str, flags: &[&str]| {
        json!({"type":"vehicle_part","id":id,"item":"steel_chunk","location":location,
            "symbol":"+","durability":100,"flags":flags})
    };
    let mount = |x: i16, y: i16, parts: &[&str]| json!({"x":x,"y":y,"parts":parts});
    let mut mounts = vec![
        mount(0, 0, &["f", "seat", "pedals"]),
        mount(0, 1, &["f", "door"]),
    ];
    for (x, y) in [(-1, 0), (1, 0), (0, -1), (-1, 1), (1, 1), (-1, -1), (1, -1)] {
        mounts.push(mount(x, y, &["f", "board"]));
    }
    let rows: Vec<Value> = vec![
        part("f", "structure", &["MOUNTABLE", "INITIAL_PART"]),
        part("seat", "center", &["SEAT", "BOARDABLE", "CONTROLS"]),
        part("door", "center", &["OBSTACLE", "OPENABLE", "BOARDABLE"]),
        part("board", "center", &["OBSTACLE"]),
        json!({"type":"vehicle_part","id":"pedals","item":"steel_chunk","location":"engine_block",
            "symbol":"+","durability":100,"flags":["ENGINE"],"power":1,"fuel_type":"muscle"}),
        json!({"type":"vehicle","id":"cab","name":"cab","parts":mounts}),
    ];
    VehicleCatalog::from_json(&json!(rows).to_string()).unwrap()
}

fn world(trap: Option<Point>) -> World<'static> {
    let data = catalog();
    let floor = Cell {
        terrain: data.terrain("t_floor").unwrap(),
        furniture: None,
    };
    let mut map = Map::from_cells(data, 24, 24, vec![floor; 24 * 24]);
    if let Some(position) = trap {
        map.initial_traps.push(TrapPlacement {
            position,
            id: "tr_nailboard",
        });
    }
    let mut w = World::new(map, START).unwrap();
    w.enable_wave(Wave::CURRENT).unwrap();
    w.set_survivor(Survivor::new(data)).unwrap();
    w
}

fn park(w: &mut World<'static>) {
    w.enable_vehicles(&cab(), Calendar::default()).unwrap();
    w.spawn_vehicle("cab", SEAT, East, 0).unwrap();
}

/// A monster put on the far side of the vehicle and then moved to `at`.
fn monster_on(w: &mut World<'static>, at: Point) {
    w.spawn_monster(Point { x: 2, y: 2 }, "mon_zombie").unwrap();
    w.zombies.last_mut().unwrap().position = at;
}

/// A monster on a door keeps it open, and one on the driver's seat stops
/// boarding and starting. Why: two would share a square, or a drive would
/// collide with its own occupant.
#[test]
fn creatures_on_a_door_or_a_seat_are_refused() {
    let mut w = world(None);
    park(&mut w);
    assert_eq!(w.apply(Action::Open(North)), Outcome::Opened);
    monster_on(&mut w, DOOR);
    assert_eq!(
        w.door_refusal(START, DOOR, false),
        Some(DoorRefusal::Occupied(DOOR))
    );
    assert_eq!(w.apply(Action::Close(North)), Outcome::Blocked);
    assert_eq!(w.vehicle_door(DOOR), Some(true));

    w.zombies.last_mut().unwrap().position = SEAT;
    let refusal = w.vehicle_action(1, crate::vehicles::VehicleAction::Board);
    assert_eq!(
        refusal.unwrap_err().to_string(),
        "someone is in the driver's seat"
    );
    assert!(w.boarded_vehicle().is_none());

    // From the seat, the engine does not start while somebody is in the door.
    w.zombies.clear();
    for _ in 0..2 {
        assert_eq!(w.apply(Action::Step(North)), Outcome::Moved);
    }
    w.vehicle_action(1, crate::vehicles::VehicleAction::Board)
        .unwrap();
    monster_on(&mut w, DOOR);
    let refusal = w.vehicle_action(1, crate::vehicles::VehicleAction::Start);
    assert_eq!(
        refusal.unwrap_err().to_string(),
        "someone is standing in the vehicle"
    );
    w.zombies.clear();
    w.vehicle_action(1, crate::vehicles::VehicleAction::Start)
        .unwrap();
}

/// No trap under a vehicle goes off beneath somebody on foot in it, and the
/// route does not go round it. Why: BN's `mapbuffer` disarms what a vehicle
/// covers for whoever is aboard.
#[test]
fn a_trap_under_a_vehicle_does_not_go_off() {
    let mut w = world(Some(DOOR));
    w.seed_combat(42);
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_ranged().unwrap();
    w.enable_senses(Calendar::default()).unwrap();
    w.enable_traps(7).unwrap();
    park(&mut w);
    assert_eq!(w.apply(Action::Open(North)), Outcome::Opened);
    let hp = w.hp();
    assert_eq!(w.apply(Action::Step(North)), Outcome::Moved);
    assert_eq!(w.player(), DOOR);
    assert!(w.in_vehicle());
    assert_eq!((w.hp(), w.trap_event().map(|e| e.outcome)), (hp, None));
    assert_eq!(w.apply(Action::Step(South)), Outcome::Moved);
}

/// A resident who follows opens the closed door, which takes a turn, walks in
/// and sits on no web. Why: BN's residents open what blocks them and are
/// aboard on a boardable square.
#[test]
fn a_follower_opens_the_door_and_keeps_the_web() {
    let mut w = world(None);
    park(&mut w);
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
    let friend = w.spawn_npc("friend", Point { x: 10, y: 14 }).unwrap();
    w.player = Point { x: 10, y: 13 };
    w.interact_npc(friend, NpcAction::Follow).unwrap();
    // Put the survivor on the seat behind the closed door.
    w.player = SEAT;
    let mut turns = Vec::new();
    for _ in 0..12 {
        assert_eq!(w.apply(Action::Wait), Outcome::Waited);
        turns.push((w.npc(friend).unwrap().position, w.vehicle_door(DOOR)));
    }
    let opened = turns
        .iter()
        .position(|t| t.1 == Some(true))
        .expect("opened");
    // Opening takes the turn: he is still outside.
    assert_ne!(turns[opened].0, DOOR);
    assert!(turns[opened..].iter().any(|t| t.0 == DOOR), "{turns:?}");
    assert!(w.npc_in_vehicle(friend));
}
