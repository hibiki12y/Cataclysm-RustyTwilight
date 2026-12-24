//! On board without the wheel: walking from mount to mount, taking and
//! letting go of the controls, and a vehicle that rolls on without a driver.
use crt_core::{
    community::{CommunityCatalog, NpcAction},
    vehicles::{SeatRefusal, VehicleAction, VehicleAction::*, VehicleCatalog},
    Action, Calendar, Catalog,
    Direction::{self, East, North, South, West},
    MapSpec, Outcome, Point, Wave, World,
};
use serde_json::{json, Value};
use std::sync::OnceLock;

/// What stands behind and beside the driver.
#[derive(Clone, Copy)]
enum Layout {
    /// A stool at the back, a free mount beside the bench.
    Plain,
    /// A second bench with controls at the back.
    BackControls,
    /// A stool beside the bench.
    SideSeat,
}

/// A made-up van. Its wheels name no rolling resistance, so each counts 1.0
/// and the four of them give BN's factor 4 * 1.25 / 5 = 1.0.
fn cars(layout: Layout) -> Value {
    let mount = |x: i16, y: i16, parts: &[&str]| json!({"x":x,"y":y,"parts":parts});
    let (back, side): (&[&str], &[&str]) = match layout {
        Layout::Plain => (&["frame", "stool"], &["frame"]),
        Layout::BackControls => (&["frame", "bench"], &["frame"]),
        Layout::SideSeat => (&["frame", "floor"], &["frame", "stool"]),
    };
    json!([
        {"type":"vehicle_part","id":"frame","item":"plate","location":"structure","symbol":"+",
            "durability":100,"flags":["MOUNTABLE","INITIAL_PART"]},
        {"type":"vehicle_part","id":"wheel","item":"tire","symbol":"0","durability":60,
            "flags":["WHEEL","STEERABLE"]},
        {"type":"vehicle_part","id":"bench","item":"plate","symbol":"#","durability":50,
            "flags":["SEAT","BOARDABLE","CONTROLS"]},
        {"type":"vehicle_part","id":"floor","item":"plate","location":"center","symbol":".",
            "durability":50,"flags":["AISLE","BOARDABLE"]},
        {"type":"vehicle_part","id":"stool","item":"plate","symbol":"#","durability":50,
            "flags":["SEAT","BOARDABLE"]},
        {"type":"vehicle_part","id":"door","item":"plate","location":"center","symbol":"'",
            "durability":50,"flags":["OPENABLE","OBSTACLE","BOARDABLE"]},
        {"type":"vehicle_part","id":"motor","item":"plate","location":"engine_block","symbol":"*",
            "durability":80,"power":50,"energy_consumption":40,"fuel_type":"battery",
            "flags":["ENGINE"]},
        {"type":"vehicle_part","id":"cell","item":"accu","symbol":"O","durability":40,"flags":[]},
        {"type":"vehicle","id":"van","name":"van","parts":[
            mount(0, 0, &["frame", "bench", "motor", "cell"]),
            mount(-1, 0, &["frame", "floor"]),
            mount(-2, 0, back),
            mount(0, 1, side),
            mount(-1, 1, &["frame", "door"]),
            mount(1, 0, &["frame", "wheel"]),
            mount(1, 1, &["frame", "wheel"]),
            mount(-2, 1, &["frame", "wheel"]),
            mount(0, -1, &["frame", "wheel"])]}
    ])
}

fn catalog(layout: Layout) -> VehicleCatalog {
    VehicleCatalog::from_json(&cars(layout).to_string()).unwrap()
}

fn data() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        let things = json!([
            {"type":"terrain","id":"t_road","name":"road","symbol":".","move_cost":2,"flags":["TRANSPARENT","FLAT"]},
            {"type":"terrain","id":"t_wall","name":"wall","symbol":"#","move_cost":0,"flags":["WALL"]},
            {"type":"GENERIC","id":"plate","name":"plate","volume":"1 L","weight":"10 kg"},
            {"type":"GENERIC","id":"tire","name":"tire","volume":"1 L","weight":"5 kg"},
            {"type":"MAGAZINE","id":"accu","name":"accu","volume":"1 L","weight":"5 kg",
                "ammo_type":"battery","capacity":500,"flags":["RECHARGE"]}
        ]);
        Catalog::from_json(&things.to_string()).unwrap()
    })
}

fn p(x: u16, y: u16) -> Point {
    Point { x, y }
}

/// A road of 60 by 20 with walls, the survivor beside the van.
fn road(walls: &[Point], wave: Wave, layout: Layout) -> World<'static> {
    let mut rows = vec![vec!['.'; 60]; 20];
    for wall in walls {
        rows[usize::from(wall.y)][usize::from(wall.x)] = '#';
    }
    let rows: Vec<String> = rows.into_iter().map(|r| r.into_iter().collect()).collect();
    let spec: MapSpec =
        serde_json::from_value(json!({"rows":rows,"fill_ter":"t_road","terrain":{"#":"t_wall"}}))
            .unwrap();
    let mut w = World::new(spec.build(data()).unwrap(), p(10, 8)).unwrap();
    w.enable_wave(wave).unwrap();
    w.enable_vehicles(&catalog(layout), Calendar::default())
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

/// A road with the van at (10, 10), heading east.
fn yard(walls: &[Point]) -> World<'static> {
    let mut w = road(walls, Wave::CURRENT, Layout::Plain);
    w.spawn_vehicle("van", p(10, 10), East, 100).unwrap();
    w
}

fn bytes(w: &World<'_>) -> Vec<u8> {
    serde_json::to_vec(&w.snapshot().unwrap()).unwrap()
}

fn load(
    saved: &Value,
    walls: &[Point],
    wave: Wave,
    layout: Layout,
) -> anyhow::Result<World<'static>> {
    let mut fresh = road(walls, wave, layout);
    fresh.restore_snapshot(&serde_json::from_value(saved.clone())?, |_| unreachable!())?;
    Ok(fresh)
}

fn resume_of(w: &World<'_>, layout: Layout) -> World<'static> {
    let saved = serde_json::from_slice(&bytes(w)).unwrap();
    let restored = load(&saved, &[], Wave::CURRENT, layout).unwrap();
    assert_eq!(bytes(&restored), bytes(w));
    restored
}

/// Save, load and compare, then go on with the loaded game.
fn resume(w: &World<'_>, walls: &[Point]) -> World<'static> {
    let saved = serde_json::from_slice(&bytes(w)).unwrap();
    let restored = load(&saved, walls, Wave::CURRENT, Layout::Plain).unwrap();
    assert_eq!(bytes(&restored), bytes(w));
    restored
}

fn act(w: &mut World<'_>, action: VehicleAction) -> u64 {
    let before = w.elapsed_moves();
    w.vehicle_action(1, action).unwrap();
    w.elapsed_moves() - before
}

fn fails(w: &mut World<'_>, action: VehicleAction, why: &str) {
    let before = bytes(w);
    let error = w.vehicle_action(1, action).unwrap_err();
    assert!(format!("{error:#}").contains(why), "{action:?}: {error:#}");
    assert_eq!(bytes(w), before);
}

fn spent(w: &mut World<'_>, action: Action, outcome: Outcome) -> u64 {
    let before = w.elapsed_moves();
    assert_eq!(w.apply(action), outcome, "{action:?}");
    w.elapsed_moves() - before
}

fn step(w: &mut World<'_>, direction: Direction) -> u64 {
    spent(w, Action::Step(direction), Outcome::Moved)
}

fn refused(w: &mut World<'_>, direction: Direction, why: SeatRefusal) {
    assert_eq!(w.seat_refusal(direction), Some(why), "{direction:?}");
    let before = bytes(w);
    assert_eq!(w.apply(Action::Step(direction)), Outcome::Blocked);
    assert_eq!(bytes(w), before);
}

fn drive(w: &mut World<'_>) {
    act(
        w,
        Drive {
            steer: 0,
            throttle: 1,
        },
    );
}

/// The state of a vehicle that rolls: velocity and carry of the save.
fn coast(w: &World<'_>) -> Option<(i64, i64)> {
    let saved: Value = serde_json::from_slice(&bytes(w)).unwrap();
    let coast = &saved["vehicles"]["vehicles"][0]["systems"]["coast"];
    Some((
        coast["velocity"].as_i64()?,
        coast["carry"].as_i64().unwrap_or(0),
    ))
}

fn speed(w: &World<'_>) -> i8 {
    w.vehicle(1).unwrap().speed
}

/// Drive to two squares per turn and let go: the clock stands at 431 (100 to
/// board, 131 to start the electric motor, 200 to drive two turns).
fn rolling(walls: &[Point]) -> World<'static> {
    let mut w = yard(walls);
    act(&mut w, Board);
    act(&mut w, Start);
    drive(&mut w);
    drive(&mut w);
    assert_eq!((w.elapsed_moves(), speed(&w)), (431, 2));
    assert_eq!(act(&mut w, Release), 0);
    w
}

/// Checks the first acceptance line: the driver lets go, walks to the back and
/// returns, and takes the wheel again. The costs are BN's (from + to) * 50 / 2
/// with 8 for the bench and the stool and 2 for the aisle. Run with the engine
/// on and off, with a save and a load in the middle.
#[test]
fn walk_from_the_wheel_to_the_back_and_return() {
    for engine in [true, false] {
        let mut w = yard(&[]);
        assert_eq!(act(&mut w, Board), 100);
        if engine {
            assert_eq!(act(&mut w, Start), 131);
        }
        assert_eq!(act(&mut w, Release), 0);
        assert_eq!(w.boarded_vehicle().is_some(), engine);
        assert_eq!(w.rider(), engine);
        assert_eq!(w.player(), p(10, 10));
        assert_eq!(step(&mut w, West), 250);
        let mut w = resume(&w, &[]);
        assert_eq!(step(&mut w, West), 250);
        assert_eq!(w.player(), p(8, 10));
        if engine {
            fails(&mut w, Board, "go to the controls");
        }
        step(&mut w, East);
        step(&mut w, East);
        assert_eq!(w.player(), p(10, 10));
        assert!(!engine || w.at_controls());
        assert_eq!(act(&mut w, Board), if engine { 0 } else { 100 });
        assert!(!w.rider() && !w.passenger_only());
        assert!(w.boarded_vehicle().is_some());
    }
}

/// Checks the blocked mounts. With the engine on the free mount is unsafe and
/// the road cannot be reached; the closed door opens for 100 moves and then
/// lets the rider in. With the engine off a step out makes him a person on
/// foot, and a refused one changes nothing.
#[test]
fn a_rider_stays_on_safe_mounts_until_the_engine_is_off() {
    let mut w = yard(&[]);
    act(&mut w, Board);
    act(&mut w, Start);
    act(&mut w, Release);
    refused(&mut w, South, SeatRefusal::Unsafe);
    refused(&mut w, East, SeatRefusal::Unsafe);
    step(&mut w, West);
    refused(&mut w, North, SeatRefusal::EngineOn);
    assert_eq!(spent(&mut w, Action::Step(South), Outcome::Opened), 100);
    assert_eq!(w.player(), p(9, 10));
    step(&mut w, South);
    refused(&mut w, South, SeatRefusal::EngineOn);
    step(&mut w, North);
    step(&mut w, East);
    act(&mut w, Board);
    act(&mut w, Stop);
    act(&mut w, Release);
    assert!(w.boarded_vehicle().is_none());

    // With the engine off a rider of an older kind, the imported one, is on
    // foot after the first step out. See the boarding tests. Here the
    // survivor walks out.
    let mut w = yard(&[]);
    act(&mut w, Board);
    act(&mut w, Start);
    act(&mut w, Release);
    step(&mut w, West);
    // The engine stops while he is at the back: the wheel breaks.
    w.damage_vehicle_part(1, 1, crt_core::DamageType::Bash, 200)
        .unwrap();
    assert!(!w.vehicle(1).unwrap().engine_on);
    assert!(w.rider());
    let mut w = resume(&w, &[]);
    assert_eq!(w.apply(Action::Step(North)), Outcome::Moved);
    assert!(w.boarded_vehicle().is_none() && !w.passenger_only());
    assert_eq!(w.player(), p(9, 9));
}

/// Checks the second acceptance line: a rider cannot drive, and the running
/// van carries him along. It keeps BN's numbers for two squares per turn with
/// the factor 1.0 while he walks to the back.
#[test]
fn a_moving_van_takes_its_rider_along() {
    let mut w = rolling(&[]);
    assert_eq!(coast(&w), Some((358, 0)));
    let pedals = Drive {
        steer: 0,
        throttle: 1,
    };
    for action in [Start, Stop, Brake, pedals, Exit] {
        let before = bytes(&w);
        assert!(w.vehicle_action(1, action).is_err(), "{action:?}");
        assert_eq!(bytes(&w), before);
    }
    fails(&mut w, Release, "not driving");

    // Letting go and taking over at once changes nothing.
    let mut again = resume(&w, &[]);
    assert_eq!(act(&mut again, Board), 0);
    assert_eq!((speed(&again), coast(&again)), (2, None));

    let rows = [
        (Action::Wait, 531, (350, 171_184), 14, 14, 2),
        (Action::Wait, 631, (342, 155_552), 16, 16, 2),
        (Action::Step(West), 881, (326, 100_288), 20, 19, 2),
        (Action::Step(West), 1131, (302, 136_208), 25, 23, 2),
        (Action::Step(East), 1381, (286, 944), 29, 28, 2),
        (Action::Step(East), 1631, (262, 95_680), 33, 33, 1),
    ];
    for (action, clock, state, origin, player, shown) in rows {
        w = resume(&w, &[]);
        let outcome = w.apply(action);
        assert_ne!(outcome, Outcome::Blocked, "{clock}");
        assert_eq!(w.elapsed_moves(), clock);
        assert_eq!(coast(&w), Some(state), "{clock}");
        assert_eq!(w.vehicle(1).unwrap().origin, p(origin, 10), "{clock}");
        assert_eq!((w.player(), speed(&w)), (p(player, 10), shown), "{clock}");
        let news = w.rolled().unwrap();
        assert!(news.moved > 0 && !news.stopped && !news.collision);
    }
    assert_eq!(w.boarded_vehicle().unwrap().id, 1);
    // 262 cm/s is one whole square per turn.
    assert_eq!(act(&mut w, Board), 0);
    assert_eq!((speed(&w), coast(&w)), (1, None));
    drive(&mut w);
    assert_eq!(speed(&w), 2);

    let mut slower = rolling(&[]);
    spent(&mut slower, Action::Wait, Outcome::Waited);
    act(&mut slower, Board);
    assert_eq!(speed(&slower), 1);
}

/// Checks the third acceptance line: the van rolls to a stop after BN's way
/// and time, and a game saved half way stops on the same square. Let go at one
/// square per turn it rolls 10 squares in 22 turns.
#[test]
fn a_coasting_van_stops_where_bn_stops_it() {
    let start = || {
        let mut w = yard(&[]);
        act(&mut w, Board);
        act(&mut w, Start);
        drive(&mut w);
        act(&mut w, Release);
        w
    };
    let finish = |w: &mut World<'static>| {
        let mut turns = 0;
        while speed(w) != 0 {
            spent(w, Action::Wait, Outcome::Waited);
            turns += 1;
            assert!(turns < 100);
        }
        turns
    };
    let mut whole = start();
    let origin = whole.vehicle(1).unwrap().origin;
    let turns = finish(&mut whole);
    assert_eq!(turns, 23);
    assert_eq!(whole.vehicle(1).unwrap().origin.x - origin.x, 10);
    assert!(whole.rolled().unwrap().stopped);
    assert!(whole.vehicle(1).unwrap().engine_on && coast(&whole).is_none());

    let mut split = start();
    for _ in 0..11 {
        spent(&mut split, Action::Wait, Outcome::Waited);
    }
    let mut split = resume(&split, &[]);
    assert_eq!(finish(&mut split), turns - 11);
    assert_eq!(bytes(&split), bytes(&whole));
    // Now he can stop the engine and leave.
    act(&mut whole, Board);
    act(&mut whole, Stop);
    act(&mut whole, Exit);
}

/// Checks that a moving van cannot be left, and that a follower rides along:
/// he keeps his seat while the van rolls, the survivor in the aisle cannot
/// swap with him, and from a seat he can.
#[test]
fn everybody_rides() {
    let mut w = yard(&[]);
    let friend = w.spawn_npc("friend", p(9, 8)).unwrap();
    w.interact_npc(friend, NpcAction::Follow).unwrap();
    act(&mut w, Board);
    act(&mut w, Start);
    assert!(w.is_vehicle_passenger(friend));
    assert_eq!(w.npc(friend).unwrap().position, p(8, 10));
    drive(&mut w);
    act(&mut w, Release);
    step(&mut w, West);
    let x = |w: &World<'_>| w.vehicle(1).unwrap().origin.x;
    refused(&mut w, West, SeatRefusal::Occupied);
    refused(&mut w, North, SeatRefusal::Moving);
    let before = x(&w);
    for _ in 0..3 {
        spent(&mut w, Action::Wait, Outcome::Waited);
        assert_eq!(w.npc(friend).unwrap().position, p(x(&w) - 2, 10));
    }
    assert!(x(&w) > before);
    let mut w = resume(&w, &[]);
    step(&mut w, East);
    // Now the survivor is on the bench, a seat.
    step(&mut w, West);
    assert!(w.is_vehicle_passenger(friend));

    // A swap goes from a seat, here the bench.
    let mut w = road(&[], Wave::CURRENT, Layout::SideSeat);
    w.spawn_vehicle("van", p(10, 10), East, 100).unwrap();
    let friend = w.spawn_npc("friend", p(9, 8)).unwrap();
    w.interact_npc(friend, NpcAction::Follow).unwrap();
    act(&mut w, Board);
    act(&mut w, Start);
    act(&mut w, Release);
    assert_eq!(w.npc(friend).unwrap().position, p(10, 11));
    step(&mut w, South);
    assert_eq!(w.player(), p(10, 11));
    assert_eq!(w.npc(friend).unwrap().position, p(10, 10));
    let w = resume_of(&w, Layout::SideSeat);
    assert!(w.is_vehicle_passenger(friend));
}

/// Checks that only the wheel where the survivor stands matters: with a second
/// bench at the back he takes that one, drives from it and stays there.
#[test]
fn any_controls_can_be_taken() {
    let mut w = road(&[], Wave::CURRENT, Layout::BackControls);
    w.spawn_vehicle("van", p(10, 10), East, 100).unwrap();
    act(&mut w, Board);
    act(&mut w, Start);
    act(&mut w, Release);
    step(&mut w, West);
    step(&mut w, West);
    assert_eq!(w.player(), p(8, 10));
    assert_eq!(act(&mut w, Board), 0);
    drive(&mut w);
    assert_eq!(w.player(), p(9, 10));
    let saved: Value = serde_json::from_slice(&bytes(&w)).unwrap();
    let restored = load(&saved, &[], Wave::CURRENT, Layout::BackControls).unwrap();
    assert_eq!(bytes(&restored), bytes(&w));
}

/// Checks a crash without a driver: a wall ahead of a van at two squares per
/// turn stops it and the engine, and the rider is hurt by speed squared,
/// twice without a belt.
#[test]
fn a_coasting_van_crashes() {
    let walls = [p(19, 10)];
    let mut w = rolling(&walls);
    let hp = w.hp();
    let origin = w.vehicle(1).unwrap().origin.x;
    for _ in 0..4 {
        spent(&mut w, Action::Wait, Outcome::Waited);
        if speed(&w) == 0 {
            break;
        }
    }
    assert!(w.rolled().unwrap().collision);
    assert_eq!(hp - w.hp(), 8);
    let v = w.vehicle(1).unwrap();
    assert!(!v.engine_on && v.origin.x > origin);
    assert_eq!(v.origin.x + 1, 18);
    let w = resume(&w, &walls);
    assert!(w.rider() && coast(&w).is_none());
}

/// Checks that a van that reaches the edge of the map stops there and keeps
/// its engine running.
#[test]
fn a_coasting_van_stops_at_the_edge() {
    let mut w = yard(&[]);
    act(&mut w, Board);
    act(&mut w, Start);
    for _ in 0..4 {
        drive(&mut w);
    }
    act(&mut w, Release);
    for _ in 0..80 {
        spent(&mut w, Action::Wait, Outcome::Waited);
        if w.rolled().is_some_and(|news| news.edge.is_some()) {
            break;
        }
    }
    assert_eq!(w.rolled().unwrap().edge, Some(East));
    assert_eq!(w.vehicle(1).unwrap().origin.x, 58);
    assert!(speed(&w) == 0 && w.vehicle(1).unwrap().engine_on);
    resume(&w, &[]);
}

/// Checks that nothing keeps rolling after the van lost its wheel: the bench
/// with the controls breaks under a rider on the stool, or all wheels do.
#[test]
fn a_broken_van_stops() {
    let parts = |w: &World<'_>, id: &str| {
        let v = w.vehicle(1).unwrap();
        (0..v.parts.len())
            .filter(|&i| v.parts[i].part == id)
            .collect::<Vec<_>>()
    };
    for broken in ["bench", "wheel"] {
        let mut w = rolling(&[]);
        step(&mut w, West);
        step(&mut w, West);
        for i in parts(&w, broken) {
            w.damage_vehicle_part(1, i, crt_core::DamageType::Bash, 200)
                .unwrap();
        }
        // The engine dies with the last controls. Without a wheel the van
        // drags on its belly, BN's factor 50, and stops within a turn. (The
        // vehicle hazards, which these rules do not have, stop it at once.)
        if broken == "bench" {
            assert_eq!(speed(&w), 0);
            assert!(!w.vehicle(1).unwrap().engine_on);
        }
        spent(&mut w, Action::Wait, Outcome::Waited);
        assert_eq!(speed(&w), 0, "{broken}");
        assert!(coast(&w).is_none());
        let w = resume(&w, &[]);
        assert!(w.rider());
    }
}

/// Checks that a save cannot smuggle in a state that play cannot make. How:
/// edit the fields of a real save of a rolling van and load each copy.
#[test]
fn forged_coasting_is_refused() {
    let mut w = rolling(&[]);
    spent(&mut w, Action::Wait, Outcome::Waited);
    let saved: Value = serde_json::from_slice(&bytes(&w)).unwrap();
    assert!(load(&saved, &[], Wave::CURRENT, Layout::Plain).is_ok());
    let car = |saved: &Value| saved["vehicles"]["vehicles"][0].clone();
    let mut forged = Vec::new();
    for velocity in [0, 8, 716, -350, i64::from(i32::MIN), i64::from(i32::MAX)] {
        let mut s = saved.clone();
        s["vehicles"]["vehicles"][0]["systems"]["coast"]["velocity"] = json!(velocity);
        forged.push(s);
    }
    for carry in [178_817_i64, -1] {
        let mut s = saved.clone();
        s["vehicles"]["vehicles"][0]["systems"]["coast"]["carry"] = json!(carry);
        forged.push(s);
    }
    for (field, value) in [("speed", json!(3)), ("speed", json!(0))] {
        let mut s = saved.clone();
        s["vehicles"]["vehicles"][0][field] = value;
        forged.push(s);
    }
    // A driver with a coasting vehicle, and a rider of a moving one without.
    let mut s = saved.clone();
    s["vehicles"]["passenger_only"] = json!(false);
    forged.push(s);
    let mut s = saved.clone();
    let mut systems = car(&s)["systems"].clone();
    systems.as_object_mut().unwrap().remove("coast");
    s["vehicles"]["vehicles"][0]["systems"] = systems;
    forged.push(s);
    // The rider on the free mount beside the bench.
    let s = saved.clone();
    let text = s["vehicles"]["vehicles"][0]["origin"]["x"]
        .as_u64()
        .unwrap();
    let here = json!({"x": text, "y": 11});
    let at = serde_json::to_value(w.player()).unwrap().to_string();
    let moved = s
        .to_string()
        .replace(&format!("\"player\":{at}"), &format!("\"player\":{here}"));
    assert_ne!(moved, s.to_string(), "{moved}");
    forged.push(serde_json::from_str(&moved).unwrap());
    for (i, s) in forged.iter().enumerate() {
        assert!(
            load(s, &[], Wave::CURRENT, Layout::Plain).is_err(),
            "case {i}"
        );
    }
    let older = Wave::of_release("0.209.0").unwrap();
    assert!(load(&saved, &[], older, Layout::Plain).is_err());
}

/// Checks that an earlier campaign keeps its rules: it has no way to let go,
/// a boarded survivor cannot step, and the moving car needs its driver.
#[test]
fn an_older_campaign_keeps_its_rules() {
    let older = Wave::of_release("0.209.0").unwrap();
    let mut w = road(&[], older, Layout::Plain);
    w.spawn_vehicle("van", p(10, 10), East, 100).unwrap();
    act(&mut w, Board);
    act(&mut w, Start);
    fails(&mut w, Release, "unknown action");
    let before = bytes(&w);
    for direction in [West, East, North, South] {
        assert_eq!(w.apply(Action::Step(direction)), Outcome::Blocked);
    }
    assert!(!w.rider() && w.seat_refusal(West).is_none());
    assert_eq!(bytes(&w), before);
    drive(&mut w);
    let saved: Value = serde_json::from_slice(&bytes(&w)).unwrap();
    assert!(!saved.to_string().contains("coast"));
    let restored = load(&saved, &[], older, Layout::Plain).unwrap();
    assert_eq!(bytes(&restored), bytes(&w));
}
