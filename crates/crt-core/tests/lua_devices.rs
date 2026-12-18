#![cfg(feature = "lua")]
//! Real deployables run the shipped BN actions and save hooks.
use crt_core::{
    mods::ModIndex, Action, BodyPart, Calendar, Catalog, Direction, MapSpec, Outcome, Point,
    Survivor, World,
};
use serde_json::{json, Value};
use std::{path::Path, sync::OnceLock};

const MODS: [&str; 2] = ["resurrection_tech", "teleportation_tech"];
fn pt(x: u16) -> Point {
    Point { x, y: 0 }
}
fn game(active: bool) -> World<'static> {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    let d = DATA.get_or_init(|| {
        ModIndex::discover(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/mods"))
            .unwrap()
            .resolve(&MODS)
            .unwrap()
            .load_with_maps()
            .unwrap()
            .0
    });
    let spec: MapSpec =
        serde_json::from_value(json!({"rows":[".".repeat(30)],"fill_ter":"t_floor"})).unwrap();
    let mut w = World::new(spec.build(d).unwrap(), pt(0)).unwrap();
    w.set_survivor(Survivor::new(d)).unwrap();
    w.enable_injuries().unwrap();
    w.enable_settlement(Calendar::default()).unwrap();
    for item in [
        "resurrection_anchor_undeployed",
        "teleporter_anchor_undeployed",
        "teleporter_station_undeployed",
    ] {
        w.place_single_by_id(pt(1), item).unwrap();
    }
    for item in ["teleporter_controller", "light_minus_battery_cell"] {
        w.give_starting_item(d.item_kind(item).unwrap()).unwrap();
    }
    w.set_initial_charge(5, 10).unwrap();
    if active {
        w.enable_lua(&d.start_lua(&MODS).unwrap()).unwrap();
    }
    w
}
fn save(w: &World) -> Value {
    serde_json::to_value(w.snapshot().unwrap()).unwrap()
}
fn resume(w: &World) -> World<'static> {
    let mut copy = game(true);
    copy.restore_snapshot(
        &serde_json::from_value(save(w)).unwrap(),
        |_| unreachable!(),
    )
    .unwrap();
    assert_eq!(save(&copy), save(w));
    copy
}
fn east(w: &mut World) {
    assert_eq!(w.apply(Action::Step(Direction::East)), Outcome::Moved);
}

/// Place the heavy device from a neighboring square. A real fatal hit after
/// restore must drop one carried item at the death site and heal all six parts.
#[test]
fn anchor_revives_after_reopening_and_leaves_inventory_behind() {
    let mut w = game(true);
    assert_eq!(w.lua_devices().len(), 4);
    w.lua_use_device(1, &[]).unwrap();
    assert!(w.instance(1).is_none());
    assert_eq!(
        w.map().at(pt(0)).unwrap().furniture.unwrap().id,
        "resurrection_anchor_deployed"
    );
    let placed = save(&w);
    w.lua_use_device(2, &[]).unwrap();
    assert!(w.lua_messages().any(|s| s.contains("existing furniture")));
    assert_eq!(save(&w), placed);
    east(&mut w);
    let mut copy = resume(&w);
    let before = copy.instances().filter(|it| it.position.is_none()).count();
    copy.injure(BodyPart::Head, 1000).unwrap();
    assert!(
        copy.lua_messages().any(|s| s.contains("Respawning Player")),
        "{:?}",
        copy.lua_messages().collect::<Vec<_>>()
    );
    assert_eq!(copy.player(), pt(0));
    assert!(copy.injuries().unwrap().parts().all(|(_, p)| p.hp == 10));
    assert_eq!(
        copy.instances().filter(|it| it.position.is_none()).count(),
        before - 1
    );
    assert_eq!(
        copy.instances()
            .filter(|it| it.position == Some(pt(1)))
            .count(),
        1
    );
    resume(&copy);
}

/// The remote must use actual OMT distance, passive station power and a real
/// battery. Stop at each original menu, restore, then confirm the final jump.
#[test]
fn teleport_charges_and_spends_across_an_omt_boundary() {
    let mut w = game(true);
    w.lua_use_device(2, &[]).unwrap();
    east(&mut w);
    w.lua_use_device(3, &[]).unwrap();
    for _ in 1..24 {
        east(&mut w);
    }
    assert_eq!(w.player(), pt(24));
    assert_eq!(w.battery(5).unwrap().charges, 10);
    let before = save(&w);
    let root = w.lua_use_device(4, &[]).unwrap().unwrap();
    assert_eq!(root.title, "Do what?");
    let targets = w.lua_use_device(4, &[1]).unwrap().unwrap();
    assert!(targets.options[&1].0.contains("Distance: 1"));
    assert!(w.lua_use_device(4, &[1, 1]).unwrap().is_none());
    assert!(w.lua_messages().any(|s| s.contains("enough charge")));
    assert_eq!(save(&w), before);
    w.advance_time(370_000).unwrap();
    let mut w = resume(&w);
    let ready = save(&w);
    let stations = w.lua_use_device(4, &[1, 1]).unwrap().unwrap();
    assert_eq!(stations.title, "Use which station?");
    assert_eq!(save(&w), ready);
    assert!(w.lua_use_device(4, &[1, 1, 2]).is_err());
    assert_eq!(save(&w), ready);
    w.lua_use_device(4, &[1, 1, 1]).unwrap();
    assert_eq!(w.player(), pt(0));
    assert_eq!(w.battery(5).unwrap().charges, 9);
    let mut copy = resume(&w);
    copy.lua_use_device(4, &[3]).unwrap();
    assert!(copy.lua_messages().any(|s| s.contains("Station: 1")));
    assert_eq!(copy.battery(5).unwrap().charges, 8);
}

/// A mod selected as data has no authority. An altered station position,
/// clock or charge must not reach a running world during load.
#[test]
fn device_data_needs_explicit_permission_and_cross_checked_furniture() {
    let mut inert = game(false);
    assert!(inert.lua_devices().is_empty());
    assert!(inert.lua_use_device(1, &[]).is_err());
    let mut w = game(true);
    w.lua_use_device(3, &[]).unwrap();
    let before = save(&w);
    for (field, value) in [
        ("pos", json!({"x":9,"y":0})),
        ("charge", json!(100)),
        ("updated", json!(5000)),
    ] {
        let mut bad = before.clone();
        let station = &mut bad["lua_storage"]["teleportation_tech"]["@devices"]["networks"]
            ["valley"]["stations"][0];
        assert!(station.is_object());
        station[field] = value;
        let mut fresh = game(true);
        let old = save(&fresh);
        assert!(fresh
            .restore_snapshot(&serde_json::from_value(bad).unwrap(), |_| unreachable!())
            .is_err());
        assert_eq!(save(&fresh), old);
    }
}
