//! Grid states that no BN fixture reaches through a player action.
use super::GridCable;
use crate::{
    catalog::checkout,
    map::{
        conditions::{ActiveTile, Conditions, TileState},
        NativeFloor,
    },
    world::settlement::Wiring,
    Calendar, Cell, Direction, Map, Point, Survivor, World,
};
use std::{collections::BTreeSet, sync::Arc};

const CONNECTOR: Point = Point { x: 2, y: 2 };

/// One overmap tile whose only furniture is a connector that lists a car. It
/// has no device at all.
fn connected() -> World<'static> {
    let data = checkout::data();
    let floor = Cell {
        terrain: data.terrain("t_floor").unwrap(),
        furniture: None,
    };
    let mut cells = vec![floor; 24 * 24];
    cells[2 * 24 + 2].furniture = data.furniture("f_cable_connector");
    let mut map = Map::from_cells(data, 24, 24, cells);
    map.native = Some(Arc::new(NativeFloor {
        origin: [0, 0, 0],
        saved: u128::MAX,
        connections: [0; 6],
        offsets: Default::default(),
        sky: Default::default(),
        sites: Default::default(),
    }));
    map.conditions = Some(Arc::new(Conditions {
        fields: vec![],
        batteries: vec![],
        devices: vec![ActiveTile {
            position: CONNECTOR,
            last: 0,
            state: TileState::Connector {
                vehicles: vec![[10, 10, 0]],
            },
        }],
    }));
    let mut w = World::new(map, Point { x: 20, y: 20 }).unwrap();
    w.set_survivor(Survivor::new(data)).unwrap();
    w.enable_settlement(Calendar::default()).unwrap();
    w.enable_senses(Calendar::default()).unwrap();
    w.enable_vehicles(data.vehicle_catalog().unwrap(), Calendar::default())
        .unwrap();
    w.enable_vehicle_assembly().unwrap();
    w.enable_vehicle_cables().unwrap();
    w.spawn_vehicle("car", Point { x: 10, y: 10 }, Direction::East, 0)
        .unwrap();
    w.import_grid_entries();
    let wiring = Wiring {
        nodes: BTreeSet::from([[0, 0, 0]]),
        links: vec![],
    };
    w.enable_native_networks(&wiring, BTreeSet::new()).unwrap();
    w
}

fn charge(w: &mut World<'_>, joules: u64) {
    w.fleet.as_mut().unwrap().state.vehicles[0].battery_j = joules;
}

/// What: a draw on a grid without any device takes the energy from the car.
/// Why: BN draws from connected vehicles also without a battery furniture,
/// and a Tesla trap or a smart remote can sit on such a grid. How: draw
/// 100 kJ as they do and read the car.
#[test]
fn a_grid_of_a_connector_alone_draws_from_its_car() {
    let mut w = connected();
    charge(&mut w, 500_000);
    assert_eq!(w.grid_at(CONNECTOR).unwrap().available_kj(), 500);
    w.draw_at(CONNECTOR, 100);
    assert_eq!(w.vehicle(1).unwrap().battery_j, 400_000);
}

/// What: the rest of a kJ in the cable can be spent. Why: the grid counts it
/// as available, so a draw must be able to get it. How: 99,600 J in the car
/// and 400 J in its cable make 100 kJ; draw all of them.
#[test]
fn the_rest_in_a_cable_pays_its_part() {
    let mut w = connected();
    let data = w.map().catalog();
    let spool = w
        .give_starting_item(data.item_kind("jumper_cable").unwrap())
        .unwrap();
    w.import_grid_cable(GridCable {
        vehicle: 1,
        mount: [0, 0],
        target: [2, 2, 0],
        item: spool,
        cable: "jumper_cable".into(),
        rank: 0,
        carry_j: 400,
    })
    .unwrap();
    charge(&mut w, 99_600);
    assert_eq!(w.grid_at(CONNECTOR).unwrap().available_kj(), 100);
    w.draw_at(CONNECTOR, 100);
    assert_eq!(w.vehicle(1).unwrap().battery_j, 0);
    assert_eq!(w.grid_cables()[0].carry_j, 0);
}

/// What: the last minute of the clock has no next grid minute. Why: the
/// computation of it must not overflow. How: run the grids up to the end of
/// the clock.
#[test]
fn the_end_of_the_clock_has_no_next_minute() {
    let mut w = connected();
    w.advance_linked_grids(u64::MAX - 100, u64::MAX);
}

/// The car of `connected` on a cable to its grid, with empty batteries and a
/// running reactor of ten fuel charges.
fn atomic() -> World<'static> {
    let mut w = connected();
    w.enable_wave(crate::Wave::CURRENT).unwrap();
    let kind = w.map().catalog().item_kind("jumper_cable").unwrap();
    let spool = w.give_starting_item(kind).unwrap();
    w.import_grid_cable(GridCable {
        vehicle: 1,
        mount: [0, 0],
        target: [2, 2, 0],
        item: spool,
        cable: "jumper_cable".into(),
        rank: 0,
        carry_j: 0,
    })
    .unwrap();
    charge(&mut w, 0);
    let v = &mut w.fleet.as_mut().unwrap().state.vehicles[0];
    let mut reactor = v.parts[0].clone();
    reactor.part = "minireactor".into();
    reactor.hp = 580;
    reactor.fuel = Some("plut_cell".into());
    reactor.charges = 10;
    reactor.systems.generator.on = true;
    v.parts.push(reactor);
    w
}

/// What: a reactor also works on a vehicle that a cable ties to a grid. Why:
/// BN's reactors ask for the missing energy of every cabled vehicle and grid.
/// How: 100 kW for five seconds fill the empty car with 500 kJ, which takes
/// five charges of 100 kJ, and the lamps stay on, because it pays them first.
#[test]
fn a_reactor_feeds_the_vehicles_of_its_grid() {
    let mut w = atomic();
    w.advance_vehicle_span(0, 500);
    let v = w.vehicle(1).unwrap();
    assert_eq!(v.battery_j, 500_000);
    assert_eq!(v.parts.last().unwrap().charges, 5);
    let mut w = atomic();
    w.fleet.as_mut().unwrap().state.vehicles[0].lights_on = true;
    w.advance_vehicle_span(0, 500);
    let v = w.vehicle(1).unwrap();
    assert!(v.lights_on);
    assert!((1..500_000).contains(&v.battery_j));
}
