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
    cab_with(false)
}

fn cab_with(deep: bool) -> VehicleCatalog {
    let part = |id: &str, location: &str, flags: &[&str]| {
        json!({"type":"vehicle_part","id":id,"item":"steel_chunk","location":location,
            "symbol":"+","durability":100,"flags":flags})
    };
    let mount = |x: i16, y: i16, parts: &[&str]| json!({"x":x,"y":y,"parts":parts});
    let mut mounts = if deep {
        vec![
            mount(0, -1, &["f", "seat", "pedals"]),
            mount(0, 0, &["f"]),
            mount(0, 1, &["f", "door"]),
        ]
    } else {
        vec![
            mount(0, 0, &["f", "seat", "pedals"]),
            mount(0, 1, &["f", "door"]),
        ]
    };
    let ys: &[i16] = if deep { &[-2, -1, 0, 1] } else { &[-1, 0, 1] };
    for &y in ys {
        for x in [-1, 0, 1] {
            if !mounts.iter().any(|m| m["x"] == x && m["y"] == y) {
                mounts.push(mount(x, y, &["f", "board"]));
            }
        }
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

/// A cab with an aisle square between `DOOR` and the seat at `y = 9` so a
/// follower with `npc-orders` default `FollowDistance2` (2) still crosses `DOOR`.
fn park_deep(w: &mut World<'static>) {
    w.enable_vehicles(&cab_with(true), Calendar::default())
        .unwrap();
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

    // Since monsters may ride vehicles, starting with one in the door works.
    w.zombies.clear();
    for _ in 0..2 {
        assert_eq!(w.apply(Action::Step(North)), Outcome::Moved);
    }
    w.vehicle_action(1, crate::vehicles::VehicleAction::Board)
        .unwrap();
    monster_on(&mut w, DOOR);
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
    // Nothing warns of it either, so a walk does not stop before it.
    assert!(w.known_traps().any(|(p, _)| p == DOOR));
    assert!(!w.trap_on_the_way(DOOR));
    assert_eq!((w.hp(), w.trap_event().map(|e| e.outcome)), (hp, None));
    assert_eq!(w.apply(Action::Step(South)), Outcome::Moved);
}

/// A resident who follows opens the closed door, which takes a turn, walks in
/// and sits on no web. Why: BN's residents open what blocks them and are
/// aboard on a boardable square.
#[test]
fn a_follower_opens_the_door_and_keeps_the_web() {
    let mut w = world(None);
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_ranged().unwrap();
    w.enable_senses(Calendar::default()).unwrap();
    w.enable_mobility(0).unwrap();
    w.enable_environment(Calendar::default(), 9).unwrap();
    w.enable_thermoregulation().unwrap();
    w.enable_hazard_fields().unwrap();
    w.enable_web_fields().unwrap();
    park_deep(&mut w);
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
    w.enable_resident_webs().unwrap();
    // A web in the doorway, which a resident on foot elsewhere would tear.
    w.add_field(DOOR, crate::FieldKind::Web, 2).unwrap();
    let friend = w.spawn_npc("friend", Point { x: 10, y: 14 }).unwrap();
    w.player = Point { x: 10, y: 13 };
    w.interact_npc(friend, NpcAction::Follow).unwrap();
    // Put the survivor on the seat behind the aisle and closed door.
    w.player = Point { x: 10, y: 9 };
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
    assert_eq!(w.npc(friend).unwrap().webbed, 0);
}

fn people(w: &mut World<'static>) -> u32 {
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
    w.spawn_npc("friend", Point { x: 10, y: 14 }).unwrap()
}

/// A made-up vehicle of one kind of mount list at `SEAT`.
fn rig(w: &mut World<'static>, mounts: &[(i16, i16, &[&str])]) {
    let part = |id: &str, location: &str, flags: &[&str]| {
        json!({"type":"vehicle_part","id":id,"item":"steel_chunk","location":location,
            "symbol":"+","durability":100,"flags":flags})
    };
    let mounts: Vec<Value> = mounts
        .iter()
        .map(|(x, y, parts)| json!({"x":x,"y":y,"parts":parts}))
        .collect();
    let rows = json!([
        part("f", "structure", &["MOUNTABLE", "INITIAL_PART"]),
        part("seat", "center", &["SEAT", "BOARDABLE"]),
        part("door", "center", &["OBSTACLE", "OPENABLE", "BOARDABLE"]),
        part("curtain", "on_roof", &["OPENABLE", "CURTAIN"]),
        part("drum", "", &["OBSTACLE"]),
        part("board", "center", &["OBSTACLE"]),
        part("roof", "roof", &["ROOF"]),
        part("bin", "on_cargo", &["CARGO"]),
        {"type":"vehicle","id":"rig","name":"rig","parts":mounts}
    ]);
    let data = VehicleCatalog::from_json(&rows.to_string()).unwrap();
    w.enable_vehicles(&data, Calendar::default()).unwrap();
    w.spawn_vehicle("rig", SEAT, East, 0).unwrap();
}

/// A curtain can still move when the displayed door already matches the
/// requested state. Exercise both directions on the same working mount.
#[test]
fn vehicle_door_prompt_checks_every_part_of_the_mount() {
    let mut w = world(None);
    rig(
        &mut w,
        &[(0, 0, &["f", "seat"]), (0, 1, &["f", "door", "curtain"])],
    );
    let part = |name: &str| {
        w.vehicle(1)
            .unwrap()
            .parts
            .iter()
            .position(|p| p.part == name)
            .unwrap()
    };
    let (door, curtain) = (part("door"), part("curtain"));
    assert_eq!(w.apply(Action::Open(North)), Outcome::Opened);
    assert_eq!(w.apply(Action::Close(North)), Outcome::Closed);
    assert_eq!(w.vehicle_door(DOOR), Some(false));
    assert!(w.vehicle(1).unwrap().parts[curtain].systems.is_open());
    assert!(w.can_operate_door(DOOR, false));
    assert_eq!(w.apply(Action::Close(North)), Outcome::Closed);
    assert!(!w.vehicle(1).unwrap().parts[curtain].systems.is_open());
    assert!(!w.can_operate_door(DOOR, false));

    w.vehicle_mut(1).parts[door].systems.set_open(true);
    w.refresh_vehicle_sight();
    assert_eq!(w.vehicle_door(DOOR), Some(true));
    assert!(w.can_operate_door(DOOR, true));
    assert_eq!(w.apply(Action::Open(North)), Outcome::Opened);
    assert!(w.vehicle(1).unwrap().parts[curtain].systems.is_open());
    assert!(!w.can_operate_door(DOOR, true));
}

/// A vehicle curtain can require an opening step on a passable tile. Plan
/// the same two actions with an overmap leg and with a local walking route.
#[test]
fn overmap_walk_opens_a_vehicle_curtain_before_stepping_onto_the_mount() {
    let (data, maps) = crate::catalog::checkout::checkout();
    let (mut w, _) = World::new_scenario(
        data,
        maps,
        crate::overmap::ScenarioStart {
            seed: 42,
            location: data
                .character_catalog()
                .unwrap()
                .start_location("sloc_shelter")
                .unwrap(),
            bordered: false,
            map_extra: None,
            survivor: Survivor::new(data),
            wave: Wave::CURRENT,
        },
    )
    .unwrap();
    let floor = Cell {
        terrain: data.terrain("t_floor_olight").unwrap(),
        furniture: None,
    };
    for at in [START, DOOR, SEAT] {
        w.map.rebuild_tile(at, floor);
    }
    w.player = START;
    rig(&mut w, &[(0, 0, &["f", "seat"]), (0, 1, &["f", "curtain"])]);
    w.enable_senses(Calendar::default()).unwrap();
    let at = [DOOR.x as i16, DOOR.y as i16];
    assert!(w.can_see(DOOR));
    assert!(w.foothold(DOOR).is_some());
    assert!(w.can_open_on_step(DOOR));
    assert!(!w.can_enter_on_step(DOOR));
    assert_eq!(w.walking_route(DOOR).unwrap().squares, [START, DOOR]);
    assert_eq!(
        w.scenario_approach(maps, at).unwrap(),
        [(North, at), (North, at)]
    );
    assert_eq!(w.apply(Action::Step(North)), Outcome::Opened);
    assert_eq!(w.player(), START);
    assert!(!w.can_open_on_step(DOOR));
    assert!(w.can_enter_on_step(DOOR));
    assert_eq!(w.scenario_approach(maps, at).unwrap(), [(North, at)]);
    assert_eq!(w.apply(Action::Step(North)), Outcome::Moved);
    assert_eq!(w.player(), DOOR);
}

/// The doors of a rolling vehicle open and close. Why: BN's door keys ask for
/// no speed.
#[test]
fn a_rolling_vehicle_still_works_its_doors() {
    let mut w = world(None);
    park(&mut w);
    w.vehicle_mut(1).speed = 10;
    assert_eq!(w.door_refusal(START, DOOR, true), None);
    assert_eq!(w.apply(Action::Open(North)), Outcome::Opened);
    assert_eq!(w.apply(Action::Close(North)), Outcome::Closed);
}

/// A broken door excuses a blocked mount only if it could have let somebody
/// in. Why: a drum installed after it blocks whether it is open or not.
#[test]
fn only_a_door_that_could_open_the_mount_is_an_excuse() {
    for (parts, excuse) in [
        (["f", "drum", "door"], true),
        (["f", "door", "drum"], false),
    ] {
        let mut w = world(None);
        rig(&mut w, &[(0, 0, &parts)]);
        let mut v = w.vehicle(1).unwrap().clone();
        let door = v.parts.iter().position(|p| p.part == "door").unwrap();
        v.parts[door].hp = 0;
        assert_eq!(
            v.left_behind_a_door(w.parts_data(), [0, 0]),
            excuse,
            "{parts:?}"
        );
    }
}

/// A broken part installed last takes the cover away, and a covered mount
/// without a boardable part keeps the weather off but is no cabin. Why: BN
/// asks the last part of the square, and its weather asks only for cover.
#[test]
fn cover_follows_the_last_part_and_needs_nothing_to_board() {
    let board: &[&str] = &["f", "board"];
    for middle in [["f", "seat", "roof", "bin"], ["f", "bin", "roof", "bin"]] {
        let mut w = world(None);
        rig(
            &mut w,
            &[
                (0, 0, &middle),
                (1, 0, board),
                (-1, 0, board),
                (0, 1, board),
                (0, -1, board),
            ],
        );
        w.player = SEAT;
        let seat = middle[1] == "seat";
        assert_eq!(w.inside_vehicle(), seat);
        assert!(w.under_vehicle_cover());
        let last = w
            .vehicle(1)
            .unwrap()
            .parts
            .iter()
            .rposition(|p| p.offset == [0, 0])
            .unwrap();
        w.vehicle_mut(1).parts[last].hp = 0;
        w.refresh_vehicle_sight();
        assert!(!w.under_vehicle_cover());
        assert!(!w.inside_vehicle());
    }
}

/// A save with a monster in the door of a vehicle whose engine runs is
/// accepted once monsters may ride vehicles; sharing the driver's seat stays refused.
#[test]
fn a_monster_on_a_running_vehicle_is_refused() {
    let mut w = world(None);
    park(&mut w);
    assert_eq!(w.apply(Action::Open(North)), Outcome::Opened);
    for _ in 0..2 {
        assert_eq!(w.apply(Action::Step(North)), Outcome::Moved);
    }
    w.vehicle_action(1, crate::vehicles::VehicleAction::Board)
        .unwrap();
    w.vehicle_action(1, crate::vehicles::VehicleAction::Start)
        .unwrap();
    monster_on(&mut w, DOOR);
    let mut fresh = world(None);
    park(&mut fresh);
    monster_on(&mut fresh, DOOR);
    fresh
        .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();

    w.zombies.last_mut().unwrap().position = SEAT;
    let mut fresh_seat = world(None);
    park(&mut fresh_seat);
    monster_on(&mut fresh_seat, SEAT);
    assert!(fresh_seat
        .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .is_err());
}

/// Without the doors a follower gets the nearest seat also where a monster
/// sits, and with them he does not. Why: released campaigns replay unchanged.
#[test]
fn an_old_campaign_keeps_the_seat_order() {
    for (new, seated) in [(false, true), (true, false)] {
        let mut w = world(None);
        if !new {
            w = World::new(w.map.clone(), START).unwrap();
            w.set_survivor(Survivor::new(catalog())).unwrap();
        }
        rig(&mut w, &[(0, 0, &["f", "seat"])]);
        let friend = people(&mut w);
        w.npc_mut(friend).duty = crate::community::Duty::Follow;
        w.npc_mut(friend).position = DOOR;
        monster_on(&mut w, SEAT);
        let v = w.vehicle(1).unwrap().clone();
        let data = w.parts_data().clone();
        w.board_followers(&v, &data);
        assert_eq!(w.is_vehicle_passenger(friend), seated, "{new}");
    }
}

/// A forager sees no food through a slanted wall, and a hostile resident
/// behind one walks round instead of standing still. Why: BN reaches nothing
/// through it.
#[test]
fn a_slanted_wall_keeps_food_and_blows_apart() {
    let mut w = world(None);
    let board: &[&str] = &["f", "board"];
    rig(
        &mut w,
        &[(0, 0, board), (1, 0, board), (1, 1, &["f", "seat"])],
    );
    w.vehicle_mut(1).facing = crate::Direction::SouthEast;
    w.refresh_vehicle_sight();
    let (near, far) = (Point { x: 10, y: 11 }, Point { x: 11, y: 10 });
    assert!(w.vehicle_wall(near, far));
    let friend = people(&mut w);
    w.npc_mut(friend).position = near;
    let base = Point { x: 2, y: 2 };
    let food = |at| std::collections::BTreeMap::from([(at, 7)]);
    let found = w.forage_step(near, base, &food(far));
    assert_ne!(found, Some((near, Some(7))));
    let open = Point { x: 9, y: 10 };
    assert_eq!(
        w.forage_step(near, base, &food(open)),
        Some((near, Some(7)))
    );
    w.player = far;
    w.npc_mut(friend).hostile = true;
    for _ in 0..8 {
        w.apply(Action::Wait);
    }
    assert_ne!(w.npc(friend).unwrap().position, near);
}

/// Nobody on foot steps into a vehicle whose engine runs, neither the survivor
/// nor a resident who follows him. Why: CRT opens walking into a running
/// vehicle in a later package. How: the engine is switched on with nobody
/// aboard, so that only the engine differs from a parked one.
#[test]
fn a_running_vehicle_is_not_stepped_into() {
    for engine_on in [false, true] {
        let mut w = world(None);
        park(&mut w);
        assert_eq!(w.apply(Action::Open(North)), Outcome::Opened);
        w.vehicle_mut(1).engine_on = engine_on;
        let step = w.apply(Action::Step(North));
        assert_eq!(step == Outcome::Blocked, engine_on, "{step:?}");

        let mut w = world(None);
        park_deep(&mut w);
        w.enable_mobility(0).unwrap();
        let friend = people(&mut w);
        assert_eq!(w.apply(Action::Open(North)), Outcome::Opened);
        w.player = Point { x: 10, y: 13 };
        w.interact_npc(friend, NpcAction::Follow).unwrap();
        w.player = Point { x: 10, y: 9 };
        w.vehicle_mut(1).engine_on = engine_on;
        let mut entered = false;
        for _ in 0..12 {
            assert_eq!(w.apply(Action::Wait), Outcome::Waited);
            entered |= w.npc(friend).unwrap().position == DOOR;
        }
        assert_eq!(w.vehicle(1).unwrap().engine_on, engine_on);
        assert_eq!(entered, !engine_on);
    }
}

/// A resident in a doorway keeps the door open, and the refused key costs
/// nothing. Why: BN's `can_close` counts every creature. How: the resident is
/// put on an open door beside the survivor.
#[test]
fn a_resident_keeps_a_door_open() {
    let mut w = world(None);
    park(&mut w);
    let friend = people(&mut w);
    assert_eq!(w.apply(Action::Open(North)), Outcome::Opened);
    w.npc_mut(friend).position = DOOR;
    assert_eq!(
        w.door_refusal(START, DOOR, false),
        Some(DoorRefusal::Occupied(DOOR))
    );
    let before = w.elapsed_moves();
    assert_eq!(w.apply(Action::Close(North)), Outcome::Blocked);
    assert_eq!(w.elapsed_moves(), before);
    assert_eq!(w.vehicle_door(DOOR), Some(true));
}

/// What: `VehicleSight` refreshes immediately when `lock_vehicles` breaks a
/// `SECURITY` + `OBSTACLE` + `OPAQUE` part and when `init_door_fittings` opens
/// a door. Why: stale `VehTile` masks previously hid broken/opened parts from
/// `foothold`, `vehicle_obstacle`, and `vehicle_opaque`.
#[test]
fn sight_refreshes_after_door_fittings_and_lock_vehicles() {
    let mut w = world(None);
    park(&mut w);
    let data = w.fleet.as_ref().unwrap().data.clone();
    let mut opened = false;
    for seed in 0..64u64 {
        let mut rolls = crate::random::Random(seed);
        let mut trial = w.clone();
        trial
            .vehicle_mut(1)
            .init_door_fittings(&data, false, &mut rolls);
        if trial.vehicle_door(DOOR) == Some(true) {
            trial.refresh_vehicle_sight();
            assert!(!trial.vehicle_obstacle(DOOR));
            assert!(trial.foothold(DOOR).is_some());
            opened = true;
            break;
        }
    }
    assert!(opened, "expected at least one seed to open a vehicle door");

    let sec_vdata = VehicleCatalog::from_json(
        &json!([
            {"type":"vehicle_part","id":"frame","item":"steel_chunk","location":"structure",
                "symbol":"#","durability":100,"flags":[]},
            {"type":"vehicle_part","id":"sec_wall","item":"steel_chunk","location":"armor",
                "symbol":"X","durability":100,"flags":["SECURITY","OBSTACLE","OPAQUE"]},
            {"type":"vehicle","id":"box","name":"box","parts":[
                {"x":0,"y":0,"parts":["frame","sec_wall"]}
            ]}
        ])
        .to_string(),
    )
    .unwrap();
    let spec: crate::MapSpec = serde_json::from_value(json!({
        "rows": vec![".".repeat(12); 12],
        "fill_ter": "t_pavement",
    }))
    .unwrap();
    let mut alarm_w = World::new(spec.build(catalog()).unwrap(), Point { x: 2, y: 2 }).unwrap();
    alarm_w.enable_wave(Wave::CURRENT).unwrap();
    alarm_w.set_survivor(Survivor::new(catalog())).unwrap();
    alarm_w
        .enable_vehicles(&sec_vdata, Calendar::default())
        .unwrap();
    let at = Point { x: 6, y: 6 };
    let v_id = alarm_w.spawn_vehicle("box", at, East, 0).unwrap();
    assert!(alarm_w.vehicle_obstacle(at));
    assert!(alarm_w.vehicle_opaque(at));
    assert_eq!(alarm_w.foothold(at), None);
    let mut broke = false;
    for seed in 0..64u64 {
        let mut trial = alarm_w.clone();
        trial.lock_vehicles(&[(v_id, -1)], seed);
        if trial.vehicle(v_id).unwrap().parts.iter().any(|p| p.hp == 0) {
            assert!(!trial.vehicle_obstacle(at));
            assert!(!trial.vehicle_opaque(at));
            assert_eq!(trial.foothold(at), Some(8));
            broke = true;
            break;
        }
    }
    assert!(broke, "expected lock_vehicles to break SECURITY part");
}

/// What: unobstructed mounts of a floating boat over `DEEP_WATER` are
/// walkable (so players can reach the helm and traverse deck 0), while a
/// sunk boat, a land vehicle, or a pre-`VEH_BOAT_DECK_WALK` save stays
/// unwalkable.
/// Why: `decks.rs` `vehicle_ground` only checked `super::road`, which rejects
/// `DEEP_WATER` and silently blocked walking to `pirate_ship`'s helm after
/// `#285` moved boats onto `t_water_dp`.
/// How: spawn `pirate_ship` facing south on a `24x24` `t_water_dp` map and
/// verify `foothold` / `walk_cost` into `(12, 11)` and `(12, 12)` (`sail_large`)
/// return `Some(_)`; also confirm pre-`VEH_BOAT_DECK_WALK` (`0.236.0`), a sunk
/// `pirate_ship` (`boat_board` HP = 0), and a non-floating `bicycle` on
/// `t_water_dp` return `None`.
#[test]
fn floating_boat_deck_is_walkable_over_deep_water() {
    let data = catalog();
    let vdata = data.vehicle_catalog().unwrap();
    let make_water = |wave| {
        let cell = crate::Cell {
            terrain: data.terrain("t_water_dp").unwrap(),
            furniture: None,
        };
        let map = crate::Map::from_cells(data, 24, 24, vec![cell; 24 * 24]);
        let mut w = World::new(map, Point { x: 2, y: 2 }).unwrap();
        w.enable_wave(wave).unwrap();
        w.set_survivor(Survivor::new(data)).unwrap();
        w.enable_vehicles(vdata, Calendar::default()).unwrap();
        w
    };
    let mut w = make_water(Wave::CURRENT);
    w.spawn_vehicle(
        "pirate_ship",
        Point { x: 12, y: 12 },
        crate::Direction::South,
        100,
    )
    .unwrap();
    assert_eq!(w.foothold(Point { x: 12, y: 11 }), Some(2));
    assert!(w.foothold(Point { x: 12, y: 12 }).is_some());
    assert!(w
        .walk_cost(Point { x: 13, y: 11 }, Point { x: 12, y: 11 })
        .is_some());
    assert!(w
        .walk_cost(Point { x: 12, y: 11 }, Point { x: 12, y: 12 })
        .is_some());

    // Pre-VEH_BOAT_DECK_WALK wave keeps road-only behavior.
    let mut old = make_water(Wave::CURRENT);
    old.spawn_vehicle(
        "pirate_ship",
        Point { x: 12, y: 12 },
        crate::Direction::South,
        100,
    )
    .unwrap();
    old.wave = Some(Wave::of_release("0.236.0").unwrap());
    assert_eq!(old.foothold(Point { x: 12, y: 11 }), None);

    // Sunk boat (no working FLOATS parts) on deep water stays unwalkable.
    let mut sunk = make_water(Wave::CURRENT);
    sunk.spawn_vehicle(
        "pirate_ship",
        Point { x: 12, y: 12 },
        crate::Direction::South,
        100,
    )
    .unwrap();
    for p in &mut sunk.vehicle_mut(1).parts {
        if p.part == "boat_board" {
            p.hp = 0;
        }
    }
    sunk.refresh_vehicle_sight();
    assert_eq!(sunk.foothold(Point { x: 12, y: 11 }), None);

    // Non-floating land vehicle resting on deep water stays unwalkable.
    let mut cells = vec![
        crate::Cell {
            terrain: data.terrain("t_water_dp").unwrap(),
            furniture: None,
        };
        24 * 24
    ];
    for x in 2..=6 {
        cells[12 * 24 + x].terrain = data.terrain("t_pavement").unwrap();
    }
    let mut bike = World::new(
        crate::Map::from_cells(data, 24, 24, cells),
        Point { x: 2, y: 2 },
    )
    .unwrap();
    bike.enable_wave(Wave::CURRENT).unwrap();
    bike.set_survivor(Survivor::new(data)).unwrap();
    bike.enable_vehicles(vdata, Calendar::default()).unwrap();
    bike.spawn_vehicle(
        "bicycle",
        Point { x: 4, y: 12 },
        crate::Direction::East,
        100,
    )
    .unwrap();
    assert!(bike.foothold(Point { x: 4, y: 12 }).is_some());
    bike.vehicle_mut(1).origin = Point { x: 12, y: 12 };
    bike.refresh_vehicle_sight();
    assert_eq!(bike.foothold(Point { x: 12, y: 12 }), None);
}

/// Standing or walking on a floating, boardable boat deck over deep water must
/// not trigger swimming speed, drowning oxygen loss, or water extinguishing
/// (`#377`). Pre-gate waves, sunk hulls, and non-floating vehicles stay wet.
#[test]
fn floating_boat_deck_is_dry_and_walk_speed_over_deep_water() {
    let data = catalog();
    let vdata = data.vehicle_catalog().unwrap();
    let make_water = |wave| {
        let cell = crate::Cell {
            terrain: data.terrain("t_water_dp").unwrap(),
            furniture: None,
        };
        let map = crate::Map::from_cells(data, 24, 24, vec![cell; 24 * 24]);
        let mut w = World::new(map, Point { x: 2, y: 2 }).unwrap();
        w.enable_wave(wave).unwrap();
        w.set_survivor(Survivor::new(data)).unwrap();
        w.enable_mobility(1).unwrap();
        w.enable_vehicles(vdata, Calendar::default()).unwrap();
        w
    };
    let mut w = make_water(Wave::CURRENT);
    w.spawn_vehicle(
        "pirate_ship",
        Point { x: 12, y: 12 },
        crate::Direction::South,
        100,
    )
    .unwrap();
    w.player = Point { x: 11, y: 12 };
    // Player stands on [0, 1] (wooden_aisle_vertical + boat_board) over t_water_dp.
    assert!(w.on_floating_deck(Point { x: 11, y: 12 }));
    assert!(!w.deep(Point { x: 11, y: 12 }));
    assert!(!w.swimming());
    w.enter_water();
    assert_eq!(w.oxygen(), None);
    let walk = w.step_moves(Point { x: 12, y: 12 }, 100, false);
    assert!(walk < w.swim_cost().unwrap(), "walk={walk} vs swim");
    assert!(!w.extinguish_in_water().unwrap());

    // Pre-VEH_BOAT_DECK_DRY save wave preserves old terrain-only behavior.
    let mut old = make_water(Wave::CURRENT);
    old.spawn_vehicle(
        "pirate_ship",
        Point { x: 12, y: 12 },
        crate::Direction::South,
        100,
    )
    .unwrap();
    old.player = Point { x: 11, y: 12 };
    old.wave = Some(Wave::of_release("0.239.0").unwrap());
    assert!(!old.on_floating_deck(Point { x: 11, y: 12 }));
    assert!(old.deep(Point { x: 11, y: 12 }));

    // Sunk boat (no working FLOATS parts) on deep water still swims/drowns.
    let mut sunk = make_water(Wave::CURRENT);
    sunk.spawn_vehicle(
        "pirate_ship",
        Point { x: 12, y: 12 },
        crate::Direction::South,
        100,
    )
    .unwrap();
    sunk.player = Point { x: 11, y: 12 };
    for p in &mut sunk.vehicle_mut(1).parts {
        if p.part == "boat_board" {
            p.hp = 0;
        }
    }
    sunk.refresh_vehicle_sight();
    assert!(!sunk.on_floating_deck(Point { x: 11, y: 12 }));
    assert!(sunk.deep(Point { x: 11, y: 12 }));
    assert!(sunk.swimming());

    // Open water next to the boat still swims normally.
    assert!(!w.on_floating_deck(Point { x: 2, y: 2 }));
    assert!(w.deep(Point { x: 2, y: 2 }));

    // Non-floating land vehicle resting on deep water still swims/drowns.
    let mut cells = vec![
        crate::Cell {
            terrain: data.terrain("t_water_dp").unwrap(),
            furniture: None,
        };
        24 * 24
    ];
    for x in 2..=6 {
        cells[12 * 24 + x].terrain = data.terrain("t_pavement").unwrap();
    }
    let mut bike = World::new(
        crate::Map::from_cells(data, 24, 24, cells),
        Point { x: 2, y: 2 },
    )
    .unwrap();
    bike.enable_wave(Wave::CURRENT).unwrap();
    bike.set_survivor(Survivor::new(data)).unwrap();
    bike.enable_mobility(1).unwrap();
    bike.enable_vehicles(vdata, Calendar::default()).unwrap();
    bike.spawn_vehicle(
        "bicycle",
        Point { x: 4, y: 12 },
        crate::Direction::East,
        100,
    )
    .unwrap();
    bike.vehicle_mut(1).origin = Point { x: 12, y: 12 };
    bike.refresh_vehicle_sight();
    assert!(!bike.on_floating_deck(Point { x: 12, y: 12 }));
    assert!(bike.deep(Point { x: 12, y: 12 }));
}
