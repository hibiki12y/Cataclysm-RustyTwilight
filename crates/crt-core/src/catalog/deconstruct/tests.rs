use serde_json::json;

use super::*;

const MORE: &Handlers = &[
    ("check_deconstruct", "done_deconstruct", Special::TakeApart),
    ("", "done_new", Special::TakeApart),
];

/// The handler table decides what is supported. Why: a later package adds a
/// row and its construction must leave the excluded list. How: read one
/// record with the shipped table and with a longer one.
#[test]
fn a_new_row_in_the_table_supports_a_construction() {
    let raw = json!({"id":"x","pre_special":"","post_special":"done_new","time":"1 s"});
    let mut shipped = Takedowns::default();
    shipped.read_plan(&raw).unwrap();
    assert_eq!(shipped.excluded["x"].handler, "done_new");
    assert!(shipped.plans.is_empty());
    let mut longer = Takedowns::default();
    longer.read_with(&raw, MORE).unwrap();
    assert!(longer.excluded.is_empty());
    assert_eq!(longer.plans["x"].duration_moves, 100);
}

/// BN refuses a deconstruction with a result of its own, and a new member of
/// an item entry must be noticed. How: read one bad record of each kind.
#[test]
fn bad_records_are_refused() {
    let raw = json!({"id":"x","pre_special":"check_deconstruct",
        "post_special":"done_deconstruct","post_terrain":"t_floor","time":"1 s"});
    assert!(Takedowns::default().read_plan(&raw).is_err());
    let block = json!({"items":[{"item":"nail","damage":1}]});
    let error = read_block(&block, false, &[]).unwrap_err();
    assert!(error.to_string().contains("damage"), "{error}");
}

/// Old item ids follow their migration and a chance of zero is dropped, as in
/// BN. How: read a block with one of each.
#[test]
fn migrated_ids_and_impossible_entries() {
    let block = json!({"items":[{"item":"old","count":[0,2]},{"item":"b","prob":0}]});
    let migrations = [("old".to_owned(), "new".to_owned())];
    let read = read_block(&block, false, &migrations).unwrap().unwrap();
    assert_eq!(read.drops.len(), 1);
    assert_eq!(read.drops[0].item.as_deref(), Some("new"));
    assert_eq!(read.drops[0].count, [0, 2]);
}

/// BN refuses a result of its own only for `done_deconstruct`, so another
/// handler can have one. How: read such a record with the longer table.
#[test]
fn another_handler_may_have_a_result() {
    let raw = json!({"id":"x","pre_special":"","post_special":"done_new",
        "post_terrain":"t_floor","time":"1 s"});
    Takedowns::default().read_with(&raw, MORE).unwrap();
}

/// No entry of a BN collection is lost by the reader. Why: a lost entry would
/// also be missing from the ranges that other tests compare with. How: count
/// the entries that BN has.
#[test]
fn every_entry_of_the_bn_collections_is_read() {
    let data = crate::catalog::checkout::data();
    let blocks = data.takedown.terrain.values();
    let drops: Vec<_> = blocks
        .chain(data.takedown.furniture.values())
        .flat_map(|b| &b.drops)
        .collect();
    let groups = drops.iter().filter(|d| d.group.is_some()).count();
    assert_eq!((drops.len(), groups), (2052, 2));
}

/// A campaign is bound to the weights of a group and the charge of a battery
/// that a tile can give. Why: the products do not exist yet, so nothing else
/// protects them. How: change one number and compare the rules number.
#[test]
fn the_rules_number_follows_weights_and_batteries() {
    let hash = |weight: u32, charge: u32| {
        let records = json!([
            {"type":"terrain","id":"t_floor","name":"t","symbol":".","move_cost":2},
            {"type":"furniture","id":"f","name":"f","symbol":"f","move_cost_mod":1,
             "required_str":1,"deconstruct":{"items":[{"group":"g"},{"item":"battery_cell"}]}},
            {"type":"GENERIC","id":"a"},
            {"type":"GENERIC","id":"b"},
            {"type":"MAGAZINE","id":"battery_cell","ammo_type":["battery"],
             "capacity":100,"count":charge},
            {"type":"item_group","id":"g","subtype":"distribution",
             "entries":[{"item":"a","prob":weight},{"item":"b","prob":100}]}
        ]);
        let data = Catalog::from_json(&records.to_string()).unwrap();
        assert!(data.furniture_takedown("f").is_some());
        (
            data.takedown_hash(0).unwrap(),
            data.item_definition("battery_cell").unwrap().battery,
        )
    };
    let base = hash(65, 0);
    assert_ne!(base.0, hash(66, 0).0);
    let charged = hash(65, 50);
    assert_eq!(charged.1.map(|b| b.initial), Some(50), "fixture");
    assert_ne!(base.0, charged.0);
}
