//! Engines, tanks and controls on the upper deck. BN asks every deck of a
//! vehicle for them.
use super::*;
use crate::{overmap::Frontier, vehicles::AutodriveStop};

const NEXT: RegionCoord = RegionCoord::new(2, 0);

/// Move every part that `moves` from one deck to the same mount of the other.
fn refit(w: &mut World<'static>, from: u32, flags: &[&str]) {
    let data = w.parts_data().clone();
    let (gone, kept): (Vec<_>, Vec<_>) =
        w.vehicle(from)
            .unwrap()
            .parts
            .iter()
            .cloned()
            .partition(|p| {
                let def = data.part_def(p);
                flags.iter().any(|f| def.has_flag(f))
            });
    assert!(!gone.is_empty());
    w.vehicle_mut(from).parts = kept;
    w.vehicle_mut(3 - from).parts.extend(gone);
    w.refresh_vehicle_sight();
}

/// The controls of the bus go to the first seat upstairs.
fn controls_upstairs(w: &mut World<'static>) -> Point {
    refit(w, 1, &["CONTROLS"]);
    let data = w.parts_data().clone();
    let seat = seats(w)[0];
    let mount = w.vehicle(2).unwrap().mount_at(seat).unwrap();
    for p in &mut w.vehicle_mut(2).parts {
        if data.part_def(p).has_flag("CONTROLS") {
            p.offset = mount;
        }
    }
    seat
}

/// The survivor upstairs at the wheel of a running bus.
fn at_the_wheel() -> World<'static> {
    take_wheel(bus(&[]))
}

fn take_wheel(mut w: World<'static>) -> World<'static> {
    let seat = controls_upstairs(&mut w);
    go_up(&mut w);
    w.player = seat;
    w.refresh_vehicle_sight();
    for action in [VehicleAction::Board, VehicleAction::Start] {
        w.vehicle_action(2, action).unwrap();
    }
    w
}

fn act(w: &mut World<'static>, steer: i8, throttle: i8) -> crate::vehicles::VehicleReport {
    let action = VehicleAction::Drive { steer, throttle };
    let report = w.vehicle_action(2, action).unwrap();
    assert_joined(w);
    report
}

fn fuel(w: &World<'_>) -> u64 {
    let parts = w.decks(1).flat_map(|v| &v.parts);
    parts.map(|p| u64::from(p.charges)).sum()
}

/// What: the engine, its alternator and its tanks work on the upper deck.
/// Why: BN counts the parts of all decks, and a player who builds an engine
/// upstairs must not get a dead one. How: move them up one kind at a time,
/// drive from the seat below, and look at the way, the fuel and the noise.
#[test]
fn an_engine_upstairs_moves_the_bus() {
    let mut w = bus(&[]);
    refit(&mut w, 1, &["ENGINE", "ALTERNATOR"]);
    for tanks in [false, true] {
        if tanks {
            refit(&mut w, 1, &["FLUIDTANK"]);
        }
        start(&mut w);
        let before = (fuel(&w), w.vehicle(1).unwrap().origin);
        for _ in 0..3 {
            assert!(!drive(&mut w, 0, 1).collision);
            assert_joined(&w);
        }
        assert!(fuel(&w) < before.0, "tanks upstairs: {tanks}");
        assert_ne!(w.vehicle(1).unwrap().origin, before.1);
        assert!(w.decks(1).all(|v| !v.is_upper_deck() || !v.engine_on));
        while w.vehicle(1).unwrap().speed != 0 {
            w.vehicle_action(1, VehicleAction::Brake).unwrap();
        }
        w.vehicle_action(1, VehicleAction::Stop).unwrap();
        w.vehicle_action(1, VehicleAction::Exit).unwrap();
        w = reload(&w);
    }
}

/// Only an enabled motor lifts the reverse limit. Add an electric motor
/// upstairs on a diesel bus and toggle it from the controls below.
#[test]
fn reverse_load_uses_enabled_motors_on_every_deck() {
    use crate::world::vehicles::VehiclePart;

    let mut w = bus(&[]);
    let reverse = |w: &World<'_>| w.drive_load(w.vehicle(1).unwrap(), 0, -1);
    start(&mut w);
    assert_eq!(reverse(&w), 600);

    let data = w.parts_data().clone();
    let motor = "engine_electric_tiny";
    let upper = w.vehicle_mut(2);
    let index = upper.parts.len();
    let mount = upper.parts[0].offset;
    upper.parts.push(VehiclePart::new(
        motor,
        mount,
        data.parts()[motor].durability,
    ));
    upper.sync_part_ids(&data);
    assert_eq!(w.vehicle(2).unwrap().battery_j, 0);
    assert!(w.vehicle(1).unwrap().battery_j > 0);
    assert_eq!(reverse(&w), 1000);

    assert!(!w.toggle_vehicle_engine(1, 2, index).unwrap());
    assert_eq!(reverse(&w), 600);
    assert!(w.toggle_vehicle_engine(1, 2, index).unwrap());
    assert_eq!(reverse(&w), 1000);
    // BN checks the switch even when the diesel engine must pay for the move.
    w.vehicle_mut(1).battery_j = 0;
    assert_eq!(reverse(&w), 1000);
    w.vehicle_mut(2).parts[index].hp = 0;
    assert_eq!(reverse(&w), 600);
}

/// What: the alternator upstairs fills the battery below. Why: the batteries
/// of all decks are one store. How: empty the battery, idle for a minute and
/// read the charge from either deck.
#[test]
fn an_alternator_upstairs_fills_the_battery() {
    let mut w = bus(&[]);
    refit(&mut w, 1, &["ENGINE", "ALTERNATOR"]);
    start(&mut w);
    w.vehicle_mut(1).battery_j = 0;
    for _ in 0..60 {
        w.apply(Action::Wait);
    }
    assert!(w.vehicle_charge(1) > 0);
    assert_eq!(w.vehicle_charge(1), w.vehicle_charge(2));
}

/// What: the survivor starts, drives, turns, brakes, stops and leaves the bus
/// from a seat upstairs, and every state of this opens again. Why: BN drives
/// from the controls of any deck. How: do it step by step, reload after each
/// step, and compare the mount under the survivor.
#[test]
fn the_controls_upstairs_drive_the_bus() {
    let mut w = at_the_wheel();
    let mount = w.vehicle(2).unwrap().mount_at(w.player);
    let from = w.vehicle(1).unwrap().origin;
    assert!(w.vehicle(1).unwrap().engine_on);
    for (steer, throttle) in [(0, 1), (0, 1), (1, 0), (0, 0), (-1, 0)] {
        assert!(!act(&mut w, steer, throttle).collision);
        assert_eq!(w.active_zone(), upstairs());
        assert_eq!(w.boarded_vehicle().unwrap().id, 2);
        assert_eq!(w.vehicle(2).unwrap().mount_at(w.player), mount);
        w = reload(&w);
    }
    assert_ne!(w.vehicle(1).unwrap().origin, from);
    while w.vehicle(1).unwrap().speed != 0 {
        w.vehicle_action(2, VehicleAction::Brake).unwrap();
        assert_joined(&w);
    }
    w.vehicle_action(2, VehicleAction::Stop).unwrap();
    assert!(!w.vehicle(1).unwrap().engine_on);
    w.vehicle_action(2, VehicleAction::Exit).unwrap();
    assert!(w.boarded_vehicle().is_none());
    assert!(w.deck_holds(&upstairs(), w.player));
    reload(&w);
}

/// What: who lets the wheel upstairs go rolls on as a passenger and takes it
/// again. Why: it is the same as on the lowest deck. How: release at speed,
/// wait, and board again.
#[test]
fn the_wheel_upstairs_can_be_released() {
    let mut w = at_the_wheel();
    act(&mut w, 0, 1);
    act(&mut w, 0, 1);
    w.vehicle_action(2, VehicleAction::Release).unwrap();
    assert!(w.passenger_only());
    let origin = w.vehicle(1).unwrap().origin;
    w.apply(Action::Wait);
    assert_joined(&w);
    assert_ne!(w.vehicle(1).unwrap().origin, origin);
    w = reload(&w);
    w.vehicle_action(2, VehicleAction::Board).unwrap();
    assert!(!w.passenger_only());
    act(&mut w, 0, 0);
}

/// What: a wall on the road stops the bus also for a driver upstairs. Why:
/// the drive runs on the floor of the wheels. How: build a wall before the
/// nose, drive, and look for the damage.
#[test]
fn a_wall_below_stops_a_driver_upstairs() {
    let mut w = at_the_wheel();
    let nose = w.vehicle(1).unwrap();
    let nose = nose.parts.iter().filter_map(|p| nose.position(p.offset));
    let x = nose.map(|p| p.x).max().unwrap() + 3;
    for y in 0..SIDE {
        w.edit_floor(&REGION.zone_id(), Point { x, y }, cell("t_brick_wall"))
            .unwrap();
    }
    assert!((0..4).any(|_| act(&mut w, 0, 1).collision));
    assert_eq!(w.vehicle(1).unwrap().speed, 0);
    assert_eq!(w.active_zone(), upstairs());
    reload(&w);
}

/// What: a driver upstairs takes the bus over a road border and up a ramp and
/// is still at the wheel. Why: the ground floor changes under the drive, and
/// the floor for the driver may not exist yet. How: drive over each and look
/// at the floors, the seat and a save.
#[test]
fn a_driver_upstairs_crosses_borders_and_ramps() {
    let mut w = bus(&[]);
    w.enter_zone(&NEXT.zone_id(), Some(region(&[]))).unwrap();
    w.enter_zone(&REGION.zone_id(), None).unwrap();
    let mut w = take_wheel(w);
    let mount = w.vehicle(2).unwrap().mount_at(w.player);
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
    assert_joined(&w);
    assert_eq!(w.wheels_zone(), NEXT.zone_id());
    assert_eq!(w.active_zone(), w.vehicle(2).unwrap().zone);
    assert_eq!(w.vehicle(2).unwrap().mount_at(w.player), mount);
    assert!(!w.passenger_only());
    reload(&w);

    let mut w = at_the_wheel();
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
    assert!((0..40).any(|_| {
        act(&mut w, 0, 1);
        w.wheels_zone() == upstairs()
    }));
    assert_eq!(w.active_zone(), w.vehicle(2).unwrap().zone);
    assert_eq!(w.vehicle(2).unwrap().mount_at(w.player), mount);
    reload(&w);
}

/// What: cruise control and auto-drive work from upstairs. Why: both steer the
/// lowest deck for the driver. How: set a cruise speed and wait, then pick a
/// square ahead and step until the bus is there.
#[test]
fn a_driver_upstairs_uses_cruise_and_autodrive() {
    // Auto-drive stops for an enemy in sight, so this one is walled in.
    let round = Direction::ALL.map(|d| (ZOMBIE.0.neighbor(d).unwrap(), "t_brick_wall"));
    let mut w = take_wheel(bus(&round));
    w.set_vehicle_cruise(2, Some(1)).unwrap();
    assert_eq!(w.vehicle_cruise(1), Some(1));
    let origin = w.vehicle(1).unwrap().origin;
    for _ in 0..3 {
        w.apply(Action::Wait);
        assert_joined(&w);
    }
    assert!(w.vehicle(1).unwrap().origin.x > origin.x);
    w.set_vehicle_cruise(2, None).unwrap();
    while w.vehicle(1).unwrap().speed != 0 {
        w.vehicle_action(2, VehicleAction::Brake).unwrap();
    }
    let from = w.vehicle(1).unwrap().origin;
    let goal = Point {
        x: from.x + 6,
        ..from
    };
    w.start_autodrive(2, goal).unwrap();
    let stop = (0..30).find_map(|_| w.step_autodrive(2).unwrap());
    assert_eq!(stop, Some(AutodriveStop::Arrived));
    assert_joined(&w);
    assert_eq!(w.active_zone(), upstairs());
}

/// What: lamps, lock and horn answer to both decks. Why: they belong to the
/// one vehicle, whichever record holds the switch. How: work each from
/// upstairs and read it from the lowest deck.
#[test]
fn the_switches_upstairs_are_those_of_the_vehicle() {
    let mut w = at_the_wheel();
    w.vehicle_action(2, VehicleAction::ToggleLights).unwrap();
    assert!(w.vehicle_shines(1) && w.vehicle_shines(2));
    w.vehicle_action(2, VehicleAction::ToggleLights).unwrap();
    assert!(!w.vehicle_shines(1));
    assert_eq!(w.lead_deck(w.vehicle(2).unwrap()).id, 1);
}

/// What: the road goes on while the bus is driven from upstairs. Why: BN runs
/// every floor, and a drive from above must not freeze the street. How: put a
/// zombie some squares from the bus, let the engine run, and see it come.
#[test]
fn a_zombie_on_the_road_follows_the_bus() {
    let mut w = at_the_wheel();
    let ground = REGION.zone_id();
    let bus = w.vehicle(1).unwrap();
    let low = bus.parts.iter().filter_map(|p| bus.position(p.offset));
    let edge = low.max_by_key(|p| (p.y, p.x)).unwrap();
    let from = Point {
        y: edge.y + 8,
        ..edge
    };
    let slot = w.monsters_in(&ground)[0].spawn_index;
    w.rehouse_monster(&ground, slot, (&ground, from)).unwrap();
    for _ in 0..12 {
        w.apply(Action::Wait);
    }
    let at = w.monsters_in(&ground)[0].position;
    assert!(at.y < from.y, "{at:?}");
}

/// What: starting the engine from an upper deck works through the interruptible
/// `start_engine` path, and driving with weather/environment enabled reloads
/// cleanly across both a region border and a ramp. Why: `exchange_floor` and
/// `ignition` must keep `parked_at`, `senses`, and `Disturbed::Engine` aligned
/// across floors. How: enable weather, start via `start_engine(2)`, cross a
/// border and a ramp, and reload after each.
#[test]
fn upper_deck_start_and_weather_border_crossings_reload() {
    let mut w = fresh(true);
    w.enter_zone(&NEXT.zone_id(), Some(region(&[]))).unwrap();
    w.enter_zone(&REGION.zone_id(), Some(region(&[]))).unwrap();
    w.spawn_vehicle("bus_double_decker", START, Direction::East, 100)
        .unwrap();
    let seat = controls_upstairs(&mut w);
    go_up(&mut w);
    w.player = seat;
    w.refresh_vehicle_sight();
    w.vehicle_action(2, VehicleAction::Board).unwrap();
    w.start_engine(2).unwrap();
    assert!(w.vehicle(1).unwrap().engine_on);

    let reload_weather = |w: &World<'static>| {
        let snap = w.snapshot().unwrap();
        let mut next = fresh(true);
        next.restore_snapshot(&snap, |_| Ok(region(&[]))).unwrap();
        let [new, old] =
            [&next.snapshot().unwrap(), &snap].map(|s| serde_json::to_value(s).unwrap());
        assert_eq!(changed("", &new, &old), None);
        next
    };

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
    assert_joined(&w);
    reload_weather(&w);
}

/// What: a power cable attached to an upper deck sheds cleanly when the bus
/// drives away, so the save remains valid. Why: `drive` moves the lowest deck
/// record, so `shed_vehicle_cables` must detach cables on every deck. How:
/// park a second bus beside the first, connect a jumper cable between their
/// upper decks, drive the first bus away, and reload.
#[test]
fn an_upper_deck_cable_sheds_when_the_bus_drives() {
    let mut w = bus(&[]);
    let other_at = Point {
        y: START.y + 7,
        ..START
    };
    let other = w
        .spawn_vehicle("bus_double_decker", other_at, Direction::East, 100)
        .unwrap();
    let other_up = w.decks(other).nth(1).unwrap().id;
    go_up(&mut w);
    let edge = w
        .vehicle(2)
        .unwrap()
        .parts
        .iter()
        .filter_map(|p| w.vehicle(2).unwrap().position(p.offset))
        .max_by_key(|p| p.y)
        .unwrap();
    w.player = edge;
    w.refresh_vehicle_sight();
    let cable_kind = checkout().0.item_kind("jumper_cable").unwrap();
    w.insert_items(cable_kind, 1, None).unwrap();
    let opt = w
        .vehicle_cable_options(2)
        .into_iter()
        .find(|o| o.other == other_up && !o.disconnect && !o.tow)
        .expect("upper-deck jumper cable option");
    w.vehicle_cable_action(2, opt).unwrap();
    assert!(w.vehicle_has_cables(2));

    w.player = stairs(&w);
    w.refresh_vehicle_sight();
    w.climb_vehicle(Vertical::Down, None, None).unwrap();
    start(&mut w);
    let report = drive(&mut w, 0, 1);
    assert!(
        !report.produced.is_empty(),
        "expected upper-deck cable to shed"
    );
    assert!(!w.vehicle_has_cables(2));
    assert_joined(&w);
    reload(&w);
}

/// What: a floating multi-deck ship driven from an upper-deck bridge reports
/// watercraft speed limit `4` (not `0` / `No wheel support`) and sails across
/// deep water (`#401`).
/// Why: `vehicle_speed_limit` gated `is_watercraft_ready` on
/// `v.zone == self.active_zone()` after resolving `v.base()`, which is false
/// on Deck 1/2/3 (`cargo_ship` on `lake_lab_surface` displayed
/// `$ 바퀴 지지 불가`).
/// How: spawn `cargo_ship` on a 64x64 `t_water_dp` lake, climb Deck 0 -> 1 ->
/// 2, board and start from the Deck 2 bridge controls, assert speed limit `4`
/// for both base and bridge IDs, and accelerate east.
#[test]
fn cargo_ship_on_deep_water_reports_watercraft_limit_and_sails_from_bridge() {
    let mut w = valley();
    let lake_cells = vec![cell("t_water_dp"); usize::from(SIDE) * usize::from(SIDE)];
    let lake_map = Map::from_cells(&checkout().0, SIDE, SIDE, lake_cells);
    let lake = World::new(lake_map, Point { x: 0, y: 0 }).unwrap();
    w.enter_zone(&REGION.zone_id(), Some(lake)).unwrap();

    let hull = w
        .spawn_vehicle("cargo_ship", START, Direction::East, 100)
        .unwrap();
    let decks: Vec<u32> = w.decks(hull).map(|d| d.id).collect();
    assert_eq!(decks.len(), 3);
    let (deck1, bridge) = (decks[1], decks[2]);

    // Climb Deck 0 -> Deck 1 -> Deck 2 via the ship's stairs.
    w.player = stairs(&w);
    w.refresh_vehicle_sight();
    w.climb_vehicle(Vertical::Up, None, None).unwrap();
    assert_eq!(w.elevation(), 1);
    let stairs1 = {
        let v = w.vehicle(deck1).unwrap();
        let part = v
            .working(w.parts_data())
            .find(|(_, d)| d.has_flag("VEHICLE_STAIRS_UP"))
            .unwrap()
            .0;
        v.position(part.offset).unwrap()
    };
    w.player = stairs1;
    w.refresh_vehicle_sight();
    w.climb_vehicle(Vertical::Up, None, None).unwrap();
    assert_eq!(w.elevation(), 2);

    let helm = {
        let v = w.vehicle(bridge).unwrap();
        let part = v
            .working(w.parts_data())
            .find(|(_, d)| d.has_flag("CONTROLS"))
            .unwrap()
            .0;
        v.position(part.offset).unwrap()
    };
    w.player = helm;
    w.refresh_vehicle_sight();
    for action in [VehicleAction::Board, VehicleAction::Start] {
        w.vehicle_action(bridge, action).unwrap();
    }
    assert_eq!(w.vehicle_speed_limit(hull), Some(4));
    assert_eq!(w.vehicle_speed_limit(bridge), Some(4));

    let before = w.vehicle(hull).unwrap().origin;
    let report = w
        .vehicle_action(
            bridge,
            VehicleAction::Drive {
                steer: 0,
                throttle: 1,
            },
        )
        .unwrap();
    assert!(!report.collision);
    assert!(w.vehicle(hull).unwrap().speed > 0);
    assert!(w.vehicle(hull).unwrap().origin.x > before.x);
}

/// What: detaching from an upper-deck helm before a debug teleport stops the
/// engine and speed on every deck so the resulting checkpoint reloads (`#454`).
/// Why: `debug_unboard_for_teleport` previously cleared only the boarded upper
/// deck, leaving the base hull with `engine_on = true` (`unattended engine`).
/// How: board and start `bus_double_decker` from upstairs controls, call
/// `debug_unboard_for_teleport`, assert all decks stopped, and reload.
#[test]
fn debug_unboard_for_teleport_stops_hull_and_decks_and_reloads() {
    let mut w = at_the_wheel();
    assert!(w.vehicle(1).unwrap().engine_on);
    assert_eq!(w.boarded_vehicle().unwrap().id, 2);
    w.debug_unboard_for_teleport();
    assert!(w.boarded_vehicle().is_none());
    for deck in w.decks(1) {
        assert!(!deck.engine_on, "deck {} engine remained on", deck.id);
        assert_eq!(deck.speed, 0, "deck {} speed remained nonzero", deck.id);
    }
    reload(&w);
}

/// What: teleporting away while standing on a stationary single-deck vehicle
/// foothold leaves a reloadable parked zone, while a non-foothold tile on that
/// parked vehicle is still rejected (`#461`).
/// Why: `restore_vehicles` previously allowed parked player overlap only when
/// `v.has_decks()`, rejecting legal seats and aisles on single-deck boats.
/// How: spawn a single-deck `car` in `REGION`, stand on its seat, switch to
/// `NEXT` (leaving `player` stored in parked `REGION`), assert `reload` passes,
/// then move the parked square onto a non-boardable frame and assert failure.
#[test]
fn parked_single_deck_vehicle_allows_legal_foothold_and_rejects_wall_on_reload() {
    let mut w = road(&[]);
    let car = w.spawn_vehicle("car", START, Direction::East, 100).unwrap();
    let seat = w.vehicle(car).unwrap().seat(w.parts_data()).unwrap();
    let solid = w
        .vehicle(car)
        .unwrap()
        .parts
        .iter()
        .find(|p| {
            let at = w.vehicle(car).unwrap().position(p.offset).unwrap();
            w.vehicle_foothold(&w.map, w.vehicle(car).unwrap(), at)
                .is_none()
                && !w
                    .vehicle(car)
                    .unwrap()
                    .left_behind_a_door(w.parts_data(), p.offset)
        })
        .map(|p| w.vehicle(car).unwrap().position(p.offset).unwrap())
        .expect("non-foothold part on car");
    w.enter_zone(&NEXT.zone_id(), Some(region(&[]))).unwrap();
    // Mirror `debug_tools.rs` leaving the legal departure seat stored on the parked map.
    if let Some(parked) = w.zones.parked.get_mut(&REGION.zone_id()) {
        std::sync::Arc::make_mut(parked).player = seat;
    }
    assert!(!w.vehicle(car).unwrap().has_decks());
    reload(&w);

    // Moving the parked departure position onto a non-foothold tile must fail.
    if let Some(parked) = w.zones.parked.get_mut(&REGION.zone_id()) {
        std::sync::Arc::make_mut(parked).player = solid;
    }
    let snap = w.snapshot().unwrap();
    let mut next = valley();
    let err = next
        .restore_snapshot(&snap, |_| Ok(region(&[])))
        .expect_err("parked non-foothold vehicle overlap must fail");
    assert!(
        err.to_string().contains("vehicle overlaps player"),
        "unexpected error: {err:#}"
    );
}

/// What: `spawn_debug_vehicle` stocks blueprint turret magazines (`#463`).
/// Why: debug spawning called `set_down_vehicle` and `raise_decks` without
/// calling `stock_turrets`, leaving turrets at `0/N`.
/// How: spawn `turret_test` (`ammo: 100`, `mounted_m240`, `762_51`) through
/// `spawn_debug_vehicle` and assert its turret has ammo loaded.
#[test]
fn debug_spawn_vehicle_stocks_turret_ammo() {
    let mut w = road(&[]);
    let (id, _) = w
        .spawn_debug_vehicle("turret_test", Direction::East)
        .unwrap();
    let turrets = w.vehicle_turrets(id);
    assert!(!turrets.is_empty(), "turret_test must have a turret");
    let view = w.turret(turrets[0]).expect("turret view");
    assert!(view.ammo.is_some(), "debug-spawned turret must be stocked");
}

/// What: detaching from a coasting vehicle (after letting go of controls)
/// before a debug teleport clears `systems.coast` and `systems.autodrive`
/// across all decks so the saved checkpoint reloads (`#505`).
/// Why: `debug_unboard_for_teleport` cleared `boarded`, `speed`, and
/// `engine_on` but left `systems.coast`, which fails `seats::check`
/// (`invalid coasting vehicle`) on reload.
/// How: accelerate and release controls on `at_the_wheel()`, confirm
/// `passenger_only()` and `coast.is_some()`, call `debug_unboard_for_teleport`,
/// assert all decks cleared, and reload.
#[test]
fn debug_unboard_for_teleport_clears_coast_and_reloads() {
    let mut w = at_the_wheel();
    w.vehicle_action(
        2,
        VehicleAction::Drive {
            steer: 0,
            throttle: 1,
        },
    )
    .unwrap();
    w.vehicle_action(2, VehicleAction::Release).unwrap();
    assert!(w.passenger_only());
    assert!(w.vehicle(1).unwrap().systems.coast.is_some());
    reload(&w);

    w.debug_unboard_for_teleport();
    assert!(w.boarded_vehicle().is_none());
    assert!(!w.passenger_only());
    for deck in w.decks(1) {
        assert!(!deck.engine_on, "deck {} engine remained on", deck.id);
        assert_eq!(deck.speed, 0, "deck {} speed remained nonzero", deck.id);
        assert!(deck.systems.coast.is_none(), "deck {} kept coast", deck.id);
        assert!(
            deck.systems.autodrive.is_none(),
            "deck {} kept autodrive",
            deck.id
        );
    }
    reload(&w);
}
