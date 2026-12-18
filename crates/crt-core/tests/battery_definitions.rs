//! BN battery magazines store power separately from the number of cells.

use std::path::Path;

use crt_core::{BatteryStats, Catalog};
use serde_json::json;

/// Check empty, disposable, atomic and inherited vehicle cells in the checkout.
/// An internal charge weighs nothing, even when a cell starts fully charged.
#[test]
fn bn_cells_keep_their_own_capacity_and_physical_dimensions() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
    let data = Catalog::load_for_mission(&path).unwrap();
    let definition = |id| data.item_definition(id).unwrap();
    for (id, capacity, initial, rechargeable) in [
        ("light_battery_cell", 100, 0, true),
        ("light_disposable_cell", 300, 300, false),
        ("medium_battery_cell", 500, 0, true),
        ("huge_atomic_battery_cell", 100_000, 0, false),
        ("large_storage_battery", 100_000, 0, true),
        ("sea_scooter_battery", 10_000, 0, true),
    ] {
        let def = definition(id);
        assert_eq!(
            def.battery,
            Some(BatteryStats {
                capacity,
                initial,
                rechargeable
            }),
            "{id}"
        );
        assert!(!def.count_by_charges, "{id}");
        assert_eq!((def.default_charges, def.stack_size), (0, 1), "{id}");
    }
    for id in ["light_battery_cell", "light_disposable_cell"] {
        let def = definition(id);
        assert_eq!((def.weight_for(1), def.volume_for(1)), (150_000, 100));
    }
    assert_eq!(definition("battery").weight_for(300), 0);
    assert_eq!(definition("battery").battery, None);
    assert_eq!(definition("battery_test").battery, None);
}

/// Load a child before its parent, edit both numeric fields independently
/// and change the recharge flag without altering the original magazine.
#[test]
fn cells_inherit_ammo_type_initial_charge_and_flags() {
    let data = Catalog::from_json(
        &json!([
            {"type":"MAGAZINE","id":"large","copy-from":"base",
             "relative":{"capacity":100,"count":10},"delete":{"flags":"RECHARGE"}},
            {"type":"MAGAZINE","id":"base","ammo_type":["test","battery"],
             "capacity":100,"count":40,"flags":"RECHARGE"},
            {"type":"MAGAZINE","id":"half","copy-from":"large",
             "proportional":{"capacity":0.5,"count":0.5},"extend":{"flags":["RECHARGE"]}},
            {"type":"MAGAZINE","id":"empty","copy-from":"base","count":0},
            {"type":"MAGAZINE","id":"storage","copy-from":"base",
             "capacity":100000,"count":100000}
        ])
        .to_string(),
    )
    .unwrap();
    let stats = |id| data.item_definition(id).unwrap().battery.unwrap();
    for (id, capacity, initial, rechargeable) in [
        ("base", 100, 40, true),
        ("large", 200, 50, false),
        ("half", 100, 25, true),
        ("empty", 100, 0, true),
        ("storage", 100_000, 100_000, true),
    ] {
        assert_eq!(
            stats(id),
            BatteryStats {
                capacity,
                initial,
                rechargeable
            },
            "{id}"
        );
    }
}

/// Only the legacy mission cell may omit its ammo type. Replacing a parent's
/// ammo type must also remove battery metadata from serialized reports.
#[test]
fn ordinary_magazines_and_other_item_slots_do_not_become_cells() {
    let data = Catalog::from_json(
        &json!([
            {"type":"MAGAZINE","id":"medium_battery_cell","capacity":250},
            {"type":"MAGAZINE","id":"other","capacity":8,"flags":"RECHARGE"},
            {"type":"MAGAZINE","abstract":"cell","ammo_type":"battery","capacity":100},
            {"type":"MAGAZINE","id":"gun_mag","copy-from":"cell","ammo_type":"9mm"},
            {"type":"MAGAZINE","id":"no_ammo","copy-from":"cell","ammo_type":[]},
            {"type":"BATTERY","id":"energy","max_capacity":"30 kJ","flags":"RECHARGE"},
            {"type":"AMMO","id":"power","ammo_type":"battery","count":100},
            {"type":"TOOL","id":"lamp","ammo_type":"battery","capacity":80}
        ])
        .to_string(),
    )
    .unwrap();
    assert_eq!(data.battery_capacity(), Some(250));
    let report = |id| json!(data.item_definition(id).unwrap());
    assert_eq!(
        report("medium_battery_cell")["battery"],
        json!({"capacity":250,"initial":0,"rechargeable":false})
    );
    for id in ["other", "gun_mag", "no_ammo", "energy", "power", "lamp"] {
        assert!(report(id).get("battery").is_none(), "{id}");
    }
}

/// Reject invalid starting power and malformed cell definitions before a
/// placement can create a charge count that exceeds its own capacity.
#[test]
fn invalid_battery_fields_identify_the_cell_and_property() {
    for (field, edits) in [
        ("capacity", json!({"capacity":0})),
        ("capacity", json!({"capacity":-1})),
        ("capacity", json!({"capacity":u64::from(u32::MAX) + 1})),
        ("count", json!({"count":-1})),
        ("count", json!({"count":101})),
        ("count", json!({"count":1.5})),
        ("count", json!({"relative":{"count":-1}})),
        ("ammo_type", json!({"ammo_type":["battery",42]})),
    ] {
        let mut cell =
            json!({"type":"MAGAZINE","id":"bad_cell","ammo_type":"battery","capacity":100});
        cell.as_object_mut()
            .unwrap()
            .extend(edits.as_object().unwrap().clone());
        let err = Catalog::from_json(&cell.to_string()).unwrap_err();
        let message = format!("{err:#}");
        assert!(
            message.contains("bad_cell") && message.contains(field),
            "{message}"
        );
    }
}
