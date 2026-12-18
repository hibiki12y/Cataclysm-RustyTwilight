//! Container slots and liquid phases in the BN item catalog.

use std::path::Path;

use crt_core::{Catalog, ContainerStats};
use serde_json::json;

/// Compare the two 500 ml containers with a wearable tank. Water inherits
/// its phase and dimensions from its parent, whose packaging is a separate item.
#[test]
fn bn_water_and_containers_keep_distinct_dimensions() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
    let data = Catalog::load_for_mission(&path).unwrap();
    for (id, weight, volume, capacity, rigid) in [
        ("bottle_plastic", 13_000, 500, 500, true),
        ("bag_iv", 10_000, 50, 500, false),
        ("jerrypack", 1_763_000, 10_000, 10_000, true),
    ] {
        let def = data.item_definition(id).unwrap();
        assert_eq!(
            (def.weight_for(1), def.volume_for(1)),
            (weight, volume),
            "{id}"
        );
        assert_eq!(
            def.container,
            Some(ContainerStats {
                capacity_ml: capacity,
                rigid,
                watertight: true,
                seals: true,
            }),
            "{id}"
        );
        assert!(!def.liquid);
    }
    let water = data.item_definition("water_clean").unwrap();
    assert!(water.liquid && water.count_by_charges);
    assert_eq!(water.container, None);
    assert_eq!((water.default_charges, water.stack_size), (1, 1));
    assert_eq!((water.weight_for(1), water.volume_for(1)), (250_000, 250));
    assert_eq!((water.weight_for(2), water.volume_for(2)), (500_000, 500));
}

/// An initially flexible item can gain a container slot in a child.
/// Verify that nested edits apply after top-level ones and retain sibling fields.
#[test]
fn container_slots_survive_cross_type_inheritance() {
    let data = Catalog::from_json(
        &json!([
            {"type":"GENERIC","abstract":"flexible","rigid":false},
            {"type":"CONTAINER","abstract":"pouch","copy-from":"flexible","watertight":true},
            {"type":"CONTAINER","id":"small","copy-from":"pouch","contains":2,
             "container_data":{"relative":{"contains":"250 ml"},"seals":true}},
            {"type":"TOOL","id":"big","copy-from":"small",
             "container_data":{"proportional":{"contains":2},"seals":false}},
            {"type":"GENERIC","id":"box","copy-from":"big","rigid":true},
            {"type":"GENERIC","id":"tray","container_data":{"contains":"1 L"}}
        ])
        .to_string(),
    )
    .unwrap();
    let slot = |id| data.item_definition(id).unwrap().container.unwrap();
    let small = slot("small");
    assert_eq!(small.capacity_ml, 750);
    assert!(small.seals && small.watertight && !small.rigid);
    let big = slot("big");
    assert_eq!(big.capacity_ml, 1500);
    assert!(!big.seals && big.watertight && !big.rigid);
    assert_eq!(slot("box"), ContainerStats { rigid: true, ..big });
    let tray = slot("tray");
    assert_eq!(tray.capacity_ml, 1000);
    assert!(tray.rigid && !tray.seals && !tray.watertight);
}

/// Clearing an inherited phase must disable pouring. Keep the serialization
/// of ordinary items stable so unrelated save checksums stay valid.
#[test]
fn only_liquids_and_containers_add_fields_to_item_reports() {
    let data = Catalog::from_json(
        &json!([
            {"type":"COMESTIBLE","id":"juice","phase":"liquid","container":"jar"},
            {"type":"COMESTIBLE","id":"ice","copy-from":"juice","phase":"solid"},
            {"type":"CONTAINER","id":"jar","contains":"1 L"}
        ])
        .to_string(),
    )
    .unwrap();
    let report = |id| json!(data.item_definition(id).unwrap());
    assert_eq!(report("juice")["liquid"], true);
    assert!(report("juice").get("container").is_none());
    assert_eq!(report("jar")["container"]["capacity_ml"], 1000);
    assert!(report("ice").get("liquid").is_none());
    assert!(report("ice").get("container").is_none());
}

/// Invalid capacity edits, phases or booleans should identify both the
/// offending item and field before a broken container reaches the world.
#[test]
fn invalid_container_properties_report_context() {
    for (field, record) in [
        ("contains", json!({"type":"CONTAINER"})),
        ("contains", json!({"container_data":{"contains":"0 ml"}})),
        ("contains", json!({"container_data":{"contains":"1 gal"}})),
        (
            "contains",
            json!({"container_data":{"relative":{"contains":"-1 ml"}}}),
        ),
        ("contains", json!({"container_data":{"contains":i64::MAX}})),
        ("container_data", json!({"container_data":false})),
        ("watertight", json!({"container_data":{"watertight":"yes"}})),
        ("seals", json!({"type":"CONTAINER","seals":1})),
        ("rigid", json!({"rigid":null})),
        ("phase", json!({"phase":"wet"})),
    ] {
        let mut item = json!({"type":"GENERIC","id":"bad_container"});
        item.as_object_mut()
            .unwrap()
            .extend(record.as_object().unwrap().clone());
        let error = Catalog::from_json(&item.to_string()).unwrap_err();
        let message = format!("{error:#}");
        assert!(
            message.contains("bad_container") && message.contains(field),
            "{message}"
        );
    }
}
