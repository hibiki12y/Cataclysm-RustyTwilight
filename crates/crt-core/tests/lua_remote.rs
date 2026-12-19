#![cfg(feature = "lua")]
//! Exercise the unmodified smart-house mapgen callback and item action.
use crt_core::{
    mods::ModIndex, Action, Calendar, Catalog, Direction, MapSpec, Outcome, Point, Survivor, World,
};
use serde_json::{json, Value};
use std::{path::Path, sync::OnceLock};

const MODS: [&str; 1] = ["smart_house_remote_mod"];
fn pt(x: u16) -> Point {
    Point { x, y: 0 }
}
fn house(charge: u32) -> World<'static> {
    house_at(charge, 0)
}

fn house_at(charge: u32, y: u16) -> World<'static> {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    let d = DATA.get_or_init(|| {
        ModIndex::discover(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/mods"))
            .unwrap()
            .resolve_existing(&MODS)
            .unwrap()
            .load_with_maps()
            .unwrap()
            .0
    });
    let mut row = ".CC..D..BG".to_string();
    row.push_str(&".".repeat(32));
    let mut rows = vec![".".repeat(42); usize::from(y)];
    rows.extend([row, ".".repeat(42)]);
    let spec: MapSpec = serde_json::from_value(json!({"rows":rows,"fill_ter":"t_floor",
        "terrain":{"C":"t_curtains","D":"t_door_metal_locked"},
        "furniture":{"B":"f_battery","G":"f_water_wheel_turbine"}}))
    .unwrap();
    let mut w = World::new(spec.build(d).unwrap(), Point { x: 0, y }).unwrap();
    w.set_survivor(Survivor::new(d)).unwrap();
    w.enable_settlement(Calendar::default()).unwrap();
    w.place_single_by_id(Point { x: 0, y: y + 1 }, "smart_house_remote")
        .unwrap();
    w.give_starting_item(d.item_kind("light_battery_cell").unwrap())
        .unwrap();
    w.set_initial_charge(2, charge).unwrap();
    let runtime = d.start_lua(&MODS).unwrap();
    assert!(!runtime.requires_vehicles());
    w.enable_lua(&runtime).unwrap();
    w
}
fn save(w: &World) -> Value {
    serde_json::to_value(w.snapshot().unwrap()).unwrap()
}
fn choose(w: &mut World, prefix: &str) -> i32 {
    let menu = w.lua_use_device(1, &[]).unwrap().unwrap();
    assert_eq!(menu.title, "Select endpoint");
    assert_eq!(menu.options.len(), 2);
    *menu
        .options
        .iter()
        .find(|(_, v)| v.0.starts_with(prefix))
        .unwrap()
        .0
}

/// With no grid there is no signal. After the turbine powers the house,
/// open a pair of curtains and raise the garage door across a save boundary.
#[test]
fn mapgen_binds_the_remote_and_spends_power_on_each_matching_tile() {
    let mut w = house(20);
    let empty = save(&w);
    assert!(w.lua_use_device(1, &[]).unwrap().is_none());
    assert!(w.lua_messages().any(|s| s.contains("No Signal")));
    assert_eq!(save(&w), empty);
    w.advance_time(30000).unwrap();
    let start = w.grid().unwrap().stored_kj;
    assert_eq!(start, 324);
    let first = choose(&mut w, "Open curtains");
    assert_eq!(choose(&mut w, "Open curtains"), first);
    w.lua_use_device(1, &[first]).unwrap();
    for x in [1, 2] {
        assert_eq!(w.map().at(pt(x)).unwrap().terrain.id, "t_window_domestic");
    }
    assert_eq!(w.grid().unwrap().stored_kj, start - 10);
    assert_eq!(w.battery(2).unwrap().charges, 19);
    let door = choose(&mut w, "Raise garage door");
    let mut copy = house(20);
    copy.restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(save(&copy), save(&w));
    assert_eq!(choose(&mut copy, "Raise garage door"), door);
    copy.lua_use_device(1, &[door]).unwrap();
    assert_eq!(
        copy.map().at(pt(5)).unwrap().terrain.id,
        "t_door_metal_locked_o"
    );
    assert_eq!(copy.grid().unwrap().stored_kj, start - 30);
    assert_eq!(copy.battery(2).unwrap().charges, 18);
    assert!(copy.lua_messages().any(|s| s.contains("beeps quietly")));
}

/// A selected endpoint cannot spend grid power without a cell. After pickup,
/// carrying the remote too far from its original building must also fail.
#[test]
fn a_discharged_or_out_of_range_remote_cannot_modify_the_grid() {
    let mut w = house(0);
    w.advance_time(30000).unwrap();
    let choice = choose(&mut w, "Open curtains");
    let before = save(&w);
    assert!(w.lua_use_device(1, &[choice]).is_err());
    assert_eq!(save(&w), before);
    assert_eq!(w.apply(Action::Step(Direction::South)), Outcome::Moved);
    for _ in 0..40 {
        assert_eq!(w.apply(Action::Step(Direction::East)), Outcome::Moved);
    }
    assert!(w.instance(1).unwrap().position.is_none());
    let before = save(&w);
    w.lua_use_device(1, &[]).unwrap();
    assert!(w.lua_messages().any(|s| s.contains("No Signal")));
    assert_eq!(save(&w), before);
}

const WEST: &str = "frontier/-1/0";

fn west(w: &World<'static>) -> World<'static> {
    let spec: MapSpec =
        serde_json::from_value(json!({"rows":vec![".".repeat(24); 24],"fill_ter":"t_floor"}))
            .unwrap();
    World::new(spec.build(w.map().catalog()).unwrap(), pt(0)).unwrap()
}

fn reopen(w: &World<'static>) -> World<'static> {
    let mut copy = house_at(20, 48);
    copy.link_lua_devices(None, None).unwrap();
    copy.restore_snapshot(&w.snapshot().unwrap(), |zone| {
        assert_eq!(zone, WEST);
        Ok(west(w))
    })
    .unwrap();
    assert_eq!(save(&copy), save(w));
    copy
}

/// Move a bound remote west across the map edge. Reload on both sides of
/// the command and verify the parked house alone pays for its two curtains.
#[test]
fn control_a_parked_house_from_the_next_region() {
    let mut w = house_at(20, 48);
    w.link_lua_devices(None, None).unwrap();
    w.advance_time(30000).unwrap();
    assert_eq!(w.apply(Action::Step(Direction::South)), Outcome::Moved);
    assert!(w.instance(1).unwrap().position.is_none());
    let point = Point { x: 1, y: 48 };
    let home = w
        .zone_map("valley")
        .unwrap()
        .at(point)
        .unwrap()
        .terrain
        .id
        .clone();
    w.enter_zone_at(WEST, Some(west(&w)), Point { x: 23, y: 12 })
        .unwrap();
    let mut w = reopen(&w);
    let before = save(&w);
    let open = choose(&mut w, "Open curtains");
    assert_eq!(before, save(&w));
    let prior = w.clone();
    w.lua_use_device(1, &[open]).unwrap();
    assert_eq!(
        prior
            .zone_map("valley")
            .unwrap()
            .at(point)
            .unwrap()
            .terrain
            .id,
        home
    );
    assert_eq!(w.active_zone(), WEST);
    assert_eq!(w.grid().unwrap().stored_kj, 0);
    assert_eq!(w.battery(2).unwrap().charges, 19);
    let mut w = reopen(&w);
    assert_eq!(
        w.zone_map("valley").unwrap().at(point).unwrap().terrain.id,
        "t_window_domestic"
    );
    w.enter_zone("valley", None).unwrap();
    assert_eq!(w.grid().unwrap().stored_kj, 314);
}

/// Lua computes range from the registered house, even when both maps
/// have a valid square with the same local coordinates.
#[test]
fn remote_out_of_range_across_a_boundary_does_not_use_charges() {
    let mut w = house_at(20, 48);
    w.link_lua_devices(None, None).unwrap();
    w.advance_time(30000).unwrap();
    assert_eq!(w.apply(Action::Step(Direction::South)), Outcome::Moved);
    w.enter_zone_at(WEST, Some(west(&w)), Point { x: 0, y: 12 })
        .unwrap();
    let mut w = reopen(&w);
    let before = save(&w);
    assert!(w.lua_use_device(1, &[]).unwrap().is_none());
    assert!(w.lua_messages().any(|msg| msg.contains("No Signal")));
    assert_eq!(save(&w), before);
}
