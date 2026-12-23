//! Vehicle doors and who on foot can be on a square of a vehicle.
use crt_core::{
    community::CommunityCatalog,
    vehicles::{DoorRefusal, VehicleAction::*, VehicleCatalog, VehicleWork},
    Action, BnSave, Calendar, Catalog, DamageType,
    Direction::{East, North, NorthEast, South, SouthEast, West},
    FieldKind, MapSpec, Outcome, Point, Survivor, Wave, World,
};
use serde_json::{json, Value};
use std::{fs, path::Path, sync::OnceLock};

fn data() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        Catalog::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json")).unwrap()
    })
}

/// Made-up parts and vehicles, so that each rule has one mount that shows it.
fn garage() -> &'static VehicleCatalog {
    static CARS: OnceLock<VehicleCatalog> = OnceLock::new();
    CARS.get_or_init(|| {
        let part = |id: &str, location: &str, flags: &[&str]| {
            json!({"type":"vehicle_part","id":id,"item":"steel_chunk","location":location,
                "symbol":"+","durability":100,"flags":flags})
        };
        let mount = |x: i16, y: i16, parts: &[&str]| json!({"x":x,"y":y,"parts":parts});
        let car = |id: &str, mounts: Vec<Value>| {
            json!({"type":"vehicle","id":id,"name":id,"parts":mounts})
        };
        let frame = "t_frame";
        let rows = json!([
            part("t_frame", "structure", &["MOUNTABLE", "INITIAL_PART"]),
            part("t_bench", "", &["SEAT", "BOARDABLE", "CONTROLS"]),
            part("t_roof", "roof", &["ROOF"]),
            part("t_glass", "center", &["OBSTACLE", "OPENABLE", "BOARDABLE", "WINDOW"]),
            part("t_solid", "center", &["OBSTACLE", "OPAQUE", "OPENABLE", "BOARDABLE"]),
            part(
                "t_leaf",
                "center",
                &["OBSTACLE", "OPENABLE", "BOARDABLE", "MULTISQUARE"]
            ),
            part(
                "t_curtain",
                "",
                &["OPAQUE", "OPENABLE", "OPENCLOSE_INSIDE", "CURTAIN", "BOARDABLE"]
            ),
            part("t_board", "center", &["OBSTACLE", "OPAQUE"]),
            part("t_drum", "", &["OBSTACLE", "OPAQUE"]),
            part("t_aisle", "center", &["AISLE", "BOARDABLE"]),
            part("t_seal", "on_cargo", &["NOFIELDS"]),
            json!({"type":"vehicle_part","id":"t_hinged","item":"steel_chunk","location":"center",
                "symbol":"+","durability":100,"flags":["OBSTACLE","OPENABLE","BOARDABLE"],
                "requirements":{"removal":{"time":"1 s"}}}),
            car("hinged", vec![mount(0, 0, &[frame, "t_drum", "t_hinged"])]),
            car(
                "bus",
                vec![
                    mount(0, 0, &[frame, "t_bench", "t_roof"]),
                    mount(0, 1, &[frame, "t_glass", "t_roof"]),
                    mount(0, -1, &[frame, "t_solid", "t_roof"]),
                    mount(1, 0, &[frame, "t_board", "t_roof"]),
                    mount(-1, 0, &[frame, "t_aisle", "t_roof"]),
                    mount(-1, 1, &[frame, "t_board", "t_roof"]),
                    mount(-1, -1, &[frame, "t_board", "t_roof"]),
                    mount(1, 1, &[frame, "t_board", "t_roof"]),
                    mount(1, -1, &[frame, "t_board", "t_roof"]),
                    // The back wall behind the aisle. BN lets one pass a
                    // diagonal between two walls of an aligned vehicle, so the
                    // corners are walls too.
                    mount(-2, 0, &[frame, "t_board", "t_roof"]),
                    mount(-2, 1, &[frame, "t_board", "t_roof"]),
                    mount(-2, -1, &[frame, "t_board", "t_roof"]),
                ]
            ),
            car("curtained", vec![mount(0, 0, &[frame, "t_curtain", "t_aisle"])]),
            car(
                "curtain_cab",
                vec![
                    mount(0, 0, &[frame, "t_curtain", "t_aisle"]),
                    mount(0, 1, &[frame, "t_aisle"]),
                ]
            ),
            car("drum_last", vec![mount(0, 0, &[frame, "t_glass", "t_drum"])]),
            car("drum_first", vec![mount(0, 0, &[frame, "t_drum", "t_glass"])]),
            car(
                "trunk",
                vec![
                    mount(0, 0, &[frame, "t_leaf"]),
                    mount(0, 1, &[frame, "t_leaf"]),
                ]
            ),
            car(
                "corner",
                vec![
                    mount(0, 0, &[frame, "t_board"]),
                    mount(1, 0, &[frame, "t_board"]),
                    mount(1, 1, &[frame, "t_aisle"]),
                ]
            ),
            car("sealed", vec![mount(0, 0, &[frame, "t_bench", "t_seal"])]),
            car(
                "boards",
                vec![
                    mount(0, 0, &[frame, "t_board"]),
                    mount(1, 0, &[frame, "t_board"]),
                ]
            ),
            car("porch", vec![mount(0, 1, &[frame, "t_glass"])]),
            part("t_motor", "on_cargo", &["DOOR_MOTOR"]),
            car("motored", vec![mount(0, 0, &[frame, "t_glass", "t_motor"])]),
        ]);
        VehicleCatalog::from_json(&rows.to_string()).unwrap()
    })
}

fn p(x: u16, y: u16) -> Point {
    Point { x, y }
}

/// A paved yard with a survivor. `walls` are squares of wall.
fn ground(player: Point, walls: &[Point]) -> World<'static> {
    let mut rows = vec![vec!['.'; 24]; 24];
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
    w
}

/// A game with the newest rules, or without any (`new == false`), with one
/// vehicle of the made-up garage at (10, 10).
fn yard(
    player: Point,
    walls: &[Point],
    new: bool,
    car: &str,
    facing: crt_core::Direction,
) -> World<'static> {
    let mut w = ground(player, walls);
    if new {
        w.enable_wave(Wave::CURRENT).unwrap();
    }
    w.enable_vehicles(garage(), Calendar::default()).unwrap();
    w.spawn_vehicle(car, p(10, 10), facing, 0).unwrap();
    w
}

fn bus(player: Point) -> World<'static> {
    yard(player, &[], true, "bus", East)
}

fn bytes(w: &World<'_>) -> Vec<u8> {
    serde_json::to_vec(&w.snapshot().unwrap()).unwrap()
}

fn restore(saved: &Value) -> anyhow::Result<World<'static>> {
    restore_walled(saved, &[])
}

fn restore_walled(saved: &Value, walls: &[Point]) -> anyhow::Result<World<'static>> {
    let mut fresh = ground(p(2, 2), walls);
    fresh.enable_wave(Wave::CURRENT)?;
    fresh.enable_vehicles(garage(), Calendar::default())?;
    fresh.restore_snapshot(&serde_json::from_value(saved.clone())?, |_| unreachable!())?;
    Ok(fresh)
}

fn resume(w: &World<'_>) -> World<'static> {
    resume_walled(w, &[])
}

fn resume_walled(w: &World<'_>, walls: &[Point]) -> World<'static> {
    let saved = serde_json::from_slice(&bytes(w)).unwrap();
    let restored = restore_walled(&saved, walls).unwrap();
    assert_eq!(bytes(&restored), bytes(w));
    restored
}

/// Spend nothing and change nothing.
fn refused(w: &mut World<'_>, action: Action) {
    let before = bytes(w);
    assert_eq!(w.apply(action), Outcome::Blocked, "{action:?}");
    assert_eq!(bytes(w), before);
}

fn spent(w: &mut World<'_>, action: Action, outcome: Outcome) -> u64 {
    let before = w.elapsed_moves();
    assert_eq!(w.apply(action), outcome, "{action:?}");
    w.elapsed_moves() - before
}

/// A closed door blocks a step, only an opaque one hides, and a curtain hides
/// without blocking. The door opens in 100 moves; a drum installed after it
/// still blocks, one installed before it does not. Why: these are BN's
/// obstacle, transparency and last-part rules.
#[test]
fn doors_block_and_only_opaque_parts_hide() {
    let mut w = bus(p(10, 12));
    let (glass, solid) = (p(10, 11), p(10, 9));
    assert_eq!(w.foothold(glass), None);
    assert!(!w.vehicle_opaque(glass) && w.vehicle_opaque(solid));
    assert_eq!(w.vehicle_door(glass), Some(false));
    assert_eq!(spent(&mut w, Action::Open(North), Outcome::Opened), 100);
    assert_eq!(
        (w.foothold(glass), w.vehicle_door(glass)),
        (Some(8), Some(true))
    );
    assert!(w
        .vehicle(1)
        .unwrap()
        .parts
        .iter()
        .any(|p| p.systems.is_open()));

    // (2 + 8) * 50 / 2 onto the door, (8 + 8) * 50 / 2 to the bench and
    // (8 + 2) * 50 / 2 into the aisle. The survivor's own speed is 100.
    for (step, to, moves) in [
        (North, glass, 250),
        (North, p(10, 10), 400),
        (West, p(9, 10), 250),
        (East, p(10, 10), 250),
    ] {
        assert_eq!(w.walk_cost(w.player(), to), Some(moves));
        assert_eq!(
            spent(&mut w, Action::Step(step), Outcome::Moved),
            u64::from(moves)
        );
        assert_eq!(w.player(), to);
    }
    // From inside, the solid door opens and no longer hides.
    assert_eq!(w.apply(Action::Open(North)), Outcome::Opened);
    assert!(!w.vehicle_opaque(solid));
    assert_eq!(w.foothold(solid), Some(8));
    resume(&w);

    for (car, open) in [("drum_last", None), ("drum_first", Some(8))] {
        let mut w = yard(p(10, 11), &[], true, car, East);
        assert_eq!(w.foothold(p(10, 10)), None, "{car}");
        assert_eq!(w.apply(Action::Open(North)), Outcome::Opened);
        assert_eq!(w.foothold(p(10, 10)), open, "{car}");
    }

    let mut w = yard(p(10, 11), &[], true, "curtained", East);
    assert_eq!(w.foothold(p(10, 10)), Some(2));
    assert!(w.vehicle_opaque(p(10, 10)));
    // Its handle is inside.
    assert_eq!(
        w.door_refusal(w.player(), p(10, 10), true),
        Some(DoorRefusal::InsideOnly)
    );
    refused(&mut w, Action::Open(North));
    assert_eq!(spent(&mut w, Action::Step(North), Outcome::Moved), 100);
}

/// Somebody on a door keeps it open, items do not, and the two leaves of a
/// trunk move with one action. Why: BN `can_close` asks every square of the
/// linked parts for a creature and never for items.
#[test]
fn creatures_keep_doors_open_and_leaves_move_together() {
    let mut w = yard(p(9, 10), &[], true, "trunk", East);
    let (near, far) = (p(10, 10), p(10, 11));
    assert_eq!(spent(&mut w, Action::Open(East), Outcome::Opened), 100);
    assert_eq!((w.foothold(near), w.foothold(far)), (Some(8), Some(8)));
    let mut w = resume(&w);

    // Standing on the far leaf keeps the near one open.
    assert_eq!(w.apply(Action::Step(East)), Outcome::Moved);
    assert_eq!(w.apply(Action::Step(South)), Outcome::Moved);
    assert_eq!(w.player(), far);
    assert_eq!(
        w.door_refusal(w.player(), near, false),
        Some(DoorRefusal::Occupied(far))
    );
    refused(&mut w, Action::Close(North));

    let mut w = yard(p(9, 10), &[], true, "trunk", East);
    assert_eq!(w.apply(Action::Open(East)), Outcome::Opened);
    w.place_item_by_id(far, "anvil", 3).unwrap();
    w.place_item_by_id(near, "anvil", 1).unwrap();
    assert_eq!(spent(&mut w, Action::Close(East), Outcome::Closed), 90);
    assert_eq!((w.foothold(near), w.foothold(far)), (None, None));
    assert_eq!(
        w.door_refusal(w.player(), near, false),
        Some(DoorRefusal::AlreadyClosed)
    );
    refused(&mut w, Action::Close(East));
}

/// A parked car with its engine off can be walked through; with the engine on
/// or without the new rules it cannot. Uses BN's own `car`, its left door and
/// the engine. Why: walking into a moving vehicle belongs to a later package.
#[test]
fn a_parked_car_is_walked_through_and_a_running_one_is_not() {
    for new in [false, true] {
        let mut w = ground(p(10, 8), &[]);
        if new {
            w.enable_wave(Wave::CURRENT).unwrap();
        }
        w.enable_vehicles(data().vehicle_catalog().unwrap(), Calendar::default())
            .unwrap();
        let id = w.spawn_vehicle("car", p(10, 10), East, 50).unwrap();
        let (door, seat) = (p(10, 9), p(10, 10));
        assert_eq!(
            (w.foothold(door), w.foothold(seat)),
            (None, new.then_some(8))
        );
        if !new {
            let before = bytes(&w);
            for action in [
                Action::Open(South),
                Action::Step(South),
                Action::Close(South),
            ] {
                refused(&mut w, action);
            }
            assert_eq!(bytes(&w), before);
            assert_eq!(w.walking_route(seat), None);
            continue;
        }
        // Walking into the closed door opens it and does not move.
        assert_eq!(spent(&mut w, Action::Step(South), Outcome::Opened), 100);
        assert_eq!(w.player(), p(10, 8));
        assert_eq!(w.apply(Action::Step(South)), Outcome::Moved);
        assert_eq!(w.apply(Action::Step(South)), Outcome::Moved);
        assert_eq!(w.player(), seat);
        assert!(w.boarded_vehicle().is_none());

        // Aboard, the engine shuts the car to walkers.
        w.vehicle_action(id, Board).unwrap();
        refused(&mut w, Action::Step(North));
        w.vehicle_action(id, Start).unwrap();
        assert_eq!(w.foothold(door), None);
        w.vehicle_action(id, Stop).unwrap();
        assert!(w.foothold(door).is_some());
    }
}

/// A slanted vehicle has no gap between two closed mounts, for a step, a bump
/// attack or a spear. A diagonal between two empty squares past
/// the same boards stays free. Why: BN's `check_rotated_intervening`.
#[test]
fn slanted_walls_close_diagonals() {
    // Boards on (10, 10) and (11, 11), an aisle on (10, 11).
    let mut w = yard(p(10, 12), &[], true, "corner", SouthEast);
    let car = w.vehicle(1).unwrap().clone();
    assert_eq!(car.position([1, 0]), Some(p(11, 11)));
    assert_eq!(car.position([1, 1]), Some(p(10, 11)));
    assert_eq!(w.walk_cost(p(10, 11), p(11, 10)), None);
    assert_eq!(w.walk_cost(p(11, 10), p(10, 11)), None);
    // Somebody behind the wall is not attacked, and the try is free.
    w.spawn_monster(p(11, 10), "mon_zombie").unwrap();
    assert_eq!(w.apply(Action::Step(North)), Outcome::Moved);
    let hp = w.monsters()[0].hp;
    refused(&mut w, Action::Step(NorthEast));
    assert_eq!(w.monsters()[0].hp, hp);

    let free = yard(p(2, 2), &[], true, "boards", SouthEast);
    assert_eq!(free.walk_cost(p(10, 11), p(11, 10)), Some(100 * 71 / 50));
}

/// A reach weapon strikes through an open door and not through a closed one.
/// Why: every vehicle square used to stop a reach attack.
#[test]
fn reach_passes_an_open_door() {
    let mut w = yard(p(8, 12), &[], true, "porch", East);
    let spear = w.place_single_by_id(p(8, 13), "spear_wood").unwrap();
    assert_eq!(w.apply(Action::Step(South)), Outcome::Moved);
    assert!(matches!(
        w.apply(Action::Pickup(spear)),
        Outcome::PickedUp(_)
    ));
    w.apply(Action::ToggleInstance(spear));
    for (step, outcome) in [(North, Outcome::Moved), (East, Outcome::Moved)] {
        assert_eq!(w.apply(Action::Step(step)), outcome);
    }
    assert_eq!(w.apply(Action::Step(East)), Outcome::Moved);
    assert_eq!(w.player(), p(10, 12));
    // The door is on (10, 11) and the zombie behind it.
    w.spawn_monster(p(10, 10), "mon_zombie").unwrap();
    assert_eq!(w.apply(Action::Reach(North)), Outcome::NoTarget);
    assert_eq!(w.apply(Action::Open(North)), Outcome::Opened);
    assert_ne!(w.apply(Action::Reach(North)), Outcome::NoTarget);
}

/// The route, the open key and the save agree about a closed, an open and a
/// blocked square, and a walk through both leaves of a trunk opens them once.
/// Why: a second opening step would move the survivor instead.
#[test]
fn routes_open_linked_leaves_once() {
    let walls: Vec<Point> = (7..=14).flat_map(|y| [p(9, y), p(11, y)]).collect();
    let mut w = yard(p(10, 9), &walls, true, "trunk", East);
    let goal = p(10, 12);
    let route = w.walking_route(goal).unwrap();
    assert_eq!(route.steps, [South; 4]);
    assert_eq!(route.squares, [p(10, 9), p(10, 10), p(10, 11), p(10, 12)]);
    // 100 to open, then (2 + 8), (8 + 8) and (8 + 2) halves of 50.
    assert_eq!(route.moves, 100 + 250 + 400 + 250);
    let start = w.elapsed_moves();
    let mut opened = 0;
    for (step, square) in route.steps.iter().zip(&route.squares) {
        opened += usize::from(w.apply(Action::Step(*step)) == Outcome::Opened);
        assert_eq!(w.player(), *square);
    }
    assert_eq!((opened, w.player()), (1, goal));
    assert_eq!(w.elapsed_moves() - start, route.moves);
    resume_walled(&w, &walls);

    // Blocked for good: no route through, and the key refuses.
    let mut w = yard(p(10, 9), &walls, true, "drum_last", East);
    assert_eq!(w.foothold(p(10, 10)), None);
    assert!(
        w.walking_route(goal).is_some(),
        "it can be opened, not passed"
    );
    assert_eq!(w.apply(Action::Open(South)), Outcome::Opened);
    assert_eq!(w.foothold(p(10, 10)), None);
}

/// A door that breaks leaves nobody trapped: the game saves, the square can
/// be left, and nobody can enter it again. Why: the drum behind the broken
/// door decides now.
#[test]
fn a_broken_door_traps_nobody() {
    let mut w = yard(p(10, 11), &[], true, "drum_first", East);
    assert_eq!(w.apply(Action::Open(North)), Outcome::Opened);
    assert_eq!(w.apply(Action::Step(North)), Outcome::Moved);
    let door = w
        .vehicle(1)
        .unwrap()
        .parts
        .iter()
        .position(|p| p.part == "t_glass")
        .unwrap();
    w.damage_vehicle_part(1, door, DamageType::True, 500)
        .unwrap();
    assert_eq!(w.foothold(w.player()), None);
    let mut w = resume(&w);
    assert_eq!(w.apply(Action::Step(South)), Outcome::Moved);
    refused(&mut w, Action::Step(North));
}

/// Under the roof of a parked bus fire is two levels weaker and smoke and
/// webs do not reach the survivor; a seal keeps every field off. An open door
/// without a roof does not count as cover. Why: BN treats a survivor on a
/// boardable square as aboard.
#[test]
fn standing_in_a_vehicle_has_the_roof_rules() {
    // The survivor starts on (2, 2), beside the vehicle at `at`, and walks
    // south onto it `steps` times.
    let exposed = |car: &str, at: Point, steps: usize| {
        let mut w = ground(p(2, 2), &[]);
        w.enable_wave(Wave::CURRENT).unwrap();
        w.enable_injuries().unwrap();
        w.enable_combat().unwrap();
        w.enable_ranged().unwrap();
        w.enable_senses(Calendar::default()).unwrap();
        w.enable_mobility(0).unwrap();
        w.enable_environment(Calendar::default(), 9).unwrap();
        w.enable_thermoregulation().unwrap();
        w.enable_hazard_fields().unwrap();
        w.enable_web_fields().unwrap();
        w.enable_vehicles(garage(), Calendar::default()).unwrap();
        w.spawn_vehicle(car, at, East, 0).unwrap();
        for _ in 0..steps {
            if w.apply(Action::Step(South)) != Outcome::Moved {
                panic!("cannot enter {car}");
            }
        }
        w
    };
    let lay = |w: &mut World<'_>, fields: &[FieldKind]| {
        for &field in fields {
            w.add_field(w.player(), field, 2).unwrap();
        }
    };
    let harmful = [FieldKind::Fire, FieldKind::Smoke, FieldKind::Web];
    let mut w = exposed("bus", p(2, 4), 0);
    lay(&mut w, &harmful);
    assert_eq!(w.contact_intensity(FieldKind::Fire), 2);
    assert_eq!(w.contact_intensity(FieldKind::Web), 2);
    // On the open solid door: a roof, but the open side is no cover.
    let mut w = exposed("bus", p(2, 4), 0);
    assert_eq!(w.apply(Action::Open(South)), Outcome::Opened);
    assert_eq!(w.apply(Action::Step(South)), Outcome::Moved);
    lay(&mut w, &harmful);
    assert_eq!(w.contact_intensity(FieldKind::Web), 0);
    assert_eq!(w.contact_intensity(FieldKind::Fire), 1);
    assert_eq!(w.contact_intensity(FieldKind::Smoke), 2);
    // On the bench all four sides are covered once the doors are closed.
    assert_eq!(w.apply(Action::Step(South)), Outcome::Moved);
    assert_eq!(w.apply(Action::Close(North)), Outcome::Closed);
    lay(&mut w, &harmful);
    assert_eq!(w.contact_intensity(FieldKind::Fire), 0);
    assert_eq!(w.contact_intensity(FieldKind::Smoke), 0);
    let mut w = exposed("sealed", p(2, 3), 1);
    lay(&mut w, &[FieldKind::Acid, FieldKind::Fire]);
    assert_eq!(w.contact_intensity(FieldKind::Acid), 0);
    assert_eq!(w.contact_intensity(FieldKind::Fire), 0);
}

/// A game without the rules keeps every vehicle square shut and writes no
/// open state. Why: released campaigns must replay and save the same bytes.
/// How: the door keys and a step on a game without a wave.
#[test]
fn an_earlier_campaign_does_not_change() {
    let mut old = yard(p(10, 12), &[], false, "bus", East);
    assert_eq!(old.foothold(p(10, 10)), None);
    for action in [Action::Open(North), Action::Step(North)] {
        refused(&mut old, action);
    }
    assert!(!String::from_utf8(bytes(&old)).unwrap().contains("\"open\""));
}

/// A save cannot smuggle in an open part: not on a part that is no door, and
/// not into an earlier campaign. Why: only the check of the open state stands
/// between a forged save and the rules. How: edit a real save and compare the
/// reason of each refusal.
#[test]
fn a_forged_open_state_is_refused() {
    let reason = |fresh: &mut World<'_>, saved: &Value| {
        let saved = serde_json::from_value(saved.clone()).unwrap();
        let error = fresh.restore_snapshot(&saved, |_| unreachable!());
        format!("{:#}", error.err().unwrap())
    };
    let mut w = bus(p(10, 12));
    assert_eq!(w.apply(Action::Open(North)), Outcome::Opened);
    let saved: Value = serde_json::from_slice(&bytes(&w)).unwrap();

    let forged = saved.to_string().replacen(
        r#""part":"t_frame""#,
        r#""part":"t_frame","systems":{"open":true}"#,
        1,
    );
    let mut fresh = bus(p(2, 2));
    let error = reason(&mut fresh, &serde_json::from_str(&forged).unwrap());
    assert!(
        error.contains("only a door or a curtain can stand open"),
        "{error}"
    );

    for release in [None, Some("0.207.0"), Some("0.208.0"), Some("0.209.0")] {
        let earlier = || {
            let mut w = ground(p(10, 12), &[]);
            if let Some(release) = release {
                w.enable_wave(Wave::of_release(release).unwrap()).unwrap();
            }
            w.enable_vehicles(garage(), Calendar::default()).unwrap();
            w
        };
        let mut own = earlier();
        own.spawn_vehicle("bus", p(10, 10), East, 0).unwrap();
        // The save of that campaign loads, the open door in it does not.
        let mut forged: Value = serde_json::from_slice(&bytes(&own)).unwrap();
        earlier()
            .restore_snapshot(
                &serde_json::from_value(forged.clone()).unwrap(),
                |_| unreachable!(),
            )
            .unwrap();
        forged["vehicles"] = saved["vehicles"].clone();
        assert_ne!(forged["vehicles"], Value::Null);
        let error = reason(&mut earlier(), &forged);
        assert!(
            error.contains("vehicle state open needs the rules of wave"),
            "{release:?}: {error}"
        );
    }
}

/// A closed door, an open one, one with a drum installed after it and a free
/// mount, each in a corridor without a way round: the foothold, the step, the
/// door key, the route and the restore of the survivor and of a resident say
/// the same. Why: they must share one passability rule. How: the vehicle of a
/// saved game is moved under each of the two to try the restore.
#[test]
fn route_key_and_restore_agree_about_every_kind_of_square() {
    let people = CommunityCatalog::from_json(
        &json!([
            {"type":"faction","id":"camp","name":"camp","likes_u":2,"respects_u":1},
            {"type":"npc_class","id":"helper","name":"helper","job_description":"guard"},
            {"type":"npc","id":"friend","name_suffix":"friend","class":"helper","faction":"camp"}
        ])
        .to_string(),
    )
    .unwrap();
    let walls: Vec<Point> = (0..24).flat_map(|y| [p(9, y), p(11, y)]).collect();
    let (from, square, goal) = (p(10, 9), p(10, 10), p(10, 12));
    // The vehicle, its origin with the mount on `square`, whether the door is
    // opened first and whether one can then stand there.
    for (car, origin, open, stands) in [
        ("porch", p(10, 9), false, false),
        ("porch", p(10, 9), true, true),
        ("drum_last", p(10, 10), true, false),
        ("sealed", p(10, 10), false, true),
    ] {
        let game = || {
            let mut w = ground(from, &walls);
            w.enable_wave(Wave::CURRENT).unwrap();
            w.enable_vehicles(garage(), Calendar::default()).unwrap();
            w.enable_community(&people).unwrap();
            w.spawn_npc("friend", p(10, 20)).unwrap();
            w
        };
        let car_there = |w: &mut World<'static>| {
            w.spawn_vehicle(car, origin, East, 0).unwrap();
        };

        let mut w = game();
        car_there(&mut w);
        let door = w.vehicle_door(square);
        let route = w.walking_route(goal).map(|r| r.squares);
        // A closed door is passed after one step that opens it.
        assert_eq!(
            route,
            match (car, door) {
                ("drum_last", _) => None,
                (_, Some(false)) => Some(vec![from, square, p(10, 11), goal]),
                _ => Some(vec![square, p(10, 11), goal]),
            },
            "{car} closed"
        );
        let key = if door.is_some() {
            Outcome::Opened
        } else {
            Outcome::Blocked
        };
        if open || door.is_none() {
            assert_eq!(w.apply(Action::Open(South)), key, "{car}");
            assert_eq!(
                w.walking_route(goal).map(|r| r.squares),
                stands.then(|| vec![square, p(10, 11), goal]),
                "{car} open"
            );
        }
        assert_eq!(w.foothold(square).is_some(), stands, "{car}");
        if stands {
            assert_eq!(w.apply(Action::Step(South)), Outcome::Moved, "{car}");
        } else if open {
            refused(&mut w, Action::Step(South));
        } else {
            assert_eq!(w.apply(Action::Step(South)), Outcome::Opened, "{car}");
            assert_eq!(w.player(), from);
        }

        // The same square under the survivor and under the resident.
        for resident in [false, true] {
            let mut w = game();
            // The vehicle of this save is away from both.
            w.spawn_vehicle(car, p(3, origin.y), East, 0).unwrap();
            if open {
                let mut near = game();
                car_there(&mut near);
                assert_eq!(near.apply(Action::Open(South)), Outcome::Opened);
                let near: Value = serde_json::from_slice(&bytes(&near)).unwrap();
                let mut saved: Value = serde_json::from_slice(&bytes(&w)).unwrap();
                let parts = "/vehicles/vehicles/0/parts";
                *saved.pointer_mut(parts).unwrap() = near.pointer(parts).unwrap().clone();
                w = game();
                w.spawn_vehicle(car, p(3, origin.y), East, 0).unwrap();
                w.restore_snapshot(&serde_json::from_value(saved).unwrap(), |_| unreachable!())
                    .unwrap();
            }
            let at = if resident { p(10, 20) } else { from };
            // Where the origin has to be for the mount to lie on `at`.
            let under = p(at.x, at.y - (square.y - origin.y));
            let mut saved: Value = serde_json::from_slice(&bytes(&w)).unwrap();
            let moved = saved.pointer_mut("/vehicles/vehicles/0/origin").unwrap();
            *moved = serde_json::to_value(under).unwrap();
            let mut fresh = game();
            fresh.spawn_vehicle(car, p(3, origin.y), East, 0).unwrap();
            let loaded =
                fresh.restore_snapshot(&serde_json::from_value(saved).unwrap(), |_| unreachable!());
            match loaded {
                Ok(()) => assert!(stands, "{car} {resident}: loaded"),
                Err(error) => {
                    let reason = if resident {
                        "invalid or obstructed mount"
                    } else {
                        "vehicle overlaps player"
                    };
                    let error = format!("{error:#}");
                    assert!(!stands && error.contains(reason), "{car}: {error}");
                }
            }
        }
    }
}

/// Taking the open door off a drum would shut the survivor in, so the work is
/// refused. Why: nobody may be trapped by work on a vehicle.
#[test]
fn work_shuts_nobody_in() {
    let mut w = yard(p(10, 11), &[], true, "hinged", East);
    assert_eq!(w.apply(Action::Open(North)), Outcome::Opened);
    assert_eq!(w.apply(Action::Step(North)), Outcome::Moved);
    let door = w
        .vehicle(1)
        .unwrap()
        .parts
        .iter()
        .position(|p| p.part == "t_hinged")
        .unwrap();
    let before = bytes(&w);
    let refusal = w
        .vehicle_work(
            1,
            VehicleWork::Remove(door),
            data().recipe_catalog().unwrap(),
            &Default::default(),
        )
        .unwrap_err();
    assert_eq!(refusal.to_string(), "someone is standing there");
    assert_eq!(bytes(&w), before);
}

/// A rider opens and closes a door only if his animal can work one, and never
/// rides into a vehicle. A pig has MOUNTABLE_DOORS in BN's data, a horse does
/// not. Why: BN lets a rider use the door keys only with that flag.
#[test]
fn riders_work_doors_with_the_right_animal() {
    for (animal, opens) in [("mon_pig", true), ("mon_horse", false)] {
        let save = rider_save(animal);
        let mut w = save.build_nearby(data()).unwrap();
        w.import_bn_save(&save).unwrap();
        w.enable_wave(Wave::CURRENT).unwrap();
        w.enable_mobility(0).unwrap();
        w.enable_environment(save.calendar(), 9).unwrap();
        w.enable_thermoregulation().unwrap();
        w.enable_hazard_fields().unwrap();
        w.enable_web_fields().unwrap();
        w.enable_animal_mounts(save.base_height().unwrap()).unwrap();
        w.enable_vehicles(data().vehicle_catalog().unwrap(), save.calendar())
            .unwrap();
        w.mount_animal(East).unwrap();
        let at = w.player();
        // BN's `car` has its left door one mount north of the driver.
        let door = p(at.x, at.y + 1);
        w.spawn_vehicle("car", p(at.x, at.y + 2), East, 0).unwrap();
        if !opens {
            assert_eq!(
                w.door_refusal(at, door, true),
                Some(DoorRefusal::Riding),
                "{animal}"
            );
            refused(&mut w, Action::Open(South));
            refused(&mut w, Action::Step(South));
            continue;
        }
        assert_eq!(w.apply(Action::Open(South)), Outcome::Opened);
        assert_eq!(w.foothold(door), Some(8));
        refused(&mut w, Action::Step(South));
        assert_eq!(w.apply(Action::Close(South)), Outcome::Closed);
    }
}

/// A BN save of a survivor beside a saddled animal on a floor.
fn rider_save(animal: &str) -> BnSave {
    static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let dir = std::env::temp_dir().join(format!(
        "crt vehicle_access {} {}",
        std::process::id(),
        NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("maps/-1.-1.0")).unwrap();
    let write = |file: &str, row: Value| {
        fs::write(dir.join(file), format!("# version 30\n{row}")).unwrap();
    };
    write(
        "test.sav",
        json!({"turn":43200,"player":{
            "id":7,"name":"Scout","abs_pos":[-7,-7,0],"str_max":8,"dex_max":8,"int_max":8,
            "per_max":8,"stamina":8000,"skills":{"survival":4}
        },"active_monsters":[{"typeid":animal,"friendly":-1,"pos_abs":[-6,-7,0],"hp":40}]}),
    );
    fs::write(
        dir.join("maps/-1.-1.0/-1.-1.0.map"),
        json!([{"version":30,"coordinates":[-1,-1,0],"terrain":[["t_floor",144]]}]).to_string(),
    )
    .unwrap();
    let save = BnSave::load_world(&dir.join("test.sav"), data()).unwrap();
    fs::remove_dir_all(&dir).unwrap();
    save
}

/// A blow at a door motor lands on the closed door of its mount, a broken one
/// too, and on the motor once the door is open. Why: BN's `vehicle::damage`
/// lets the closed door shield its motor.
#[test]
fn a_closed_door_takes_the_blow_at_its_motor() {
    let car = || yard(p(10, 9), &[], true, "motored", East);
    let hp = |w: &World<'_>| {
        let parts = &w.vehicle(1).unwrap().parts;
        (parts[1].hp, parts[2].hp)
    };
    let blow = |w: &mut World<'_>, amount| {
        w.damage_vehicle_part(1, 2, DamageType::Bash, amount)
            .unwrap();
    };
    let mut w = car();
    for _ in 0..2 {
        blow(&mut w, 500);
        assert_eq!(hp(&w), (0, 100));
    }
    let mut w = car();
    assert_eq!(w.apply(Action::Open(South)), Outcome::Opened);
    blow(&mut w, 500);
    assert_eq!(hp(&w), (100, 0));
}

/// A route that only opens a door on its first step is planned also at the
/// edge of the map. Why: the price check followed the directions and not the
/// squares, and stepped off the map.
#[test]
fn a_route_through_a_door_at_the_edge_is_planned() {
    let mut w = ground(p(1, 10), &[]);
    w.enable_wave(Wave::CURRENT).unwrap();
    w.enable_mobility(0).unwrap();
    w.enable_vehicles(garage(), Calendar::default()).unwrap();
    w.spawn_vehicle("porch", p(0, 9), East, 0).unwrap();
    let route = w.walking_route(p(0, 10)).unwrap();
    assert_eq!(route.squares, [p(1, 10), p(0, 10)]);
}

/// A square that the caller avoids stays shut although a vehicle stands on
/// it. Why: the vehicle squares were written over the avoided ones.
#[test]
fn an_avoided_vehicle_square_stays_avoided() {
    let walls: Vec<Point> = (0..24).flat_map(|y| [p(9, y), p(11, y)]).collect();
    let w = yard(p(10, 9), &walls, true, "trunk", East);
    let goal = p(10, 12);
    assert!(w.walking_route(goal).is_some());
    assert_eq!(w.walking_route_avoiding(goal, Some(p(10, 10))), None);
}

/// A save that names an unknown part on the mount under the survivor is
/// refused. Why: the check of the square read all parts before their ids.
#[test]
fn an_unknown_part_is_refused_and_does_not_panic() {
    let mut w = bus(p(10, 12));
    w.apply(Action::Open(North));
    for step in [North, North] {
        assert_eq!(w.apply(Action::Step(step)), Outcome::Moved);
    }
    let text = String::from_utf8(bytes(&w))
        .unwrap()
        .replacen("\"t_roof\"", "\"t_nope\"", 1);
    let error = restore(&serde_json::from_str(&text).unwrap())
        .err()
        .unwrap();
    assert!(
        format!("{error:#}").contains("unknown vehicle part"),
        "{error:#}"
    );
}

/// The broken door that let the survivor onto a drum cannot be taken off.
/// Why: without it the save of that game would not load.
#[test]
fn work_keeps_the_broken_door_that_let_somebody_in() {
    let mut w = yard(p(10, 11), &[], true, "hinged", East);
    assert_eq!(w.apply(Action::Open(North)), Outcome::Opened);
    assert_eq!(w.apply(Action::Step(North)), Outcome::Moved);
    let door = w
        .vehicle(1)
        .unwrap()
        .parts
        .iter()
        .position(|p| p.part == "t_hinged")
        .unwrap();
    w.damage_vehicle_part(1, door, DamageType::True, 500)
        .unwrap();
    assert_eq!(w.foothold(w.player()), None);
    let refusal = w
        .vehicle_work(
            1,
            VehicleWork::Remove(door),
            data().recipe_catalog().unwrap(),
            &Default::default(),
        )
        .unwrap_err();
    assert_eq!(refusal.to_string(), "someone is standing there");
    resume(&w);
}

/// Nothing is picked up through the wall of a slanted vehicle. Why: BN leaves
/// such a square out of what is nearby.
#[test]
fn nothing_is_picked_up_through_a_slanted_wall() {
    for (facing, outcome) in [(SouthEast, false), (East, true)] {
        let mut w = yard(p(10, 12), &[], true, "corner", facing);
        if facing == East {
            w = yard(p(10, 12), &[], true, "boards", SouthEast);
        }
        let item = w.place_single_by_id(p(11, 10), "spear_wood").unwrap();
        assert_eq!(w.apply(Action::Step(North)), Outcome::Moved);
        assert_eq!(w.player(), p(10, 11));
        assert_eq!(
            matches!(w.apply(Action::Pickup(item)), Outcome::PickedUp(_)),
            outcome,
            "{facing:?}"
        );
    }
}

/// A mounted survivor is never restored onto a vehicle square. Why: play and
/// BN let nobody ride into a vehicle.
#[test]
fn a_saved_rider_on_a_vehicle_is_refused() {
    let save = rider_save("mon_pig");
    let start = || {
        let mut w = save.build_nearby(data()).unwrap();
        w.import_bn_save(&save).unwrap();
        w.enable_wave(Wave::CURRENT).unwrap();
        w.enable_mobility(0).unwrap();
        w.enable_environment(save.calendar(), 9).unwrap();
        w.enable_thermoregulation().unwrap();
        w.enable_hazard_fields().unwrap();
        w.enable_web_fields().unwrap();
        w.enable_animal_mounts(save.base_height().unwrap()).unwrap();
        w.enable_vehicles(data().vehicle_catalog().unwrap(), save.calendar())
            .unwrap();
        w
    };
    let mut w = start();
    w.mount_animal(East).unwrap();
    // Ride away from the square where BN saved the animal.
    assert_eq!(w.apply(Action::Step(West)), Outcome::Moved);
    let at = w.player();
    // The driver's seat of BN's `car` is its origin.
    w.spawn_vehicle("car", p(at.x, at.y + 2), East, 0).unwrap();
    let mut saved: Value = serde_json::from_slice(&bytes(&w)).unwrap();
    let load = |saved: &Value| {
        let mut fresh = start();
        fresh.restore_snapshot(
            &serde_json::from_value(saved.clone()).unwrap(),
            |_| unreachable!(),
        )
    };
    load(&saved).unwrap();
    let origin = serde_json::to_value(p(at.x, at.y + 2)).unwrap();
    let here = serde_json::to_value(at).unwrap();
    let text = saved.to_string().replace(
        &format!("\"origin\":{origin}"),
        &format!("\"origin\":{here}"),
    );
    assert_ne!(text, saved.to_string());
    saved = serde_json::from_str(&text).unwrap();
    let error = load(&saved).err().unwrap();
    assert!(
        format!("{error:#}").contains("vehicle overlaps player"),
        "{error:#}"
    );
}

/// On foot in a car in shallow water the survivor stays dry. Why: BN counts
/// whoever stands on a boardable part as aboard, out of the water.
#[test]
fn a_boardable_square_keeps_the_feet_dry() {
    let wetness = |steps: usize| {
        let spec: MapSpec = serde_json::from_value(
            json!({"rows":vec![".".repeat(24); 24],"fill_ter":"t_water_sh","terrain":{}}),
        )
        .unwrap();
        let mut w = World::new(spec.build(data()).unwrap(), p(10, 12)).unwrap();
        w.set_survivor(Survivor::new(data())).unwrap();
        w.enable_wave(Wave::CURRENT).unwrap();
        w.enable_injuries().unwrap();
        w.enable_combat().unwrap();
        w.enable_ranged().unwrap();
        w.enable_senses(Calendar::default()).unwrap();
        w.enable_mobility(0).unwrap();
        w.enable_environment(Calendar::default(), 9).unwrap();
        w.enable_thermoregulation().unwrap();
        w.enable_vehicles(garage(), Calendar::default()).unwrap();
        w.spawn_vehicle("bus", p(10, 10), East, 0).unwrap();
        if steps > 0 {
            assert_eq!(w.apply(Action::Open(North)), Outcome::Opened);
            for _ in 0..steps {
                assert_eq!(w.apply(Action::Step(North)), Outcome::Moved);
            }
        }
        for _ in 0..200 {
            w.apply(Action::Wait);
        }
        w.exposure().unwrap().wetness
    };
    // What got wet on the way in dries; outside it stays wet.
    assert!(wetness(2) < wetness(0), "{} {}", wetness(2), wetness(0));
}

/// A curtain closes from inside and a spear does not reach across a slanted
/// wall. Why: paths that no other test takes.
#[test]
fn a_curtain_from_inside_and_reach_across_a_wall() {
    let mut w = yard(p(10, 12), &[], true, "curtain_cab", East);
    assert_eq!(spent(&mut w, Action::Step(North), Outcome::Moved), 100);
    assert_eq!(spent(&mut w, Action::Open(North), Outcome::Opened), 100);
    assert!(!w.vehicle_opaque(p(10, 10)));
    assert_eq!(spent(&mut w, Action::Close(North), Outcome::Closed), 90);
    assert!(w.vehicle_opaque(p(10, 10)));

    let mut w = yard(p(10, 12), &[], true, "corner", SouthEast);
    let spear = w.place_single_by_id(p(10, 13), "spear_wood").unwrap();
    assert_eq!(w.apply(Action::Step(South)), Outcome::Moved);
    assert!(matches!(
        w.apply(Action::Pickup(spear)),
        Outcome::PickedUp(_)
    ));
    w.apply(Action::ToggleInstance(spear));
    assert_eq!(w.apply(Action::Step(North)), Outcome::Moved);
    assert_eq!(w.apply(Action::Step(North)), Outcome::Moved);
    assert_eq!(w.player(), p(10, 11));
    w.spawn_monster(p(12, 9), "mon_zombie").unwrap();
    assert_eq!(w.apply(Action::Reach(NorthEast)), Outcome::NoTarget);
}
