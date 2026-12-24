//! Monsters bash, board and shove vehicles (BN `bash_at`, `group_bash_skill`,
//! `move_to` and `shove_vehicle`). The numbers follow BN's parts and monsters.
use crt_core::{
    vehicles::{VehicleAction::*, VehicleCatalog},
    Action, Calendar, Catalog, Combatant,
    Direction::East,
    Direction::North,
    Direction::South,
    MapSpec, Outcome, Point, Survivor, Wave, World,
};
use serde_json::{json, Value};
use std::{path::Path, sync::OnceLock};

fn data() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        Catalog::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json")).unwrap()
    })
}

fn p(x: u16, y: u16) -> Point {
    Point { x, y }
}

/// A paved yard of 30 by 30 with walls, and the survivor. `None` is the newest
/// rules, else those of a release.
fn ground(player: Point, walls: &[Point], release: Option<&str>) -> World<'static> {
    let mut rows = vec![vec!['.'; 30]; 30];
    for wall in walls {
        rows[usize::from(wall.y)][usize::from(wall.x)] = '#';
    }
    let rows: Vec<String> = rows.into_iter().map(|r| r.into_iter().collect()).collect();
    let spec: MapSpec = serde_json::from_value(
        json!({"rows":rows,"fill_ter":"t_pavement","terrain":{"#":"t_wall"}}),
    )
    .unwrap();
    let mut w = World::new(spec.build(data()).unwrap(), player).unwrap();
    w.set_manual_pickup(true);
    w.set_survivor(Survivor::new(data())).unwrap();
    w.seed_combat(7);
    match release {
        None => w.enable_wave(Wave::CURRENT).unwrap(),
        Some(release) => w.enable_wave(Wave::of_release(release).unwrap()).unwrap(),
    }
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    // Daylight lets a monster see across the yard.
    w.enable_senses(Calendar::default()).unwrap();
    w.enable_mobility(0).unwrap();
    w.enable_environment(Calendar::default(), 9).unwrap();
    w
}

fn vehicles(w: &mut World<'_>) {
    w.enable_vehicles(data().vehicle_catalog().unwrap(), Calendar::default())
        .unwrap();
}

fn bytes(w: &World<'_>) -> Vec<u8> {
    serde_json::to_vec(&w.snapshot().unwrap()).unwrap()
}

/// Save, load into a fresh game of the same start and compare the bytes.
fn resume(
    w: &World<'_>,
    walls: &[Point],
    monsters: &[(Point, &str)],
) -> anyhow::Result<World<'static>> {
    let saved: Value = serde_json::from_slice(&bytes(w)).unwrap();
    let mut fresh = ground(p(2, 2), walls, None);
    vehicles(&mut fresh);
    for &(at, id) in monsters {
        fresh.spawn_monster(at, id)?;
    }
    fresh.restore_snapshot(&serde_json::from_value(saved)?, |_| unreachable!())?;
    assert_eq!(bytes(&fresh), bytes(w));
    Ok(fresh)
}

/// The survivor sits at the wheel of a parked `car` behind its closed left
/// door on (10, 9).
fn driver(release: Option<&str>) -> World<'static> {
    let mut w = ground(p(10, 8), &[], release);
    vehicles(&mut w);
    w.spawn_vehicle("car", p(10, 10), East, 50).unwrap();
    assert_eq!(w.apply(Action::Open(South)), Outcome::Opened);
    for _ in 0..2 {
        assert_eq!(w.apply(Action::Step(South)), Outcome::Moved);
    }
    assert_eq!(w.apply(Action::Close(North)), Outcome::Closed);
    assert_eq!(w.player(), p(10, 10));
    w
}

/// Move the one saved monster that stands on `from`.
fn set_position(saved: &mut Value, from: Point, to: Point) -> bool {
    let old = json!({"x":from.x,"y":from.y});
    match saved {
        Value::Object(map) => {
            if map.get("position") == Some(&old) {
                map.insert("position".into(), json!({"x":to.x,"y":to.y}));
                return true;
            }
            map.values_mut().any(|v| set_position(v, from, to))
        }
        Value::Array(rows) => rows.iter_mut().any(|v| set_position(v, from, to)),
        _ => false,
    }
}

/// Health of each part on the square.
fn mount(w: &World<'_>, at: Point) -> Vec<(String, u16)> {
    let v = w.vehicle_at(at).expect("vehicle");
    v.parts
        .iter()
        .filter(|part| v.position(part.offset) == Some(at))
        .map(|part| (part.part.clone(), part.hp))
        .collect()
}

/// The force of every blow that damaged a vehicle in the last action.
fn forces(w: &World<'_>) -> Vec<u16> {
    w.combat_report()
        .into_iter()
        .flat_map(|log| &log.attacks)
        .filter(|a| matches!(a.defender, Combatant::Vehicle(_)))
        .flat_map(|a| a.damage.iter().map(|d| d.raw))
        .collect()
}

const CROWD: [Point; 6] = [
    Point { x: 10, y: 8 },
    Point { x: 9, y: 8 },
    Point { x: 11, y: 8 },
    Point { x: 10, y: 7 },
    Point { x: 9, y: 7 },
    Point { x: 11, y: 7 },
];
const DOOR: Point = Point { x: 10, y: 9 };

/// A hulk has force 80. Each of its blows takes 100 moves and lowers one part
/// of the struck mount by 80 less its resistance: door 59, lock 20, frame 28,
/// windshield 80. When a blocking mount breaks it can climb on and even shove
/// the car. BN picks both the closer mount (rating 2) and the part at random.
#[test]
fn a_hulk_breaks_the_door_and_comes_in() {
    let mut w = driver(None);
    let origin = w.vehicle(1).unwrap().origin;
    w.spawn_monster(p(10, 8), "mon_zombie_hulk").unwrap();
    let mut blows = 0;
    let mut resumed = false;
    while w.vehicle(1).unwrap().origin == origin && w.vehicle_at(w.monsters()[0].position).is_none()
    {
        let before: Vec<_> = w
            .vehicle(1)
            .unwrap()
            .parts
            .iter()
            .map(|part| (part.part.clone(), part.hp))
            .collect();
        assert_eq!(w.apply(Action::Wait), Outcome::Waited);
        let after: Vec<_> = w
            .vehicle(1)
            .unwrap()
            .parts
            .iter()
            .map(|part| (part.part.clone(), part.hp))
            .collect();
        if w.vehicle(1).unwrap().origin != origin {
            assert_eq!(w.last_shoves(), [("mon_zombie_hulk".to_owned(), 1)]);
            break;
        }
        for (old, new) in before.iter().zip(&after) {
            let lost = old.1 - new.1;
            if lost > 0 && new.1 > 0 {
                let each = match old.0.as_str() {
                    id if id.starts_with("door_") && id != "door_lock" => 59,
                    "door_lock" => 20,
                    id if id.starts_with("windshield") => 80,
                    _ => 28,
                };
                assert_eq!(lost % each, 0, "{} lost {lost}", old.0);
                assert!(forces(&w).contains(&80));
                blows += 1;
            }
        }
        if !resumed && blows > 0 {
            w = resume(&w, &[], &[(p(10, 8), "mon_zombie_hulk")]).unwrap();
            resumed = true;
        }
        assert!(blows < 40, "the hulk never got onto the car");
    }
    assert!(resumed);
}

/// A lone zombie has force 9, below every threshold of the door mount: in a
/// lane with only the door ahead it hammers for a minute, nothing breaks and
/// nothing is put on record. Six zombies in two rows of three add up to BN's
/// `group_bash_skill` of 39, so their blows damage the car.
#[test]
fn only_a_crowd_hurts_a_car_door() {
    let mut door_only = ground(p(10, 12), &[p(9, 8), p(11, 8), p(9, 9), p(11, 9)], None);
    let door_car = {
        let rows = json!([
            {"type":"vehicle_part","id":"t_frame","item":"steel_chunk","location":"structure",
             "symbol":"+","durability":400,"damage_reduction":{"bash":52},"flags":["MOUNTABLE","INITIAL_PART"]},
            {"type":"vehicle_part","id":"t_door","item":"steel_chunk","location":"center",
             "symbol":"+","durability":225,"damage_reduction":{"bash":21},"flags":["OBSTACLE","OPENABLE","BOARDABLE"]},
            {"type":"vehicle","id":"gate","name":"gate",
             "parts":[{"x":0,"y":0,"parts":["t_frame","t_door"]}]},
        ]);
        VehicleCatalog::from_json(&rows.to_string()).unwrap()
    };
    door_only
        .enable_vehicles(&door_car, Calendar::default())
        .unwrap();
    door_only.spawn_vehicle("gate", DOOR, East, 0).unwrap();
    door_only.spawn_monster(p(10, 8), "mon_zombie").unwrap();
    let whole_gate = mount(&door_only, DOOR);
    for _ in 0..60 {
        door_only.apply(Action::Wait);
        assert!(forces(&door_only).is_empty());
    }
    assert_eq!(mount(&door_only, DOOR), whole_gate);
    assert_eq!(door_only.monsters()[0].position, p(10, 8));

    let crowd_walls = [p(9, 9), p(11, 9)];
    let mut w = ground(p(10, 12), &crowd_walls, None);
    w.enable_vehicles(&door_car, Calendar::default()).unwrap();
    w.spawn_vehicle("gate", DOOR, East, 0).unwrap();
    let whole = mount(&w, DOOR);
    for at in CROWD {
        w.spawn_monster(at, "mon_zombie").unwrap();
    }
    let mut seen = Vec::new();
    for _ in 0..60 {
        w.apply(Action::Wait);
        seen.extend(forces(&w));
    }
    assert!(seen.contains(&39), "{seen:?}");
    assert!(mount(&w, DOOR) != whole);
    let crowd: Vec<_> = CROWD.iter().map(|&at| (at, "mon_zombie")).collect();
    let saved: Value = serde_json::from_slice(&bytes(&w)).unwrap();
    let mut fresh = ground(p(2, 2), &crowd_walls, None);
    fresh
        .enable_vehicles(&door_car, Calendar::default())
        .unwrap();
    for &(at, id) in &crowd {
        fresh.spawn_monster(at, id).unwrap();
    }
    fresh
        .restore_snapshot(&serde_json::from_value(saved).unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(bytes(&fresh), bytes(&w));
}

/// One open mount with a `BOARDABLE` part and no aisle, like the bed of a
/// truck. It costs 8 to stand on and hides nothing.
fn wagon() -> &'static VehicleCatalog {
    static CARS: OnceLock<VehicleCatalog> = OnceLock::new();
    CARS.get_or_init(|| {
        let part = |id: &str, location: &str, flags: &[&str]| {
            json!({"type":"vehicle_part","id":id,"item":"steel_chunk","location":location,
                "symbol":"+","durability":100,"flags":flags})
        };
        let rows = json!([
            part("t_frame", "structure", &["MOUNTABLE", "INITIAL_PART"]),
            part("t_bed", "center", &["BOARDABLE"]),
            {"type":"vehicle","id":"wagon","name":"wagon",
                "parts":[{"x":0,"y":0,"parts":["t_frame","t_bed"]}]},
        ]);
        VehicleCatalog::from_json(&rows.to_string()).unwrap()
    })
}

/// An open bed is a square to walk on: (2 + 8) * 50 / 2 = 250 moves from the
/// road, the cost that BN measured for the trunk of a pickup. A zombie of speed
/// 70 has them after four seconds. A game of an older release keeps it outside.
#[test]
fn an_open_bed_lets_a_monster_climb_aboard() {
    let (start, bed) = (p(7, 10), p(8, 10));
    let walls = [
        p(6, 9),
        p(6, 10),
        p(6, 11),
        p(7, 9),
        p(7, 11),
        p(8, 9),
        p(8, 11),
    ];
    for release in [None, Some("0.209.0")] {
        let mut w = ground(p(12, 10), &walls, release);
        w.enable_vehicles(wagon(), Calendar::default()).unwrap();
        w.spawn_vehicle("wagon", bed, East, 0).unwrap();
        w.spawn_monster(start, "mon_zombie").unwrap();
        for turn in 1..=4 {
            w.apply(Action::Wait);
            let boarded = release.is_none() && turn == 4;
            let at = w.monsters()[0].position;
            assert_eq!(at, if boarded { bed } else { start }, "turn {turn}");
        }
        if release.is_none() {
            assert_eq!(w.monsters()[0].move_debt_hundredths(), 0);
            let saved: Value = serde_json::from_slice(&bytes(&w)).unwrap();
            let mut fresh = ground(p(2, 2), &walls, None);
            fresh.enable_vehicles(wagon(), Calendar::default()).unwrap();
            fresh.spawn_monster(start, "mon_zombie").unwrap();
            fresh
                .restore_snapshot(&serde_json::from_value(saved).unwrap(), |_| unreachable!())
                .unwrap();
            assert_eq!(bytes(&fresh), bytes(&w));
        }
    }
}

/// Walls on both sides of the motorcycle's row, so that the way leads over it.
fn lane() -> Vec<Point> {
    (0..30).flat_map(|x| [p(x, 9), p(x, 11)]).collect()
}

/// A brute is large, so it shoves a motorcycle of 163085 g one square away
/// toward its goal: 8 * 163085000 / 10 kg = 130 moves, then the step of 100,
/// as BN measured. Its speed pays only part, and the debt must survive a save.
#[test]
fn a_brute_shoves_a_motorcycle() {
    let walls = lane();
    let mut w = ground(p(17, 10), &walls, None);
    vehicles(&mut w);
    w.spawn_vehicle("motorcycle", p(12, 10), East, 0).unwrap();
    w.spawn_monster(p(10, 10), "mon_zombie_brute").unwrap();
    let speed = u64::from(data().monster_definition("mon_zombie_brute").unwrap().speed);
    let origin = w.vehicle(1).unwrap().origin;
    w.apply(Action::Wait);
    assert_eq!(w.vehicle(1).unwrap().origin, p(origin.x + 1, origin.y));
    assert_eq!(w.monsters()[0].position, p(11, 10));
    assert_eq!(
        w.monsters()[0].move_debt_hundredths(),
        (130 + 100 - speed) * 100
    );
    assert_eq!(w.last_shoves(), [("mon_zombie_brute".to_owned(), 1)]);
    let mut again = resume(&w, &walls, &[(p(10, 10), "mon_zombie_brute")]).unwrap();
    for _ in 0..4 {
        w.apply(Action::Wait);
        again.apply(Action::Wait);
        assert_eq!(bytes(&again), bytes(&w));
    }
}

/// Without room behind it the vehicle stays where it is, and the brute pays
/// for the shove all the same, as BN charges before it moves the vehicle.
#[test]
fn a_shove_needs_room() {
    let walls = lane();
    let mut w = ground(p(22, 10), &walls, None);
    vehicles(&mut w);
    w.spawn_vehicle("motorcycle", p(12, 10), East, 0).unwrap();
    // A second motorcycle right behind the first one.
    w.spawn_vehicle("motorcycle", p(16, 10), East, 0).unwrap();
    w.spawn_monster(p(10, 10), "mon_zombie_brute").unwrap();
    let origin = w.vehicle(1).unwrap().origin;
    w.apply(Action::Wait);
    assert_eq!(w.vehicle(1).unwrap().origin, origin);
    // The shove, then the step onto the mount of 250, less 105 of speed.
    assert_eq!(w.monsters()[0].move_debt_hundredths(), 27_500);
    assert_eq!(w.monsters()[0].position, p(11, 10));
    resume(&w, &walls, &[(p(10, 10), "mon_zombie_brute")]).unwrap();
}

/// Sizes have limits: a `car` weighs about a ton, too much for the large brute
/// and light enough for the huge hulk. Through the open door the monster's next
/// square is part of the car, so the hulk pushes car and driver south, toward
/// its goal.
#[test]
fn only_a_huge_monster_shoves_a_car() {
    for (monster, shoves) in [("mon_zombie_brute", false), ("mon_zombie_hulk", true)] {
        let mut w = driver(None);
        assert_eq!(w.apply(Action::Open(North)), Outcome::Opened);
        w.spawn_monster(p(10, 8), monster).unwrap();
        let origin = w.vehicle(1).unwrap().origin;
        for _ in 0..3 {
            w.apply(Action::Wait);
            if w.vehicle(1).unwrap().origin != origin || w.monsters()[0].position != p(10, 8) {
                break;
            }
        }
        let south = u16::from(shoves);
        assert_eq!(w.vehicle(1).unwrap().origin, p(origin.x, origin.y + south));
        assert_eq!(w.player(), p(10, 10 + south), "{monster}");
        assert_ne!(w.monsters()[0].position, w.player());
        resume(&w, &[], &[(p(10, 8), monster)]).unwrap();
    }
}

/// A monster on the open bed rides along when the survivor drives off, and
/// stands on the same mount of the vehicle afterwards. A breather cannot walk,
/// so only the drive can move it; a save puts it on the bed. Each pose can be
/// saved.
#[test]
fn a_monster_on_the_bed_rides_along() {
    let spawn = [(p(2, 20), "mon_breather")];
    let mut w = ground(p(12, 8), &[], None);
    vehicles(&mut w);
    w.spawn_vehicle("pickup", p(12, 10), East, 80).unwrap();
    let bed = w.vehicle(1).unwrap().position([-4, 0]).unwrap();
    w.spawn_monster(spawn[0].0, spawn[0].1).unwrap();
    let mut saved: Value = serde_json::from_slice(&bytes(&w)).unwrap();
    assert!(set_position(&mut saved, spawn[0].0, bed));
    let mut w = ground(p(2, 2), &[], None);
    vehicles(&mut w);
    w.spawn_monster(spawn[0].0, spawn[0].1).unwrap();
    w.restore_snapshot(&serde_json::from_value(saved).unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(w.monsters()[0].position, bed);
    w.vehicle_action(1, Board).unwrap();
    w.vehicle_action(1, Start).unwrap();
    let mut moved = 0;
    for steer in [0, 0, 1] {
        let before = w.monsters()[0].position;
        let report = w.vehicle_action(1, Drive { steer, throttle: 1 }).unwrap();
        assert!(!report.collision, "{report:?}");
        moved += report.moved;
        let car = w.vehicle(1).unwrap();
        assert_eq!(car.position([-4, 0]), Some(w.monsters()[0].position));
        assert_ne!(w.monsters()[0].position, before);
        resume(&w, &[], &spawn).unwrap();
    }
    assert!(moved >= 3);
}

/// The survivor on a motorcycle goes along when a brute shoves it: he keeps
/// his saddle and nobody shares a square.
#[test]
fn a_shove_carries_the_rider() {
    let walls = lane();
    let mut w = ground(p(15, 10), &walls, None);
    vehicles(&mut w);
    w.spawn_vehicle("motorcycle", p(12, 10), East, 0).unwrap();
    w.vehicle_action(1, Board).unwrap();
    let seat = w.player();
    let origin = w.vehicle(1).unwrap().origin;
    w.spawn_monster(p(9, 10), "mon_zombie_brute").unwrap();
    for _ in 0..4 {
        w.apply(Action::Wait);
        if w.vehicle(1).unwrap().origin != origin {
            break;
        }
    }
    assert_eq!(w.vehicle(1).unwrap().origin.x, origin.x + 1);
    assert_eq!(w.player(), p(seat.x + 1, seat.y));
    assert_ne!(w.monsters()[0].position, w.player());
    resume(&w, &walls, &[(p(9, 10), "mon_zombie_brute")]).unwrap();
}

/// An earlier campaign keeps its rules: the hulk neither damages the car nor
/// enters it, and the game saves as before.
#[test]
fn an_older_campaign_keeps_monsters_outside() {
    // Doors are newer than 0.209.0, so the survivor waits behind the car.
    let mut w = ground(p(10, 13), &[], Some("0.209.0"));
    vehicles(&mut w);
    w.spawn_vehicle("car", p(10, 10), East, 50).unwrap();
    w.spawn_monster(p(10, 8), "mon_zombie_hulk").unwrap();
    let whole = mount(&w, DOOR);
    let origin = w.vehicle(1).unwrap().origin;
    for _ in 0..30 {
        w.apply(Action::Wait);
        assert!(forces(&w).is_empty() && w.last_shoves().is_empty());
        assert_eq!(w.monsters()[0].move_debt_hundredths(), 0);
    }
    assert_eq!(mount(&w, DOOR), whole);
    assert_eq!(w.vehicle(1).unwrap().origin, origin);
}
