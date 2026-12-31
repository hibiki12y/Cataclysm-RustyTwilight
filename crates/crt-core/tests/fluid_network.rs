//! Integration tests for `W15:network` multi-OMT fluid plumbing networks.

use crt_core::{Calendar, Catalog, FluidOmt, MapSpec, Point, Survivor, Wave, World};
use serde_json::json;
use std::path::Path;
use std::sync::OnceLock;

fn data() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
        Catalog::load_with_start_maps(&root).unwrap().0
    })
}

fn p(x: u16, y: u16) -> Point {
    Point { x, y }
}

fn world(wave: Wave, rows: Vec<String>) -> World<'static> {
    let spec: MapSpec = serde_json::from_value(json!({
        "rows": rows,
        "fill_ter": "t_dirt",
        "furniture": { "T": "f_standing_tank_plumbed" },
    }))
    .unwrap();
    let mut w = World::new(spec.build(data()).unwrap(), p(0, 0)).unwrap();
    w.enable_wave(wave).unwrap();
    w.set_survivor(Survivor::new(data())).unwrap();
    w.enable_settlement(Calendar::default()).unwrap();
    w
}

fn empty_rows(rows: usize, cols: usize) -> Vec<String> {
    let line = ".".repeat(cols);
    (0..rows).map(|_| line.clone()).collect()
}

/// Connecting neighboring 24x24 OMTs and vertical z-levels merges capacities
/// and stored volumes; disconnecting splits liquids by capacity ratio.
#[test]
fn connect_merge_and_split_across_omts_and_z() {
    // 48-wide map spans two adjacent 24x24 OMTs: (0, 0, 0) and (1, 0, 0).
    let mut rows = empty_rows(4, 48);
    let mut chars: Vec<char> = rows[1].chars().collect();
    chars[2] = 'T';
    chars[26] = 'T';
    chars[27] = 'T';
    rows[1] = chars.into_iter().collect();

    let mut w = world(Wave::CURRENT, rows.clone());
    let t1 = p(2, 1);
    let t2 = p(26, 1);

    let a: FluidOmt = w.fluid_omt_of(t1);
    let b: FluidOmt = w.fluid_omt_of(t2);
    assert_eq!(a, (0, 0, 0));
    assert_eq!(b, (1, 0, 0));

    // Reject diagonal / non-adjacent connections.
    assert!(w.fluid_add_connection(a, (1, 1, 0)).is_err());
    assert!(w.fluid_add_connection(a, (2, 0, 0)).is_err());

    // Vertical connection is allowed (|dz| == 1).
    let above: FluidOmt = (0, 0, 1);
    w.fluid_add_connection(a, above).unwrap();
    assert!(w.fluid_grid_at(a).contains(&above));
    w.fluid_remove_connection(a, above).unwrap();

    // Add 90 charges of water to OMT a (1 tank = 300 L), then connect to b (2 tanks = 600 L).
    let added = w.fluid_add_liquid_charges(a, "water", 90).unwrap();
    assert_eq!(added, 90);
    let before = w.fluid_storage_stats_at(a);
    assert_eq!(before.tank_count, 1);
    assert_eq!(before.capacity_ml, 300_000);

    w.fluid_add_connection(a, b).unwrap();
    // Duplicate connection is rejected.
    assert!(w.fluid_add_connection(a, b).is_err());

    let merged = w.fluid_storage_stats_at(a);
    assert_eq!(merged.tank_count, 3);
    assert_eq!(merged.capacity_ml, 900_000);
    assert_eq!(merged.stored_ml, before.stored_ml);

    // Round-trip through snapshot preserves links and merged storage.
    let snap = w.snapshot().unwrap();
    let mut copy = world(Wave::CURRENT, rows);
    copy.restore_snapshot(&snap, |_| unreachable!()).unwrap();
    assert_eq!(copy.fluid_storage_stats_at(b), merged);

    // Disconnect splits liquid 1/3 to a and 2/3 to b (rounding preserves total).
    copy.fluid_remove_connection(a, b).unwrap();
    let sa = copy.fluid_storage_stats_at(a);
    let sb = copy.fluid_storage_stats_at(b);
    assert_eq!(sa.stored_ml + sb.stored_ml, merged.stored_ml);
    let expected_a = (merged.stored_ml as f64 / 3.0).round() as u64;
    assert_eq!(sa.stored_ml, expected_a);

    // Drain everything and verify state returns to empty.
    let drained_a = copy.fluid_drain_liquid_charges(a, "water", 5000).unwrap();
    let drained_b = copy.fluid_drain_liquid_charges(b, "water", 5000).unwrap();
    assert!(drained_a > 0 && drained_b > 0);
    assert_eq!(copy.fluid_storage_stats_at(a).stored_ml, 0);
    assert_eq!(copy.fluid_storage_stats_at(b).stored_ml, 0);
}

/// Single-tank grids report contamination and taint `water_clean` into `water`;
/// multi-tank grids allow both to coexist separately.
#[test]
fn contamination_and_mixing_rules_match_bn() {
    let mut single_rows = empty_rows(4, 8);
    single_rows[1] = "..T.....".to_owned();
    let mut w = world(Wave::CURRENT, single_rows);
    let t1 = p(2, 1);
    let omt = w.fluid_omt_of(t1);

    w.fluid_add_liquid_charges(omt, "water_clean", 4).unwrap();
    assert!(w.fluid_would_contaminate(omt, "water"));
    assert!(!w.fluid_would_contaminate(omt, "water_clean"));

    // Adding dirty water to a single-tank grid taints the clean water.
    w.fluid_add_liquid_charges(omt, "water", 2).unwrap();
    let single = w.fluid_storage_stats_at(omt);
    assert!(!single.stored_by_type.contains_key("water_clean"));
    assert!(single.stored_by_type.get("water").copied().unwrap_or(0) > 0);

    // With a second tank in the grid, water and water_clean stay separate.
    let mut multi_rows = empty_rows(4, 8);
    multi_rows[1] = "..TT....".to_owned();
    let mut m = world(Wave::CURRENT, multi_rows);
    let mt = m.fluid_omt_of(t1);
    m.fluid_add_liquid_charges(mt, "water", 2).unwrap();
    m.fluid_add_liquid_charges(mt, "water_clean", 4).unwrap();
    assert!(!m.fluid_would_contaminate(mt, "water"));
    let multi = m.fluid_storage_stats_at(mt);
    assert!(multi.stored_by_type.contains_key("water"));
    assert!(multi.stored_by_type.contains_key("water_clean"));

    // Autofill assigns t1 to water and t2 to water_clean, refusing a conflict.
    let t2 = p(3, 1);
    assert_eq!(m.fluid_assigned_tank_liquid(t1), Some("water"));
    assert_eq!(m.fluid_assigned_tank_liquid(t2), Some("water_clean"));
    assert!(m.fluid_assign_tank_liquid(t1, "water_clean").is_err());

    // Manual tank assignment persists and can be cleared on a free tank.
    let mut fresh_rows = empty_rows(4, 8);
    fresh_rows[1] = "..TT....".to_owned();
    let mut f = world(Wave::CURRENT, fresh_rows);
    f.fluid_assign_tank_liquid(t1, "water_clean").unwrap();
    assert_eq!(f.fluid_assigned_tank_liquid(t1), Some("water_clean"));
    f.fluid_unassign_tank_liquid(t1).unwrap();
    assert_eq!(f.fluid_assigned_tank_liquid(t1), None);
}

/// Earlier waves reject fluid network API calls and snapshots containing
/// `fluid_networks`, and empty networks are omitted from snapshots.
#[test]
fn old_wave_gating_and_empty_state_omission() {
    let mut rows = empty_rows(4, 48);
    let mut chars: Vec<char> = rows[1].chars().collect();
    chars[2] = 'T';
    rows[1] = chars.into_iter().collect();

    let mut w = world(Wave::CURRENT, rows.clone());
    let snap_empty = w.snapshot().unwrap();
    let raw = serde_json::to_string(&snap_empty).unwrap();
    assert!(!raw.contains("fluid_networks"));

    let t1 = p(2, 1);
    let a = w.fluid_omt_of(t1);
    w.fluid_add_connection(a, (1, 0, 0)).unwrap();
    let snap = w.snapshot().unwrap();

    let mut old = world(Wave::of_release("0.209.0").unwrap(), rows.clone());
    assert!(old.fluid_add_connection(a, (1, 0, 0)).is_err());
    assert!(old.fluid_add_liquid_charges(a, "water", 1).is_err());
    assert!(old.restore_snapshot(&snap, |_| unreachable!()).is_err());

    // Tampered snapshot with extreme i32::MIN / i32::MAX edge is rejected cleanly without overflow.
    let mut tampered: serde_json::Value = serde_json::to_value(&snap).unwrap();
    tampered["settlement"]["fluid_networks"]["links"] =
        json!([[[i32::MIN, 0, 0], [i32::MAX, 0, 0]]]);
    let tampered_snap = serde_json::from_value(tampered).unwrap();
    let mut fresh = world(Wave::CURRENT, rows);
    assert!(fresh
        .restore_snapshot(&tampered_snap, |_| unreachable!())
        .is_err());
}

/// What: Wave 19 `VEH_FLUID_PUMP` pumps liquid directly from one vehicle tank
/// to another vehicle tank, from a vehicle tank into a plumbed fluid-grid tank,
/// and from a plumbed tank (`tank_fill`) into a vehicle tank, while `0.225.0`
/// keeps pumping disabled.
#[test]
fn vehicle_fluid_pumping_between_vehicles_and_grid_tanks() {
    use crt_core::{vehicles::FluidPumpDest, work::Order, work::Target, work::Worker, Direction};

    let mut rows = vec!["..............................".to_owned(); 24];
    rows[11].replace_range(12..13, "T");
    let spec: MapSpec = serde_json::from_value(json!({
        "rows": rows,
        "fill_ter": "t_pavement",
        "furniture": { "T": "f_standing_tank_plumbed" },
    }))
    .unwrap();
    let mut w = World::new(spec.build(data()).unwrap(), p(12, 12)).unwrap();
    w.enable_wave(Wave::CURRENT).unwrap();
    w.set_survivor(Survivor::new(data())).unwrap();
    w.enable_settlement(Calendar::default()).unwrap();
    w.enable_vehicles(data().vehicle_catalog().unwrap(), Calendar::default())
        .unwrap();
    w.enable_tank_liquids().unwrap();

    let src = w
        .spawn_vehicle("scooter", p(11, 12), Direction::North, 100)
        .unwrap();
    let dst = w
        .spawn_vehicle("scooter", p(13, 12), Direction::North, 0)
        .unwrap();
    let hose = data().item_kind("hose").unwrap();
    w.give_starting_item(hose).unwrap();
    let src_fuel = w
        .vehicle(src)
        .unwrap()
        .parts
        .iter()
        .position(|pt| pt.fuel.is_some() && pt.charges > 0)
        .unwrap();
    let liquid = w.vehicle(src).unwrap().parts[src_fuel]
        .fuel
        .clone()
        .unwrap();
    let before_src = w.vehicle(src).unwrap().parts[src_fuel].charges;
    assert!(before_src > 0);

    // Pump between vehicles.
    let v2v = w
        .vehicle_pump_options(src)
        .into_iter()
        .find(|o| matches!(o.dest, FluidPumpDest::Vehicle { vehicle, .. } if vehicle == dst))
        .expect("vehicle-to-vehicle pump option");
    let moved = v2v.available.min(5);
    let rep = w.vehicle_pump_action(src, v2v, moved).unwrap();
    assert_eq!(rep.transferred, u32::from(moved));
    assert_eq!(
        w.vehicle(src).unwrap().parts[src_fuel].charges,
        before_src - u32::from(moved)
    );

    // Pump water from a plumbed grid tank (`tank_fill`) into a nearby vehicle tank,
    // and pump back from vehicle tank to grid tank.
    let mut g = World::new(spec.build(data()).unwrap(), p(12, 12)).unwrap();
    g.enable_wave(Wave::CURRENT).unwrap();
    g.set_survivor(Survivor::new(data())).unwrap();
    g.enable_settlement(Calendar::default()).unwrap();
    g.enable_vehicles(data().vehicle_catalog().unwrap(), Calendar::default())
        .unwrap();
    g.enable_tank_liquids().unwrap();
    g.give_starting_item(hose).unwrap();
    let omt = g.fluid_omt_of(p(12, 11));
    g.fluid_assign_tank_liquid(p(12, 11), "water_clean")
        .unwrap();
    g.fluid_add_liquid_charges(omt, "water_clean", 40).unwrap();
    let rv = g
        .spawn_vehicle("rv", p(12, 14), Direction::East, 0)
        .unwrap();
    let pick = g
        .nearby_offers()
        .into_iter()
        .find(|o| o.job.id == "tank_fill" && o.order.pick.starts_with(&format!("veh/{rv}/")))
        .map(|o| o.order.pick)
        .expect("tank_fill must offer compatible nearby vehicle tank");
    let ord = Order {
        worker: Worker::Survivor,
        target: Target::Square(p(12, 11)),
        pick,
        tool: None,
        answer: crt_core::work::Answer::None,
    };
    let rep = g.start_work("tank_fill", ord, u32::MAX).unwrap();
    assert_eq!(rep.end, crt_core::work::WorkEnd::Finished);
    let v2g = g
        .vehicle_pump_options(rv)
        .into_iter()
        .find(|o| matches!(o.dest, FluidPumpDest::GridTank { at } if at == p(12, 11)))
        .expect("vehicle-to-grid pump option");
    let n = v2g.available.min(5);
    let pumped = g.vehicle_pump_action(rv, v2g, n).unwrap();
    assert_eq!(pumped.transferred, u32::from(n));

    // Confirm `liquid` variable was exercised and Wave 18 disables pumping.
    assert!(!liquid.is_empty());
    let mut old = World::new(spec.build(data()).unwrap(), p(12, 12)).unwrap();
    old.enable_wave(Wave::of_release("0.225.0").unwrap())
        .unwrap();
    old.set_survivor(Survivor::new(data())).unwrap();
    old.enable_vehicles(data().vehicle_catalog().unwrap(), Calendar::default())
        .unwrap();
    old.enable_tank_liquids().unwrap();
    let osrc = old
        .spawn_vehicle("scooter", p(11, 12), Direction::North, 100)
        .unwrap();
    old.give_starting_item(hose).unwrap();
    assert!(!old.vehicle_fluid_pump_enabled());
    assert!(old.vehicle_pump_options(osrc).is_empty());
}
