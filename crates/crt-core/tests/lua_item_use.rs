#![cfg(feature = "lua")]
//! Exercise the bundled script with real physical items and cosmetic mutations.
use crt_core::{
    mods::ModIndex, Action, BnSave, Catalog, Direction, MapSpec, Outcome, Point, Survivor, World,
};
use serde_json::json;
use std::{path::Path, sync::OnceLock};

fn data() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        ModIndex::discover(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/mods"))
            .unwrap()
            .resolve(&["change_hairstyle"])
            .unwrap()
            .load_with_maps()
            .unwrap()
            .0
    })
}
fn fresh(execute: bool, charge: u32) -> World<'static> {
    let d = data();
    let spec: MapSpec =
        serde_json::from_value(json!({"rows":["...."],"fill_ter":"t_floor"})).unwrap();
    let mut w = World::new(spec.build(d).unwrap(), Point { x: 0, y: 0 }).unwrap();
    w.set_survivor(Survivor::new(d)).unwrap();
    w.enable_mutations(&["hair_black", "hair_long"]).unwrap();
    let next = Point { x: 1, y: 0 };
    for id in [
        "survivor_hairtrimmer",
        "elec_hairtrimmer",
        "light_minus_battery_cell",
    ] {
        w.place_single_by_id(next, id).unwrap();
    }
    w.set_initial_charge(3, charge).unwrap();
    if execute {
        w.enable_lua(&d.start_lua(&["change_hairstyle"]).unwrap())
            .unwrap();
    }
    w
}
fn pickup(w: &mut World) {
    assert_eq!(w.apply(Action::Step(Direction::East)), Outcome::Moved);
}
fn save(w: &World) -> Vec<u8> {
    serde_json::to_vec(&w.snapshot().unwrap()).unwrap()
}

/// Only a carried authorized kit changes one appearance category at a time.
/// Preview twice, spend a real activity and restore without stacking colors.
#[test]
fn a_manual_kit_and_a_charged_trimmer_replace_one_cosmetic_trait() {
    let mut w = fresh(true, 20);
    assert!(w.lua_hair_menu(1, None).is_err());
    pickup(&mut w);
    assert_eq!(w.lua_hair_tools().len(), 2);
    let before = save(&w);
    let main = w.lua_hair_menu(1, None).unwrap();
    assert_eq!(main.title, "Appearance Customization");
    assert_eq!(main.options.len(), 2);
    let styles = w.lua_hair_menu(1, Some(1)).unwrap();
    let colors = w.lua_hair_menu(2, Some(2)).unwrap();
    assert_eq!((styles.options.len(), colors.options.len()), (13, 8));
    let select = |menu: &crt_core::mods::LuaMenu, suffix: &str| {
        *menu
            .options
            .iter()
            .find(|(_, row)| row.0.ends_with(suffix))
            .unwrap()
            .0
    };
    let red = select(&colors, "red");
    let cut = select(&styles, "mohawk");
    assert!(w.lua_haircut(1, 1, 129).is_err());
    assert!(w.lua_haircut(1, 3, 1).is_err());
    assert_eq!(save(&w), before);
    let start = w.elapsed_moves();
    let duration = u64::from(w.elapsed_cost(18_000));
    assert_eq!(w.lua_haircut(1, 1, cut).unwrap(), Some(true));
    assert_eq!(w.elapsed_moves() - start, duration);
    assert!(w.has_mutation("hair_mohawk") && !w.has_mutation("hair_long"));
    assert!(w.has_mutation("hair_black"));
    let mut copy = fresh(true, 20);
    copy.restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(save(&w), save(&copy));
    for game in [&mut w, &mut copy] {
        assert_eq!(game.lua_haircut(2, 2, red).unwrap(), Some(true));
        assert!(game.has_mutation("hair_red") && !game.has_mutation("hair_black"));
        assert!(game.has_mutation("hair_mohawk"));
        assert_eq!(game.battery(3).unwrap().charges, 10);
        let at = game.elapsed_moves();
        assert_eq!(game.lua_haircut(2, 2, red).unwrap(), None);
        assert_eq!(game.battery(3).unwrap().charges, 10);
        assert_eq!(game.elapsed_moves(), at);
        assert!(game
            .lua_messages()
            .any(|s| s.contains("already have this style")));
    }
    assert_eq!(save(&w), save(&copy));
    let mut restored = fresh(true, 20);
    restored
        .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(save(&restored), save(&copy));
}

/// Missing approval, low power and a forged noncosmetic mutation must all
/// leave the original inventory, clock and active mutation set intact.
#[test]
fn haircut_validation_rejects_unapproved_scripts_and_changed_save_types() {
    let mut inert = fresh(false, 20);
    pickup(&mut inert);
    assert!(!inert.has_lua_haircut());
    assert!(inert.lua_haircut(1, 2, 1).is_err());
    let mut w = fresh(true, 9);
    pickup(&mut w);
    let before = save(&w);
    assert!(w.lua_haircut(2, 2, 1).is_err());
    assert_eq!(save(&w), before);
    let mut raw = serde_json::to_value(w.snapshot().unwrap()).unwrap();
    raw["mutations"]["appearance"] = json!({"hair_color":"STRONGBACK"});
    let mut receiver = fresh(true, 9);
    let before = save(&receiver);
    assert!(receiver
        .restore_snapshot(&serde_json::from_value(raw).unwrap(), |_| unreachable!())
        .is_err());
    assert_eq!(save(&receiver), before);
}

/// The script needs the real mutation catalog on the survivor. Refuse the
/// game setup if that subsystem was not enabled, even when tools exist.
#[test]
fn the_cutting_action_requires_an_enabled_survivor_mutation_set() {
    let d = data();
    let spec: MapSpec =
        serde_json::from_value(json!({"rows":["...."],"fill_ter":"t_floor"})).unwrap();
    let mut w = World::new(spec.build(d).unwrap(), Point { x: 0, y: 0 }).unwrap();
    w.set_survivor(Survivor::new(d)).unwrap();
    let before = save(&w);
    assert!(w
        .enable_lua(&d.start_lua(&["change_hairstyle"]).unwrap())
        .is_err());
    assert_eq!(save(&w), before);
}

/// A BN import of a pack in which `tool` holds its cell. `rows` is the floor.
fn imported(
    d: &'static Catalog,
    rows: serde_json::Value,
    pack: serde_json::Value,
) -> World<'static> {
    let player = json!({"turn":90062,"player":{"name":"Owner","abs_pos":[-20,60,1],
        "str_max":8,"dex_max":8,"int_max":8,"per_max":8,"base_age":25,"stamina":7654,
        "traits":["hair_black","hair_long"],"worn":[{"typeid":"backpack"}],"inv":pack}});
    let save = BnSave::parse(&format!("# version 30\n{player}"), d).unwrap();
    let spec: MapSpec = serde_json::from_value(rows).unwrap();
    let mut w = World::new(spec.build(d).unwrap(), Point { x: 0, y: 0 }).unwrap();
    w.import_bn_save(&save).unwrap();
    w
}

/// The item `kind` in the pack, and the cell inside it.
fn with_cell(w: &World, kind: &str) -> (u64, u64) {
    let tool = w
        .instances()
        .find(|it| w.item_id(it.kind) == kind)
        .expect("tool")
        .id;
    let cell = w.nested(tool).next().expect("its cell").id;
    (tool, cell)
}

fn holding(kind: &str, cell: &str, charges: u32) -> serde_json::Value {
    json!({"typeid":kind,"contents":{"items":[{"typeid":cell,"contents":{"items":[
        {"typeid":"battery","charges":charges}]}}]}})
}

/// A trimmer from a BN save keeps its cell inside, and a haircut spends that
/// cell before a fuller loose one. Import such a pack, cut and load again.
#[test]
fn a_trimmer_runs_on_the_cell_inside_it() {
    let start = || {
        let pack = json!([
            {"typeid":"survivor_hairtrimmer"},
            holding("elec_hairtrimmer", "light_minus_battery_cell", 20),
            {"typeid":"light_minus_battery_cell","contents":{"items":[
                {"typeid":"battery","charges":30}]}}
        ]);
        let mut w = imported(data(), json!({"rows":["...."],"fill_ter":"t_floor"}), pack);
        w.enable_lua(&data().start_lua(&["change_hairstyle"]).unwrap())
            .unwrap();
        w
    };
    let mut w = start();
    let (trimmer, own) = with_cell(&w, "elec_hairtrimmer");
    let loose = w
        .instances()
        .find(|it| w.item_id(it.kind) == "light_minus_battery_cell")
        .unwrap()
        .id;
    let colors = w.lua_hair_menu(trimmer, Some(2)).unwrap();
    let red = colors
        .options
        .iter()
        .find(|(_, row)| row.0.ends_with("red"));
    let red = *red.unwrap().0;
    assert_eq!(w.lua_haircut(trimmer, 2, red).unwrap(), Some(true));
    assert_eq!(w.battery(own).unwrap().charges, 10);
    assert_eq!(w.battery(loose).unwrap().charges, 30);
    let mut copy = start();
    copy.restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(save(&copy), save(&w));
}
