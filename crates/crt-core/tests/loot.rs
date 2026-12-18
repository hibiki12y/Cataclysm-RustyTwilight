//! Deterministic group and loot placements through the same map builder as the previews.

use crt_core::{Catalog, MapSpec, Point, Spawn, SpawnKind};
use serde_json::{json, Value};

fn catalog() -> Catalog {
    Catalog::from_json(
        r#"[
            {"type":"terrain","id":"floor","name":"floor","symbol":".","move_cost":2},
            {"type":"GENERIC","id":"crate"},
            {"type":"GENERIC","id":"plank"},
            {"type":"GENERIC","id":"nail"},
            {"type":"item_group","id":"crate","subtype":"collection",
                "items":[{"item":"plank","count":2},"nail"]},
            {"type":"MONSTER","id":"mon_demo"},
            {"type":"monstergroup","name":"G","default":"mon_demo"}
        ]"#,
    )
    .unwrap()
}

fn draw(data: &Catalog, mut rules: Value, seed: u64) -> anyhow::Result<Vec<Spawn>> {
    rules["rows"] = json!(["x..", "..."]);
    rules["fill_ter"] = json!("floor");
    let spec: MapSpec = serde_json::from_value(rules)?;
    Ok(spec.build_populated(data, seed)?.spawns)
}

/// Each draw has one inclusive coordinate roll. Both entries must stay together even at
/// opposite corners, whether the collection comes from an id, an array or an inline object.
#[test]
fn repeated_collections_share_each_location() {
    let data = catalog();
    let entries = json!([{"item":"plank","count":2},{"item":"nail"}]);
    for source in [json!("crate"), entries.clone(), json!({"entries":entries})] {
        let rules = json!({"place_items":[{
            "item":source,"x":[0,2],"y":[0,1],"repeat":4,"chance":100
        }]});
        let result = draw(&data, rules, 2).unwrap();
        assert_eq!(result.len(), 8);
        for (pair, (x, y)) in result.chunks_exact(2).zip([(0, 1), (0, 0), (2, 0), (2, 1)]) {
            assert!(pair
                .iter()
                .all(|s| s.kind == SpawnKind::Item && s.position == Point { x, y }));
            assert_eq!((pair[0].id.as_str(), pair[0].count), ("plank", 2));
            assert_eq!((pair[1].id.as_str(), pair[1].count), ("nail", 1));
        }
    }
}

/// The item and group share an id. Explicit loot selects the requested namespace and
/// defaults to 100 percent, while charges on a loose item do not become a stack size.
#[test]
fn loot_distinguishes_item_and_group() {
    let rules = json!({
        "place_item":[{"item":"crate","charges":300,"x":0,"y":0}],
        "place_loot":[
            {"item":"crate","x":1,"y":0},
            {"group":"crate","x":2,"y":0}
        ]
    });
    let spawns = draw(&catalog(), rules, 42).unwrap();
    let actual: Vec<_> = spawns
        .iter()
        .map(|s| (s.id.as_str(), s.count, s.position.x))
        .collect();
    assert_eq!(
        actual,
        [
            ("crate", 1, 0),
            ("crate", 1, 1),
            ("plank", 2, 2),
            ("nail", 1, 2)
        ]
    );
}

/// Seeds 186 and 1 give first percentage tickets 0 and 1. Default item groups and
/// zero-chance, single-attempt loot pass only the first ticket at the default world rate.
#[test]
fn chance_defaults_and_loot_minimum() {
    let data = catalog();
    for rules in [
        json!({"items":{"x":{"item":"plank"}}}),
        json!({"place_items":[{"item":"plank","x":0,"y":0}]}),
        json!({"place_loot":[{"item":"plank","x":0,"y":0,"chance":0}]}),
    ] {
        assert_eq!(draw(&data, rules.clone(), 186).unwrap().len(), 1);
        assert!(draw(&data, rules, 1).unwrap().is_empty());
    }
    // For repeated loot BN adjusts repeat instead, leaving a zero chance untouched.
    let rules = json!({"place_loot":[{"item":"plank","x":0,"y":0,"chance":0,"repeat":2}]});
    assert!(draw(&data, rules, 186).unwrap().is_empty());
}

/// Seed zero rolls 1 then 3. Only coordinate item groups take the larger of the location
/// and piece rolls. The other rules also have a minimum of one attempt for zero repeats.
#[test]
fn repeat_depends_on_the_placement_form() {
    let data = catalog();
    for (repeat, expected) in [(json!([1, 3]), 3), (json!(0), 0)] {
        let symbol = json!({"items":{"x":{"item":"nail","repeat":repeat,"chance":100}}});
        let rule = json!({"item":"nail","x":0,"y":0,"repeat":repeat,"chance":100});
        assert_eq!(draw(&data, symbol, 0).unwrap().len(), 1);
        assert_eq!(
            draw(&data, json!({"place_items":[rule]}), 0).unwrap().len(),
            expected
        );
        assert_eq!(
            draw(&data, json!({"place_loot":[rule]}), 0).unwrap().len(),
            1
        );
    }
}

/// Omitting any one source must preserve the other sources' rolls, including their order.
#[test]
fn direct_items_group_loot_and_populations_use_independent_streams() {
    let data = catalog();
    let rules = json!({
        "place_item":[{"item":"crate","x":[0,2],"y":[0,1],"amount":[1,9],"repeat":3}],
        "place_items":[{"item":"nail","x":[0,2],"y":[0,1],"chance":100,"repeat":4}],
        "place_monsters":[{"monster":"G","x":[0,2],"y":[0,1],"density":0.2}]
    });
    for seed in [0, 42, u64::MAX] {
        let all = draw(&data, rules.clone(), seed).unwrap();
        for (field, id) in [
            ("place_item", "crate"),
            ("place_items", "nail"),
            ("place_monsters", "mon_demo"),
        ] {
            let mut reduced = rules.clone();
            reduced.as_object_mut().unwrap().remove(field);
            let mut expected = all.clone();
            expected.retain(|s| s.id != id);
            assert!(expected.len() < all.len());
            assert_eq!(
                draw(&data, reduced, seed).unwrap(),
                expected,
                "{field}, seed {seed}"
            );
        }
    }
}

/// Reject ambiguous loot, wrong namespaces, impossible percentages and misplaced coordinates
/// before drawing any items, including rules on unused keys.
#[test]
fn malformed_loot_does_not_become_a_no_op() {
    let data = catalog();
    for rules in [
        json!({"place_loot":[{"x":0,"y":0}]}),
        json!({"place_loot":[{"item":"crate","group":"crate","x":0,"y":0}]}),
        json!({"place_loot":[{"group":"plank","x":0,"y":0}]}),
        json!({"place_loot":[{"item":"crate","x":0,"y":0,"chance":101}]}),
        json!({"place_loot":[{"item":"crate","x":0,"y":0,"ammo":101}]}),
        json!({"place_loot":[{"item":"crate","x":0,"y":[0,2]}]}),
        json!({"place_items":[{"item":"crate","x":0}]}),
        json!({"place_items":[{"item":"crate","x":[0,3],"y":0}]}),
        json!({"items":{"?":{"item":"crate","x":0,"y":0}}}),
        json!({"items":{"?":{"item":"crate","chance":0}}}),
        json!({"items":{"?":{"item":"crate","chance":[1,101]}}}),
        json!({"items":{"?":{"item":"crate","magazine":101}}}),
    ] {
        assert!(draw(&data, rules.clone(), 42).is_err(), "accepted {rules}");
    }
}

/// A rectangle may not split a collection across two 24-tile mapgen sections.
#[test]
fn group_ranges_must_fit_a_single_section() {
    let data = catalog();
    for (key, rule) in [
        ("place_items", json!({"item":"crate","x":[23,24],"y":1})),
        ("place_loot", json!({"group":"crate","x":1,"y":[23,24]})),
    ] {
        let spec: MapSpec = serde_json::from_value(json!({
            "rows":vec![".".repeat(48);48],"fill_ter":"floor",(key):[rule]
        }))
        .unwrap();
        let err = spec.build(&data).unwrap_err();
        assert!(format!("{err:#}").contains("section boundary"), "{err:#}");
    }
}

/// Empty groups still consume attempts. With one remaining slot a two-entry collection
/// must exceed the record limit even though it is placed by a separate loot rule.
#[test]
fn placement_limit_is_shared_across_loot_rules() {
    let rules = json!({
        "place_items":[{"item":"EMPTY_GROUP","chance":100,"repeat":65534,"x":0,"y":0}],
        "place_loot":[{"group":"crate","x":1,"y":0}]
    });
    let err = draw(&catalog(), rules, 0).unwrap_err();
    assert!(
        format!("{err:#}").contains("too many mapgen placement attempts"),
        "{err:#}"
    );
}
