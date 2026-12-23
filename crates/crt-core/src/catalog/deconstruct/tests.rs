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
