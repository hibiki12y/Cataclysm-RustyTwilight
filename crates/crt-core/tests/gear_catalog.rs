//! Optional equipment fields must be read from their own BN definitions.

use crt_core::Catalog;
use serde_json::{json, Value};

fn catalog(items: Vec<Value>) -> anyhow::Result<Catalog> {
    let mut records =
        vec![json!({"type":"terrain","id":"floor","name":"floor","move_cost":2,"symbol":"."})];
    records.extend(items);
    Catalog::from_json(&serde_json::to_string(&records)?)
}

/// Wrong types, abstracts and derived items cannot supply equipment for a terrain-only mission.
#[test]
fn only_concrete_equipment_with_the_expected_type_is_loaded() {
    let data = catalog(vec![
        json!({"type":"ARMOR","id":"bat"}),
        json!({"type":"GENERIC","id":"jacket_leather"}),
        json!({"type":"GENERIC","abstract":"bat"}),
        json!({"type":"ARMOR","id":"other_jacket","copy-from":"jacket_leather"}),
    ])
    .unwrap();
    assert_eq!(data.bat_damage(), None);
    assert_eq!(data.jacket_protection(), None);
}

/// Use nonstandard values to catch hard-coded combat stats or a mix-up between the two items.
#[test]
fn equipment_uses_catalog_values() {
    let data = catalog(vec![
        json!({"type":"ARMOR","id":"jacket_leather","material_thickness":7}),
        json!({"type":"GENERIC","id":"bat","bashing":31}),
    ])
    .unwrap();
    assert_eq!(data.bat_damage(), Some(31));
    assert_eq!(data.jacket_protection(), Some(7));
}

/// Malformed and duplicate equipment must identify the record and the field or duplicated id.
#[test]
fn invalid_equipment_reports_the_failing_record() {
    for (kind, id, field) in [
        ("GENERIC", "bat", "bashing"),
        ("ARMOR", "jacket_leather", "material_thickness"),
    ] {
        for value in [
            None,
            Some(Value::Null),
            Some(json!(-1)),
            Some(json!(0)),
            Some(json!(1.5)),
            Some(json!(65536)),
        ] {
            let mut record = json!({"type":kind, "id":id});
            if let Some(value) = value {
                record[field] = value;
            }
            let error = format!("{:#}", catalog(vec![record]).unwrap_err());
            assert!(
                error.contains("entry 2") && error.contains(id) && error.contains(field),
                "{error}"
            );
        }
        let record = json!({"type":kind, "id":id, (field):9});
        let error = format!("{:#}", catalog(vec![record.clone(), record]).unwrap_err());
        assert!(
            error.contains("entry 3") && error.contains(&format!("duplicate {kind} {id}")),
            "{error}"
        );
    }
}
