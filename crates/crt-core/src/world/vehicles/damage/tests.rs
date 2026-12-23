//! A blast on a vehicle that moves.
use super::*;
use crate::{catalog::checkout::data, Calendar, Cell, Direction, Map, Wave};

/// A wheel blast hits a moving car where the car was at that instant. The
/// cargo of a part that breaks then lies there, not at the parked pose.
#[test]
fn a_wheel_blast_spills_cargo_where_the_part_was_hit() {
    let data = data();
    let dirt = Cell {
        terrain: data.terrain("t_dirt").unwrap(),
        furniture: None,
    };
    let map = Map::from_cells(data, 30, 20, vec![dirt; 600]);
    let mut w = World::new(map, Point { x: 1, y: 1 }).unwrap();
    w.enable_wave(Wave::CURRENT).unwrap();
    w.enable_lifecycle(1).unwrap();
    w.set_survivor(crate::Survivor::new(data)).unwrap();
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_ranged().unwrap();
    w.enable_settlement(Calendar::default()).unwrap();
    let cars = data.vehicle_catalog().unwrap();
    w.enable_vehicles(cars, Calendar::default()).unwrap();
    w.spawn_vehicle("car", Point { x: 12, y: 8 }, Direction::East, 0)
        .unwrap();
    let parts = w.fleet.as_ref().unwrap().data.clone();
    let car = w.vehicles().next().unwrap();
    let (vehicle, part, parked) = car
        .parts
        .iter()
        .enumerate()
        .find(|(_, p)| parts.parts()[&p.part].flags.contains("CARGO"))
        .map(|(i, p)| (car.id, i, car.position(p.offset).unwrap()))
        .unwrap();
    let cargo = w.place_single_by_id(Point { x: 1, y: 2 }, "rock").unwrap();
    w.store_cargo(cargo).unwrap();
    let car = w.vehicle_mut(vehicle);
    car.cargo.push(cargo);
    car.cargo_parts.push(part);
    // The car rolled two squares further after the wheel set off the blast.
    let contact = Contact {
        vehicle,
        center: Point { x: 10, y: 10 },
        tire: Point { x: 12, y: 10 },
    };
    let hit = contact.place(parked).unwrap();
    assert_ne!(hit, parked);
    let mut rng = Random(1);
    for _ in 0..200 {
        w.blast_mount(hit, 1000, Some(contact), &mut rng);
    }
    assert_eq!(w.instance(cargo).unwrap().position, Some(hit));
}
