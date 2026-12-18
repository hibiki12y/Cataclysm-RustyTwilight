//! Exercise physical battery cells through the same actions as the terminal.

use crt_core::{
    Action::{self, Charge, Discharge, Drop, Pickup, Step},
    BatteryState, Catalog, Direction, MapSpec, Outcome, Point, Survivor, World, ZombieStats,
};
use serde_json::json;

const HERE: Point = Point { x: 1, y: 1 };
const EAST: Point = Point { x: 2, y: 1 };

fn catalog() -> Catalog {
    Catalog::from_json(&json!([
        {"type":"terrain","id":"floor","name":"floor","symbol":".","move_cost":2,"flags":"TRANSPARENT"},
        {"type":"terrain","id":"sealed","copy-from":"floor","flags":"SEALED"},
        {"type":"MAGAZINE","id":"cell","ammo_type":"battery","capacity":100,
         "weight":"150 g","volume":"100 ml","flags":"RECHARGE"},
        {"type":"MAGAZINE","id":"disposable","copy-from":"cell","capacity":300,"count":300,"flags":[]},
        {"type":"MAGAZINE","id":"storage","copy-from":"cell","capacity":100000,"count":70000,"weight":"90 kg"},
        {"type":"MAGAZINE","id":"mag","ammo_type":"9mm","capacity":10}
    ]).to_string()).unwrap()
}

fn world(data: &Catalog) -> World<'_> {
    let spec: MapSpec = serde_json::from_value(json!({
        "rows":["..S.", "...."], "fill_ter":"floor", "terrain":{"S":"sealed"}
    }))
    .unwrap();
    World::new(spec.build(data).unwrap(), HERE).unwrap()
}

fn attempt(w: &mut World, action: Action, expected: Outcome) {
    let (id, amount, charge) = match action {
        Charge { id, amount } => (id, amount, true),
        Discharge { id, amount } => (id, amount, false),
        _ => unreachable!(),
    };
    let cells = |w: &World| {
        w.instances()
            .map(|item| (item, w.battery(item.id)))
            .collect::<Vec<_>>()
    };
    let before = cells(w);
    let load = w.load();
    let time = w.elapsed_moves();
    assert_eq!(
        w.battery_preview(id, amount, charge),
        expected,
        "{action:?}"
    );
    assert_eq!(w.apply(action), expected, "{action:?}");
    assert_eq!(w.load(), load);
    if !matches!(expected, Outcome::Charged(_) | Outcome::Discharged(_)) {
        assert_eq!(cells(w), before);
        assert_eq!(w.elapsed_moves(), time);
    }
}

/// Automatic pickup leaves all five copies together. Charge only the middle
/// id, drop it alongside a spare and recover both by different pickup paths.
#[test]
fn selected_cell_keeps_its_charge_when_dropped_and_recovered() {
    let data = catalog();
    let mut w = world(&data);
    let cell = data.item_kind("cell").unwrap();
    w.place_item(EAST, cell, 5).unwrap();
    w.set_charger(HERE).unwrap();
    assert_eq!(w.apply(Step(Direction::East)), Outcome::Moved);
    let original = w.instances().collect::<Vec<_>>();
    let levels = |w: &World| [1, 2, 3, 4, 5].map(|id| w.battery(id).unwrap().charges);
    assert_eq!((w.load().weight_mg, w.load().volume_ml), (750_000, 500));
    attempt(&mut w, Charge { id: 3, amount: 100 }, Outcome::Charged(100));
    assert_eq!(levels(&w), [0, 0, 100, 0, 0]);
    attempt(
        &mut w,
        Discharge { id: 3, amount: 40 },
        Outcome::Discharged(40),
    );
    assert_eq!(levels(&w), [0, 0, 60, 0, 0]);
    assert_eq!(w.elapsed_moves(), 300);
    for id in [3, 2] {
        assert_eq!(
            w.apply(Drop {
                id,
                count: 1,
                position: HERE
            }),
            Outcome::Dropped(cell)
        );
    }
    assert_eq!(w.items_at(HERE), [(cell, 2)]);
    assert_eq!(w.count(cell), 3);
    assert_eq!((w.load().weight_mg, w.load().volume_ml), (450_000, 300));
    assert_eq!(w.instance(3).unwrap().position, Some(HERE));
    assert_eq!(w.battery(3).unwrap().charges, 60);
    attempt(&mut w, Charge { id: 3, amount: 1 }, Outcome::Blocked);
    attempt(&mut w, Discharge { id: 3, amount: 1 }, Outcome::Blocked);
    assert_eq!(w.apply(Pickup(3)), Outcome::PickedUp(cell));
    assert_eq!(w.apply(Step(Direction::West)), Outcome::Moved);
    assert_eq!(w.instances().collect::<Vec<_>>(), original);
    assert_eq!(levels(&w), [0, 0, 60, 0, 0]);
    assert_eq!(w.count(cell), 5);
    assert_eq!(w.place_single_by_id(EAST, "cell").unwrap(), 6);
}

/// A sealed adjacent square and a distant station both prevent charging.
/// Walk to diagonal reach, then leave to verify that discharge works anywhere.
#[test]
fn charging_requires_a_reachable_station() {
    let data = catalog();
    let mut w = world(&data);
    let id = w.place_single_by_id(EAST, "cell").unwrap();
    w.apply(Pickup(id));
    let charge = Charge { id, amount: 20 };
    assert!(!w.near_charger());
    attempt(&mut w, charge, Outcome::NoCharger);
    for station in [Point { x: 2, y: 0 }, Point { x: 3, y: 0 }] {
        w.set_charger(station).unwrap();
        assert!(!w.near_charger());
        attempt(&mut w, charge, Outcome::NoCharger);
    }
    assert_eq!(w.apply(Step(Direction::East)), Outcome::Moved);
    assert!(w.near_charger());
    assert!(w.set_charger(Point { x: 4, y: 0 }).is_err());
    assert!(w.near_charger());
    attempt(&mut w, charge, Outcome::Charged(20));
    assert_eq!(w.apply(Step(Direction::West)), Outcome::Moved);
    attempt(&mut w, charge, Outcome::NoCharger);
    attempt(&mut w, Discharge { id, amount: 5 }, Outcome::Discharged(5));
    assert_eq!(w.battery(id).unwrap().charges, 15);
}

/// Distinguish missing ids, non-battery magazines and invalid amounts.
/// A discharged disposable cell remains in inventory but never accepts power.
#[test]
fn invalid_requests_are_free_and_disposable_cells_survive_discharge() {
    let data = catalog();
    let mut w = world(&data);
    w.set_charger(HERE).unwrap();
    for name in ["mag", "disposable", "cell"] {
        let id = w.place_single_by_id(EAST, name).unwrap();
        assert_eq!(
            w.apply(Pickup(id)),
            Outcome::PickedUp(data.item_kind(name).unwrap())
        );
    }
    for (id, amount, reason) in [
        (0, 1, Outcome::Blocked),
        (u64::MAX, 1, Outcome::Blocked),
        (1, 1, Outcome::NotBattery),
        (2, 0, Outcome::Blocked),
        (3, 0, Outcome::Blocked),
    ] {
        attempt(&mut w, Charge { id, amount }, reason);
        attempt(&mut w, Discharge { id, amount }, reason);
    }
    assert_eq!(w.battery(1), None);
    attempt(
        &mut w,
        Discharge { id: 3, amount: 1 },
        Outcome::BatteryEmpty,
    );
    let charge = Charge { id: 2, amount: 1 };
    let drain = Discharge {
        id: 2,
        amount: u32::MAX,
    };
    attempt(&mut w, charge, Outcome::NotRechargeable);
    attempt(&mut w, drain, Outcome::Discharged(300));
    attempt(&mut w, drain, Outcome::BatteryEmpty);
    attempt(&mut w, charge, Outcome::NotRechargeable);
    assert_eq!(
        w.battery(2),
        Some(BatteryState {
            capacity: 300,
            charges: 0,
            rechargeable: false
        })
    );
    assert_eq!(w.count(data.item_kind("disposable").unwrap()), 1);
    assert_eq!(w.elapsed_moves(), 400);
    assert_eq!(w.place_single_by_id(EAST, "cell").unwrap(), 4);
}

/// An oversized request must clamp before addition, even above u16 capacity.
/// The survivor carries twice the normal weight and pays 134 moves per action.
#[test]
fn large_transfers_clamp_to_space_and_charge_without_changing_mass() {
    let data = catalog();
    let mut w = world(&data);
    w.set_survivor(Survivor::new(&data)).unwrap();
    w.set_charger(EAST).unwrap();
    let id = w.place_single_by_id(EAST, "storage").unwrap();
    assert_eq!(w.apply(Step(Direction::East)), Outcome::Moved);
    assert_eq!(w.battery(id).unwrap().charges, 70_000);
    assert_eq!(w.load().weight_mg, 90_000_000);
    let charge = Charge {
        id,
        amount: u32::MAX,
    };
    let drain = Discharge {
        id,
        amount: u32::MAX,
    };
    let start = w.elapsed_moves();
    attempt(&mut w, charge, Outcome::Charged(30_000));
    assert_eq!(w.battery(id).unwrap().charges, 100_000);
    attempt(&mut w, charge, Outcome::BatteryFull);
    attempt(&mut w, drain, Outcome::Discharged(100_000));
    assert_eq!(w.battery(id).unwrap().charges, 0);
    attempt(&mut w, drain, Outcome::BatteryEmpty);
    assert_eq!(w.elapsed_moves() - start, 268);
}

/// A failed attempt gives an adjacent enemy no turn. A successful one
/// commits the new charge before retaliation, and death blocks further use.
#[test]
fn only_successful_transfers_advance_combat() {
    let data = catalog();
    let mut w = world(&data);
    let id = w.place_single_by_id(EAST, "cell").unwrap();
    w.apply(Pickup(id));
    w.spawn_zombie(
        EAST,
        ZombieStats {
            hp: 1,
            speed: 100,
            vision_night: 1,
            melee_dice: 100,
            melee_dice_sides: 1,
            attack_cost: 100,
        },
    )
    .unwrap();
    let charge = Charge { id, amount: 10 };
    attempt(&mut w, charge, Outcome::NoCharger);
    assert_eq!(w.hp(), 100);
    w.set_charger(HERE).unwrap();
    attempt(&mut w, charge, Outcome::Charged(10));
    assert_eq!(w.hp(), 0);
    attempt(&mut w, charge, Outcome::Blocked);
    attempt(&mut w, Discharge { id, amount: 1 }, Outcome::Blocked);
    assert_eq!(w.battery(id).unwrap().charges, 10);
}
