use super::{Coast, World};
use crate::{
    vehicles::VehicleAction::{Board, Drive, Release, Start},
    Direction::East,
    Point,
};

/// Rolls until the stop and returns the squares covered and the turns.
fn whole_way(speed: i8, wheels: f64) -> (u32, u32) {
    let mut coast = Coast::new(speed);
    let (mut squares, mut turns) = (0, 0);
    while let Some(n) = coast.roll(wheels) {
        squares += u32::from(n);
        turns += 1;
        assert!(turns < 1000);
    }
    (squares, turns)
}

/// Checks the loss per turn, the squares and the rest of a car (factor 1.0)
/// let go at four squares per turn, with numbers calculated from BN's
/// `slowdown` and `act_on_map`, so that the integer rule cannot drift.
#[test]
fn coast_follows_the_drag_of_bn() {
    let mut coast = Coast::new(4);
    assert_eq!(coast.velocity, 715);
    let rows = [
        (706, 3, 169_552),
        (697, 4, 151_288),
        (688, 4, 124_024),
        (679, 4, 87_760),
        (670, 4, 42_496),
        (661, 3, 167_048),
        (652, 4, 103_784),
        (643, 4, 31_520),
    ];
    for (velocity, squares, carry) in rows {
        assert_eq!(coast.roll(1.0), Some(squares));
        assert_eq!((coast.velocity, coast.carry), (velocity, carry));
    }
    assert_eq!(whole_way(4, 1.0), (167, 86));
    assert_eq!(whole_way(2, 1.0), (43, 44));
    assert_eq!(whole_way(1, 1.0), (10, 22));
    assert_eq!(whole_way(-2, 1.0), (43, 44));
    assert_eq!(whole_way(4, 0.375), (474, 235));
    assert_eq!(whole_way(4, 6.25), (25, 13));
    // Without a wheel it hardly moves at all.
    assert_eq!(whole_way(4, 50.0), (1, 1));
    assert_eq!(whole_way(2, 50.0), (0, 0));
}

/// Checks that taking over right after letting go gives the same speed back,
/// and that a slower vehicle never gains speed by it.
#[test]
fn a_new_driver_never_gains_speed() {
    for speed in -2..=4 {
        assert_eq!(Coast::new(speed).pedals(), speed);
        assert_eq!(
            Coast::new(speed).speed(),
            if speed == 0 { 0 } else { speed }
        );
    }
    let slower = Coast {
        velocity: 350,
        carry: 0,
    };
    assert_eq!((slower.speed(), slower.pedals()), (2, 1));
}

/// A nail board under a bicycle that nobody drives: the wheel breaks, the
/// news says that a trap went off, no wheel contact is left without a drive
/// report, and the save loads. Why: a checkpoint refuses such a contact.
#[test]
fn a_trap_under_a_coasting_wheel_is_news_and_loads() {
    let data = &crate::catalog::checkout::checkout().0;
    let cell = crate::Cell {
        terrain: data.terrain("t_pavement").unwrap(),
        furniture: None,
    };
    let trap = Point { x: 18, y: 10 };
    let initial = |place: bool| {
        let mut map = crate::Map::from_cells(data, 32, 32, vec![cell; 32 * 32]);
        if place {
            map.initial_traps.push(crate::TrapPlacement {
                position: trap,
                id: "tr_nailboard",
            });
        }
        let mut w = World::new(map, Point { x: 9, y: 9 }).unwrap();
        w.set_survivor(crate::Survivor::new(data)).unwrap();
        w.seed_combat(42);
        w.enable_wave(crate::Wave::CURRENT).unwrap();
        w.enable_injuries().unwrap();
        w.enable_combat().unwrap();
        w.enable_ranged().unwrap();
        w.enable_lifecycle(42).unwrap();
        w.enable_senses(crate::Calendar::default()).unwrap();
        w.enable_vehicles(data.vehicle_catalog().unwrap(), crate::Calendar::default())
            .unwrap();
        w.enable_traps(42).unwrap();
        w.enable_vehicle_hazards(42).unwrap();
        w
    };
    let mut w = initial(true);
    w.spawn_vehicle("bicycle", Point { x: 10, y: 10 }, East, 0)
        .unwrap();
    for action in [Board, Start] {
        w.vehicle_action(1, action).unwrap();
    }
    for throttle in [1, 1] {
        w.vehicle_action(1, Drive { steer: 0, throttle }).unwrap();
    }
    w.vehicle_action(1, Release).unwrap();
    assert!(w.wheel_hit().is_none());
    for _ in 0..10 {
        w.apply(crate::Action::Wait);
        if w.rolled().is_some_and(|news| news.mine) {
            break;
        }
    }
    assert!(w.rolled().unwrap().mine);
    assert!(w.wheel_hit().is_none());
    let v = w.vehicle(1).unwrap();
    assert_eq!((v.speed, v.engine_on), (0, false));
    let saved = serde_json::to_value(w.snapshot().unwrap()).unwrap();
    let mut restored = initial(true);
    restored
        .restore_snapshot(
            &serde_json::from_value(saved.clone()).unwrap(),
            |_| unreachable!(),
        )
        .unwrap();
    assert_eq!(
        serde_json::to_value(restored.snapshot().unwrap()).unwrap(),
        saved
    );
}

/// Checks: `field_teleport` on a coasting vehicle clears `coast`, unboards the
/// survivor, stops the vehicle, and produces a snapshot that restores cleanly.
/// Why: leaving `coast` set when `boarded` is cleared breaks `Coast::fits`
/// during restore (`seats.rs`).
/// How: start and drive a bicycle, release controls so it coasts, invoke
/// `field_teleport`, verify `boarded`/`coast`/`speed`/`engine_on`, and reload.
#[test]
fn teleport_from_coasting_vehicle_clears_coast_and_restores() {
    let data = crate::catalog::checkout::data();
    let initial = || {
        let rows = vec!["........................."; 25];
        let spec: crate::MapSpec =
            serde_json::from_value(serde_json::json!({ "rows": rows, "fill_ter": "t_floor" }))
                .unwrap();
        let mut w = World::new(spec.build(data).unwrap(), Point { x: 12, y: 12 }).unwrap();
        w.enable_wave(crate::Wave::CURRENT).unwrap();
        w.seed_combat(42);
        w.set_survivor(crate::Survivor::new(data)).unwrap();
        w.enable_injuries().unwrap();
        w.enable_combat().unwrap();
        w.enable_ranged().unwrap();
        w.enable_lifecycle(42).unwrap();
        w.enable_senses(crate::Calendar::default()).unwrap();
        w.enable_vehicles(data.vehicle_catalog().unwrap(), crate::Calendar::default())
            .unwrap();
        w.spawn_vehicle("bicycle", Point { x: 13, y: 13 }, East, 0)
            .unwrap();
        w
    };
    let mut w = initial();
    for action in [
        Board,
        Start,
        Drive {
            steer: 0,
            throttle: 1,
        },
        Release,
    ] {
        w.vehicle_action(1, action).unwrap();
    }
    assert!(w.passenger_only() && w.vehicle(1).unwrap().systems.coast.is_some());
    let before = w.player();
    let mut rng = crate::random::Random(42);
    w.field_teleport(
        &mut rng,
        w.elapsed_moves() / u64::from(crate::MOVES_PER_TURN),
    );
    assert_ne!(w.player(), before);
    assert!(w.boarded_vehicle().is_none());
    let v = w.vehicle(1).unwrap();
    assert_eq!((v.speed, v.engine_on, v.systems.coast), (0, false, None));
    let snap = w.snapshot().unwrap();
    let mut restored = initial();
    restored
        .restore_snapshot(&snap, |_| unreachable!())
        .unwrap();
    assert_eq!(restored.player(), w.player());
    assert!(restored.boarded_vehicle().is_none());
    assert!(restored.vehicle(1).unwrap().systems.coast.is_none());
}

/// What: `leave_vehicle_on_teleport` cancels active `autodrive` when
/// unboarding, and aborts cleanly (leaving driver and passenger unchanged) if
/// a passenger on a non-treadable seat has no free exit tile. Why: Pass 2
/// `#319` P1-1(b) (`seats.rs` left `autodrive` active and ignored `set_down`
/// errors). How: (a) start autodrive on a bicycle and teleport off, checking
/// `autodrive.is_none()` and snapshot restore; (b) surround a bicycle seat
/// holding a passenger on a non-treadable seat (`unwalkable`) and confirm
/// `leave_vehicle_on_teleport()` returns `false` with state intact.
#[test]
fn leave_vehicle_on_teleport_cancels_autodrive_and_aborts_stranded_passenger() {
    let data = crate::catalog::checkout::data();
    let initial = || {
        let rows = vec!["........................."; 25];
        let spec: crate::MapSpec =
            serde_json::from_value(serde_json::json!({ "rows": rows, "fill_ter": "t_floor" }))
                .unwrap();
        let mut w = World::new(spec.build(data).unwrap(), Point { x: 12, y: 11 }).unwrap();
        w.enable_wave(crate::Wave::CURRENT).unwrap();
        w.seed_combat(42);
        w.set_survivor(crate::Survivor::new(data)).unwrap();
        w.enable_injuries().unwrap();
        w.enable_combat().unwrap();
        w.enable_ranged().unwrap();
        w.enable_lifecycle(42).unwrap();
        w.enable_senses(crate::Calendar::default()).unwrap();
        w.enable_vehicles(data.vehicle_catalog().unwrap(), crate::Calendar::default())
            .unwrap();
        w.spawn_vehicle("bicycle", Point { x: 12, y: 12 }, East, 0)
            .unwrap();
        w
    };
    let mut w = initial();
    w.vehicle_action(1, Board).unwrap();
    w.vehicle_action(1, Start).unwrap();
    w.start_autodrive(1, Point { x: 20, y: 12 }).unwrap();
    assert!(w.vehicle(1).unwrap().systems.autodrive.is_some());
    assert!(w.leave_vehicle_on_teleport());
    assert!(w.boarded_vehicle().is_none());
    assert!(w.vehicle(1).unwrap().systems.autodrive.is_none());
    let snap = w.snapshot().unwrap();
    initial()
        .restore_snapshot(&snap, |_| unreachable!())
        .unwrap();

    // Boxed-in passenger on a non-treadable mount aborts teleport atomically.
    let mut w = {
        let rows = vec!["###########"; 11];
        let spec: crate::MapSpec = serde_json::from_value(serde_json::json!({
            "rows": rows,
            "fill_ter": "t_floor",
        }))
        .unwrap();
        let mut cw = World::new(spec.build(data).unwrap(), Point { x: 5, y: 3 }).unwrap();
        cw.enable_wave(crate::Wave::CURRENT).unwrap();
        cw.seed_combat(42);
        cw.set_survivor(crate::Survivor::new(data)).unwrap();
        cw.enable_injuries().unwrap();
        cw.enable_combat().unwrap();
        cw.enable_senses(crate::Calendar::default()).unwrap();
        cw.enable_vehicles(data.vehicle_catalog().unwrap(), crate::Calendar::default())
            .unwrap();
        let comm = crate::community::CommunityCatalog::from_json(
            &serde_json::json!([
                {"type":"npc_class","id":"pal","name":"pal","job_description":"test"},
                {"type":"faction","id":"your_followers","name":"followers","likes_u":0,"respects_u":0,"trusts_u":0,"known_by_u":true,"size":10,"power":10,"food_supply":{"rations":0},"wealth":0,"currency":"USD"},
                {"type":"npc","id":"pal","name_suffix":"pal","class":"pal","faction":"your_followers"}
            ])
            .to_string(),
        )
        .unwrap();
        cw.enable_community(&comm).unwrap();
        cw.spawn_vehicle("car", Point { x: 5, y: 5 }, East, 0)
            .unwrap();
        cw
    };
    w.vehicle_action(1, Board).unwrap();
    let (v, vdata) = (
        w.vehicle(1).unwrap().clone(),
        w.fleet.as_ref().unwrap().data.clone(),
    );
    let blocked_offset = v
        .parts
        .iter()
        .map(|p| p.offset)
        .find(|&off| v.tread(&vdata, off).is_none())
        .expect("car has a non-treadable mount");
    let blocked_pos = v.position(blocked_offset).unwrap();
    let npc_id = w.spawn_npc("pal", Point { x: 0, y: 0 }).unwrap();
    // Surround the entire car footprint with walls so `exit_square` fails.
    let wall = data.terrain("t_wall").unwrap();
    for y in 0..w.map.height() {
        for x in 0..w.map.width() {
            let p = Point { x, y };
            if !v.occupies(p) {
                if let Some(mut cell) = w.map.at(p) {
                    cell.terrain = wall;
                    w.map.rebuild_tile(p, cell);
                }
            }
        }
    }
    w.fleet
        .as_mut()
        .unwrap()
        .state
        .passengers
        .insert(npc_id, blocked_offset);
    w.npc_mut(npc_id).position = blocked_pos;
    assert!(w.boarded_vehicle().is_some());
    assert!(v.tread(&vdata, blocked_offset).is_none());
    assert!(
        w.exit_square(&v, blocked_pos).is_err(),
        "unexpected exit: {:?} player={:?} blocked={:?}",
        w.exit_square(&v, blocked_pos),
        w.player(),
        blocked_pos
    );
    assert!(!w.leave_vehicle_on_teleport());
    assert!(w.boarded_vehicle().is_some());
    assert!(w
        .fleet
        .as_ref()
        .unwrap()
        .state
        .passengers
        .contains_key(&npc_id));

    // Pre-VEH_ACCESS_DOORS (`!doors`): even a walkable seat cannot hold a
    // stranded passenger without a free exit, so teleport must abort cleanly.
    let mut old_w = {
        let rows = vec!["......."; 7];
        let spec: crate::MapSpec =
            serde_json::from_value(serde_json::json!({ "rows": rows, "fill_ter": "t_floor" }))
                .unwrap();
        let mut cw = World::new(spec.build(data).unwrap(), Point { x: 3, y: 2 }).unwrap();
        cw.set_survivor(crate::Survivor::new(data)).unwrap();
        cw.enable_injuries().unwrap();
        cw.enable_combat().unwrap();
        cw.enable_senses(crate::Calendar::default()).unwrap();
        cw.enable_vehicles(data.vehicle_catalog().unwrap(), crate::Calendar::default())
            .unwrap();
        let comm = crate::community::CommunityCatalog::from_json(
            &serde_json::json!([
                {"type":"npc_class","id":"pal","name":"pal","job_description":"test"},
                {"type":"faction","id":"your_followers","name":"followers","likes_u":0,"respects_u":0,"trusts_u":0,"known_by_u":true,"size":10,"power":10,"food_supply":{"rations":0},"wealth":0,"currency":"USD"},
                {"type":"npc","id":"pal","name_suffix":"pal","class":"pal","faction":"your_followers"}
            ])
            .to_string(),
        )
        .unwrap();
        cw.enable_community(&comm).unwrap();
        cw.spawn_vehicle("bicycle", Point { x: 3, y: 3 }, East, 0)
            .unwrap();
        cw
    };
    assert!(!old_w.in_wave(crate::world::gates::VEH_ACCESS_DOORS));
    old_w.vehicle_action(1, Board).unwrap();
    let old_v = old_w.vehicle(1).unwrap().clone();
    let old_vdata = old_w.fleet.as_ref().unwrap().data.clone();
    let seat_offset = [0, 0];
    assert!(old_v.tread(&old_vdata, seat_offset).is_some());
    let seat_pos = old_v.position(seat_offset).unwrap();
    let old_npc = old_w.spawn_npc("pal", Point { x: 0, y: 0 }).unwrap();
    let wall = data.terrain("t_wall").unwrap();
    for y in 0..old_w.map.height() {
        for x in 0..old_w.map.width() {
            let p = Point { x, y };
            if !old_v.occupies(p) {
                if let Some(mut cell) = old_w.map.at(p) {
                    cell.terrain = wall;
                    old_w.map.rebuild_tile(p, cell);
                }
            }
        }
    }
    old_w
        .fleet
        .as_mut()
        .unwrap()
        .state
        .passengers
        .insert(old_npc, seat_offset);
    old_w.npc_mut(old_npc).position = seat_pos;
    assert!(!old_w.leave_vehicle_on_teleport());
    assert!(old_w.boarded_vehicle().is_some());
    assert!(old_w
        .fleet
        .as_ref()
        .unwrap()
        .state
        .passengers
        .contains_key(&old_npc));
}

/// What: exiting a parked car with a hostile zombie blocking the north door
/// never teleports past the zombie or drops the player beside a hostile when
/// a clear exit exists, and fails cleanly when every door is blocked or
/// locked. Why: fixes `#414` where `exit_square` ignored reachability and
/// hostile adjacency, breaking distance ties toward north (`p.y` ascending).
/// Setup: east-facing `car` at `(10, 10)` on a 24x24 pavement map with a
/// `mon_zombie` on `door_front_left` `(10, 9)`.
#[test]
fn vehicle_exit_avoids_vaulting_over_zombies_and_prefers_safe_door() {
    let data = &crate::catalog::checkout::checkout().0;
    let pavement = crate::Cell {
        terrain: data.terrain("t_pavement").unwrap(),
        furniture: None,
    };
    let make = || {
        let map = crate::Map::from_cells(data, 24, 24, vec![pavement; 24 * 24]);
        let mut w = World::new(map, Point { x: 8, y: 8 }).unwrap();
        w.set_survivor(crate::Survivor::new(data)).unwrap();
        w.seed_combat(42);
        w.enable_wave(crate::Wave::CURRENT).unwrap();
        w.enable_injuries().unwrap();
        w.enable_combat().unwrap();
        w.enable_senses(crate::Calendar::default()).unwrap();
        w.enable_vehicles(data.vehicle_catalog().unwrap(), crate::Calendar::default())
            .unwrap();
        w.spawn_vehicle("car", Point { x: 10, y: 10 }, East, 0)
            .unwrap();
        let v = w.vehicle_mut(1);
        for p in &mut v.parts {
            if p.part.contains("door_") && p.offset[0] != -3 {
                p.systems.set_open(true);
            }
        }
        w.vehicle_action(1, Board).unwrap();
        w
    };

    // Case 1: zombie on open north door (10, 9) must not be vaulted to (10, 8),
    // nor should the player exit next to it via rear-left door.
    let mut w = make();
    let zombie = Point { x: 10, y: 9 };
    w.spawn_monster(Point { x: 2, y: 2 }, "mon_zombie").unwrap();
    w.zombies.last_mut().unwrap().position = zombie;
    w.vehicle_action(1, crate::vehicles::VehicleAction::Exit)
        .unwrap();
    let out = w.player();
    assert!(
        out.x.abs_diff(zombie.x).max(out.y.abs_diff(zombie.y)) > 1,
        "exited beside/over zombie at {zombie:?}: landed on {out:?}"
    );
    assert_ne!(out, Point { x: 10, y: 8 });

    // Case 1b: zombies on both north doors (10, 9) and (9, 9) force a clear
    // south exit (y >= 13).
    let mut north_blocked = make();
    for (k, pos) in [Point { x: 10, y: 9 }, Point { x: 9, y: 9 }]
        .into_iter()
        .enumerate()
    {
        north_blocked
            .spawn_monster(
                Point {
                    x: 2 + k as u16,
                    y: 2,
                },
                "mon_zombie",
            )
            .unwrap();
        north_blocked.zombies.last_mut().unwrap().position = pos;
    }
    north_blocked
        .vehicle_action(1, crate::vehicles::VehicleAction::Exit)
        .unwrap();
    assert!(
        north_blocked.player().y >= 13,
        "expected clear south exit, got {:?}",
        north_blocked.player()
    );

    // Case 2: all side doors occupied by zombies and trunk locked -> Err.
    let mut trapped = make();
    for (k, pos) in [
        Point { x: 10, y: 9 },
        Point { x: 9, y: 9 },
        Point { x: 10, y: 12 },
        Point { x: 9, y: 12 },
    ]
    .into_iter()
    .enumerate()
    {
        trapped
            .spawn_monster(
                Point {
                    x: 2 + k as u16,
                    y: 2,
                },
                "mon_zombie",
            )
            .unwrap();
        trapped.zombies.last_mut().unwrap().position = pos;
    }
    let v = trapped.vehicle_mut(1);
    for p in &mut v.parts {
        if p.offset[0] == -3 {
            p.systems.set_locked(true);
        }
    }
    assert!(
        trapped
            .vehicle_action(1, crate::vehicles::VehicleAction::Exit)
            .is_err(),
        "must not teleport over zombies or through locked doors"
    );
    assert!(trapped.boarded_vehicle().is_some());

    // Case 3: pre-VEH_SAFE_EXIT wave preserves legacy exit_square behavior.
    // On 0.245.0 `gates::OPEN` is 38, so rewind to 0.244.0 (wave 37).
    let mut legacy = make();
    legacy.wave = Some(crate::Wave::of_release("0.244.0").expect("0.244.0 wave"));
    legacy
        .spawn_monster(Point { x: 2, y: 2 }, "mon_zombie")
        .unwrap();
    legacy.zombies.last_mut().unwrap().position = Point { x: 10, y: 9 };
    legacy
        .vehicle_action(1, crate::vehicles::VehicleAction::Exit)
        .unwrap();
    assert_eq!(legacy.player(), Point { x: 10, y: 8 });
}
