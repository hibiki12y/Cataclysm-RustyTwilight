//! Follow hordes of a BN overmap into the monsters of a CRT world.
use super::*;

fn hordes(rows: Value) -> Files {
    let f = Files::new();
    edit_native(&f, "o.-1.-1", |o| o["monster_groups"] = rows);
    f
}

fn group(extra: Value, places: Value) -> Value {
    let mut g =
        json!({"type":"GROUP_ZOMBIE","population":5,"horde":true,"target":[3,4,0],"interest":40});
    g.as_object_mut()
        .unwrap()
        .extend(extra.as_object().unwrap().clone());
    json!([[g, places]])
}

/// A horde on a saved submap spawns its population budget once (beside the one imported zombie), keeps its
/// species, place, size and target, and the world then restores unchanged.
/// The test reads a synthetic overmap and counts the live monsters.
#[test]
fn a_horde_spawns_its_population_and_keeps_its_record() {
    let f = hordes(group(json!({}), json!([[-1, -1, 0]])));
    let s = f.load().unwrap();
    let raw = serde_json::to_value(&s).unwrap();
    drop(f);
    let record = &raw["nearby"]["actors"]["hordes"];
    assert_eq!(record.as_array().unwrap().len(), 1);
    assert_eq!(record[0]["kind"], "GROUP_ZOMBIE");
    assert_eq!(record[0]["size"], 5);
    // The population is a budget that packs spend, not a head count.
    let placed = record[0]["placed"].as_u64().unwrap() as usize;
    assert!((1..=5).contains(&placed));
    assert_eq!(record[0]["target"], json!([3, 4, 0]));
    assert_eq!(record[0]["interest"], 40);
    assert_eq!(record[0]["at"], json!({"x":60,"y":60}));
    assert_eq!(
        raw["nearby"]["actors"]["monsters"]
            .as_array()
            .unwrap()
            .len(),
        1 + placed
    );
    let w = start(&s);
    assert_eq!(w.monsters().len(), 1 + placed);
    let squares: std::collections::BTreeSet<_> = w
        .monsters()
        .iter()
        .map(|m| (m.position.x, m.position.y))
        .collect();
    assert_eq!(squares.len(), 1 + placed);
    assert!(squares.iter().all(|p| *p != (w.player().x, w.player().y)));
    let mut again = start(&s);
    again
        .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(again.monsters().len(), 1 + placed);
}

/// A group with saved members spawns exactly those members. Its population
/// would add the same creatures a second time, so it is ignored.
#[test]
fn a_saved_roster_is_never_spawned_twice() {
    let f = hordes(group(
        json!({"population": 9, "monsters":[{"typeid":"mon_zombie"},{"typeid":"mon_zombie_child","hp":17}]}),
        json!([[-1, -1, 0]]),
    ));
    let s = f.load().unwrap();
    let raw = serde_json::to_value(&s).unwrap();
    drop(f);
    assert_eq!(raw["nearby"]["actors"]["hordes"][0]["size"], 2);
    let kinds: Vec<_> = raw["nearby"]["actors"]["monsters"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m[1].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(kinds, ["mon_zombie", "mon_zombie", "mon_zombie_child"]);
    // The hurt member keeps its hit points.
    assert_eq!(raw["nearby"]["actors"]["monsters"][2][2], 17);
    assert_eq!(start(&s).monsters().len(), 3);
}

/// Groups that are not hordes, hordes outside the saved map and empty
/// hordes leave the world and its save as they were.
#[test]
fn other_groups_leave_the_import_unchanged() {
    let plain = serde_json::to_vec(&Files::new().load().unwrap()).unwrap();
    for rows in [
        group(json!({"horde": false}), json!([[-1, -1, 0]])),
        group(json!({}), json!([[40, 40, 0]])),
        group(json!({"population": 0}), json!([[-1, -1, 0]])),
        json!([]),
    ] {
        let f = hordes(rows);
        let s = f.load().unwrap();
        assert_eq!(serde_json::to_vec(&s).unwrap(), plain);
    }
}

/// Bad rows are refused before any world exists.
#[test]
fn a_malformed_horde_is_rejected() {
    for bad in [
        group(json!({"population": 70000}), json!([[-1, -1, 0]])),
        group(json!({"type": "a\nb"}), json!([[-1, -1, 0]])),
        group(json!({}), json!([[-1, -1, 99]])),
        group(
            json!({"monsters":[{"typeid":"unknown_mon"}]}),
            json!([[-1, -1, 0]]),
        ),
        json!([[1]]),
    ] {
        assert!(hordes(bad).load().is_err());
    }
}

/// An earlier release save carrying `actors.hordes` is rejected on validation
/// because overmap hordes are gated on `gates::B_OVERMAP_HORDES`.
#[test]
fn an_older_save_cannot_carry_hordes() {
    let f = hordes(group(json!({}), json!([[-1, -1, 0]])));
    let s = f.load().unwrap();
    let mut raw = serde_json::to_value(&s).unwrap();
    rewind(&mut raw, "0.209.0");
    let old: BnSave = serde_json::from_value(raw).unwrap();
    let err = old.validate().unwrap_err();
    assert_eq!(err.to_string(), "BN hordes need the rules of their wave");
}
