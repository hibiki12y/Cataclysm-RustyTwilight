#![cfg(feature = "lua")]
//! The shipped obsolete expansion has an item_action but no TOOL override.
//! Explicit authorization enables its scanner only on the real e-ink reader.
use crt_core::{mods::ModIndex, Calendar, Catalog, MapSpec, Point, Survivor, World};
use serde_json::{json, Value};
use std::{path::Path, sync::OnceLock};

const MODS: [&str; 1] = ["tablet_ebook"];
fn library(approve: bool, charge: u32) -> World<'static> {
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
    let spec: MapSpec =
        serde_json::from_value(json!({"rows":["...."],"fill_ter":"t_floor"})).unwrap();
    let mut w = World::new(spec.build(d).unwrap(), Point { x: 0, y: 0 }).unwrap();
    w.set_survivor(Survivor::new(d)).unwrap();
    w.enable_settlement(Calendar::default()).unwrap();
    for item in [
        "eink_tablet_pc",
        "eink_tablet_pc",
        "guidebook",
        "guidebook",
        "phonebook",
    ] {
        w.give_starting_item(d.item_kind(item).unwrap()).unwrap();
    }
    w.set_initial_charge(1, charge).unwrap();
    if approve {
        w.enable_lua(&d.start_lua(&MODS).unwrap()).unwrap();
    }
    w
}
fn save(w: &World) -> Value {
    serde_json::to_value(w.snapshot().unwrap()).unwrap()
}

/// Duplicate copies count once. Use the actual Lua menus and restore into a
/// fresh VM to ensure only the selected physical tablet has the scans.
#[test]
fn approved_scans_survive_without_duplication_or_recharging() {
    let mut inert = library(false, 60);
    assert!(inert.lua_devices().is_empty());
    assert!(inert.lua_use_device(1, &[]).is_err());
    let mut w = library(true, 60);
    assert_eq!(w.lua_devices().len(), 2);
    let before = save(&w);
    assert_eq!(
        w.lua_use_device(1, &[]).unwrap().unwrap().options[&1].0,
        "Scan book(s)"
    );
    let menu = w.lua_use_device(1, &[1]).unwrap().unwrap();
    assert!(menu.title.starts_with("2 books"));
    assert_eq!(menu.options[&1].0, "Scan all");
    w.lua_use_device(1, &[1, 2]).unwrap();
    assert_eq!(save(&w), before);
    w.lua_use_device(1, &[1, 1]).unwrap();
    assert_eq!(w.lua_tablet_books(1).unwrap(), ["guidebook", "phonebook"]);
    assert!(w.lua_tablet_books(2).unwrap().is_empty());
    assert_eq!(w.tool_charges(1), Some(40));
    assert_eq!(w.instances().count(), 5);
    assert!(w.lua_messages().any(|s| s.contains("scanned 2")));
    let mut copy = library(true, 60);
    copy.restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    let saved = save(&w);
    assert_eq!(save(&copy), saved);
    copy.lua_use_device(1, &[1]).unwrap();
    assert!(copy
        .lua_messages()
        .any(|s| s.contains("no book to be scanned")));
    assert_eq!(
        copy.lua_use_device(1, &[4]).unwrap().unwrap().options[&1].0,
        "Check library"
    );
    copy.lua_use_device(1, &[4, 1]).unwrap();
    assert!(copy.lua_messages().any(|s| s.contains("phone book")));
    assert_eq!(save(&copy), saved);
}

/// An undercharged tablet must ask before scanning a deterministic prefix.
/// Reject a forged library that substitutes a tool for a book on reload.
#[test]
fn partial_scan_needs_confirmation_and_book_ids_are_validated() {
    let mut w = library(true, 15);
    let before = save(&w);
    let prompt = w.lua_use_device(1, &[1, 1]).unwrap().unwrap();
    assert!(prompt.title.contains("Not enough battery"));
    w.lua_use_device(1, &[1, 1, 2]).unwrap();
    assert_eq!(save(&w), before);
    w.lua_use_device(1, &[1, 1, 1]).unwrap();
    assert_eq!(w.lua_tablet_books(1).unwrap(), ["guidebook"]);
    assert_eq!(w.tool_charges(1), Some(5));
    let saved = save(&w);
    assert!(w.lua_use_device(1, &[1, 1]).is_err());
    assert_eq!(save(&w), saved);
    let mut bad = saved;
    bad["lua_storage"]["tablet_ebook"]["1"]["text"] = json!("eink_tablet_pc");
    let mut copy = library(true, 15);
    assert!(copy
        .restore_snapshot(&serde_json::from_value(bad).unwrap(), |_| unreachable!())
        .is_err());
    assert_eq!(save(&copy), before);
}
