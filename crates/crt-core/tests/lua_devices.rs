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

const WEST: &str = "frontier/-1/0";
fn next_region(w: &World<'static>) -> World<'static> {
    let spec: MapSpec =
        serde_json::from_value(json!({"rows":[".".repeat(24)],"fill_ter":"t_floor"})).unwrap();
    World::new(spec.build(w.map().catalog()).unwrap(), pt(0)).unwrap()
}
fn reopen(w: &World<'static>) -> World<'static> {
    let mut copy = game(true);
    copy.link_lua_devices(None, None).unwrap();
    copy.restore_snapshot(&w.snapshot().unwrap(), |id| {
        assert_eq!(id, WEST);
        Ok(next_region(w))
    })
    .unwrap();
    assert_eq!(save(&copy), save(w));
    copy
}

/// The destination and station are parked in the valley. An unfunded
/// jump must not change inventory. Returning crosses the west boundary.
#[test]
fn a_linked_controller_pays_for_the_anchor_on_the_other_map() {
    let mut w = game(true);
    w.link_lua_devices(None, None).unwrap();
    w.lua_use_device(2, &[]).unwrap();
    east(&mut w);
    w.lua_use_device(3, &[]).unwrap();
    w.enter_zone_at(WEST, Some(next_region(&w)), pt(0)).unwrap();
    let mut w = reopen(&w);
    let before = save(&w);
    let choices = w.lua_use_device(4, &[1]).unwrap().unwrap();
    assert!(choices.options[&1].0.contains("Distance: 2"), "{choices:?}");
    assert!(w.lua_use_device(4, &[1, 1]).unwrap().is_none());
    assert_eq!(save(&w), before);
    w.advance_time(740_000).unwrap();
    let mut w = reopen(&w);
    let charged = save(&w);
    let menu = w.lua_use_device(4, &[1, 1]).unwrap().unwrap();
    assert_eq!(menu.options.len(), 1);
    assert_eq!(save(&w), charged);
    assert!(w.lua_use_device(4, &[1, 1, 2]).is_err());
    assert_eq!(save(&w), charged);
    w.lua_use_device(4, &[1, 1, 1]).unwrap();
    assert_eq!(w.active_zone(), "valley");
    assert_eq!(w.player(), pt(0));
    assert_eq!(w.battery(5).unwrap().charges, 9);
    let mut w = reopen(&w);
    w.enter_zone_at(WEST, None, pt(0)).unwrap();
    assert!(w.lua_use_device(4, &[1, 1]).unwrap().is_none());
    assert_eq!(w.battery(5).unwrap().charges, 9);
}

/// A real death invokes BN's nearest-anchor callback. A 54-square jump
/// leaves both loose items where the survivor died, even across a reload.
#[test]
fn cross_region_revival_leaves_its_price_at_the_death_site() {
    let mut w = game(true);
    w.link_lua_devices(None, None).unwrap();
    w.lua_use_device(1, &[]).unwrap();
    w.enter_zone_at(WEST, Some(next_region(&w)), pt(0)).unwrap();
    let mut w = reopen(&w);
    w.injure(BodyPart::Head, 1000).unwrap();
    assert_eq!(
        w.active_zone(),
        "valley",
        "{:?}",
        w.lua_messages().collect::<Vec<_>>()
    );
    assert_eq!(w.player(), pt(0));
    assert!(w.injuries().unwrap().parts().all(|(_, p)| p.hp == 10));
    assert!(w.instances().all(|i| i.position != Some(pt(0))));
    let mut w = reopen(&w);
    w.enter_zone_at(WEST, None, pt(2)).unwrap();
    assert_eq!(
        w.instances().filter(|i| i.position == Some(pt(0))).count(),
        2
    );
}

/// Old campaigns permit a local anchor only. Enabling the same mods in an
/// earlier ruleset must not silently introduce new resurrection sites.
#[test]
fn a_legacy_anchor_cannot_reach_another_region() {
    let mut w = game(true);
    w.lua_use_device(1, &[]).unwrap();
    w.enter_zone_at(WEST, Some(next_region(&w)), pt(0)).unwrap();
    w.injure(BodyPart::Head, 1000).unwrap();
    assert_eq!(w.active_zone(), WEST);
    assert_eq!(w.hp(), 0);
}

fn station_world(charge: u32) -> World<'static> {
    let d = game(false).map().catalog();
    let spec: MapSpec = serde_json::from_value(json!({
        "rows":["..BG......................"],"fill_ter":"t_floor",
        "furniture":{"B":"f_battery","G":"f_water_wheel_turbine"}
    }))
    .unwrap();
    let mut w = World::new(spec.build(d).unwrap(), pt(0)).unwrap();
    w.set_survivor(Survivor::new(d)).unwrap();
    w.enable_settlement(Calendar::default()).unwrap();
    w.place_single_by_id(pt(1), "teleporter_station_undeployed")
        .unwrap();
    for id in ["teleporter_controller", "light_minus_battery_cell"] {
        w.give_starting_item(d.item_kind(id).unwrap()).unwrap();
    }
    w.set_initial_charge(3, charge).unwrap();
    w.enable_lua(&d.start_lua(&MODS).unwrap()).unwrap();
    w.link_lua_devices(None, None).unwrap();
    w
}

/// The real mod charges the chosen local station in 1,000 kJ units.
/// Preview, duplicate answers and missing batteries never spend power.
#[test]
fn charge_from_the_floor_grid_once_and_keep_it_after_restore() {
    for cell in [0, 10] {
        let mut w = station_world(cell);
        w.lua_use_device(1, &[]).unwrap();
        let empty = save(&w);
        assert!(w.lua_use_device(2, &[2]).unwrap().is_none());
        assert_eq!(save(&w), empty);
        // Water wheels deposit 324 kJ at each five-minute boundary.
        w.advance_time(210_000).unwrap();
        let before = save(&w);
        let power = w.grid().unwrap().stored_kj;
        assert_eq!(power, 7 * 324);
        let stations = w.lua_use_device(2, &[2]).unwrap().unwrap();
        assert_eq!(stations.options.len(), 1);
        let amounts = w.lua_use_device(2, &[2, 1]).unwrap().unwrap();
        assert_eq!(amounts.options.len() as u64, power / 1000);
        assert!(w.lua_use_device(2, &[2, 1, 100]).is_err());
        assert_eq!(save(&w), before);
        let charge = w.lua_use_device(2, &[2, 1, 2]);
        if cell == 0 {
            assert!(charge.is_err());
            assert_eq!(save(&w), before);
            continue;
        }
        assert!(charge.unwrap().is_none());
        assert_eq!(w.grid().unwrap().stored_kj, power - 2000);
        assert_eq!(w.battery(3).unwrap().charges, 9);
        let after = save(&w);
        let station = &after["lua_storage"]["teleportation_tech"]["@devices"]["networks"]["valley"]
            ["stations"][0];
        assert_eq!(station["supplied"], 2);
        assert!((2.0..3.0).contains(&station["charge"].as_f64().unwrap()));
        let mut copy = station_world(cell);
        copy.restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
            .unwrap();
        assert_eq!(save(&copy), after);
        for (key, value) in [
            ("supplied", json!(1)),
            ("supplied", json!(3)),
            ("spent", json!(1)),
            ("charge", json!(1.0)),
        ] {
            let mut tampered = after.clone();
            tampered["lua_storage"]["teleportation_tech"]["@devices"]["networks"]["valley"]
                ["stations"][0][key] = value;
            assert!(copy
                .restore_snapshot(
                    &serde_json::from_value(tampered).unwrap(),
                    |_| unreachable!()
                )
                .is_err());
            assert_eq!(save(&copy), after);
        }
    }
}

/// The controller operates on a candidate world. A monster blocking a
/// parked anchor cancels the debit, map swap and the entire turn.
#[test]
fn blocked_remote_landing_rolls_back_station_and_cell() {
    let mut w = game(true);
    w.link_lua_devices(None, None).unwrap();
    w.lua_use_device(2, &[]).unwrap();
    east(&mut w);
    w.lua_use_device(3, &[]).unwrap();
    w.advance_time(740_000).unwrap();
    let actor = crt_core::ZombieStats {
        hp: 20,
        speed: 1,
        vision_night: 1,
        melee_dice: 1,
        melee_dice_sides: 1,
        attack_cost: 100,
    };
    w.spawn_zombie(pt(0), actor).unwrap();
    w.enter_zone_at(WEST, Some(next_region(&w)), pt(0)).unwrap();
    // The restored valley must have the original population budget.
    let mut copy = game(true);
    copy.link_lua_devices(None, None).unwrap();
    copy.spawn_zombie(pt(2), actor).unwrap();
    copy.restore_snapshot(&w.snapshot().unwrap(), |id| {
        assert_eq!(id, WEST);
        Ok(next_region(&w))
    })
    .unwrap();
    assert_eq!(save(&w), save(&copy));
    let mut w = copy;
    let before = save(&w);
    let error = w.lua_use_device(4, &[1, 1, 1]).unwrap_err();
    assert!(
        error.to_string().contains("blocked frontier entrance"),
        "{error}"
    );
    assert_eq!(save(&w), before);
    assert_eq!(w.active_zone(), WEST);
    assert_eq!(w.battery(5).unwrap().charges, 10);
}

/// The basement uses a 24-square map directly under its shelter, not at
/// the valley's northwest corner. Travel down real stairs and reopen the
/// original Lua destination menu in the restored basement.
#[test]
fn a_basement_is_one_overmap_step_below_its_shelter() {
    use crt_core::overmap::{Frontier, LevelCoord, Overmap, Vertical};
    let (data, maps) =
        ModIndex::discover(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/mods"))
            .unwrap()
            .resolve(&MODS)
            .unwrap()
            .load_with_maps()
            .unwrap();
    let home = Overmap::new(42);
    let down = home.vertical_access(Vertical::Down).unwrap();
    let start = Point {
        x: down.x + 1,
        y: down.y,
    };
    let new_world = || {
        let mut w = World::new(home.generate_layered(&data).unwrap(), start).unwrap();
        w.set_survivor(Survivor::new(&data)).unwrap();
        w.enable_injuries().unwrap();
        w.enable_settlement(Calendar::default()).unwrap();
        w.place_single_by_id(down, "teleporter_anchor_undeployed")
            .unwrap();
        w.give_starting_item(data.item_kind("teleporter_controller").unwrap())
            .unwrap();
        w.enable_lua(&data.start_lua(&MODS).unwrap()).unwrap();
        w.link_lua_devices(Some(&home), None).unwrap();
        w
    };
    let mut w = new_world();
    w.lua_use_device(1, &[]).unwrap();
    assert!(w.instance(1).is_none());
    assert_eq!(w.apply(Action::Step(Direction::West)), Outcome::Moved);
    let plan = Frontier::new(42);
    plan.travel_vertical(&mut w, &maps, Vertical::Down).unwrap();
    let mut copy = new_world();
    copy.restore_snapshot(&w.snapshot().unwrap(), |id| {
        let floor = LevelCoord::from_zone_id(id).unwrap();
        Ok(plan.generate_level(&data, &maps, floor)?.world)
    })
    .unwrap();
    assert_eq!(save(&copy), save(&w));
    for game in [&mut w, &mut copy] {
        let options = game.lua_use_device(2, &[1]).unwrap().unwrap().options;
        assert!(options[&1].0.contains("Distance: 1"), "{options:?}");
    }
}

/// Legacy custom zones lack a geographic location. A failed attempt to
/// link such a zone must leave the original local controller usable.
#[test]
fn an_unlocated_device_keeps_its_legacy_menu_on_link_failure() {
    let mut w = game(true);
    let mut away = next_region(&w);
    away.place_single_by_id(pt(1), "teleporter_anchor_undeployed")
        .unwrap();
    w.enter_zone_at("custom", Some(away), pt(0)).unwrap();
    let anchor = w
        .lua_devices()
        .into_iter()
        .find(|i| i.position == Some(pt(1)))
        .unwrap();
    w.lua_use_device(anchor.id, &[]).unwrap();
    let before = save(&w);
    assert!(w.link_lua_devices(None, None).is_err());
    assert_eq!(save(&w), before);
    let options = w.lua_use_device(4, &[1]).unwrap().unwrap().options;
    assert!(options[&1].0.contains("Distance: 0"), "{options:?}");
}
