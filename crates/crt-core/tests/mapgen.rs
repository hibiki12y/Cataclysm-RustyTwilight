//! Tiny data sets pin the supported mapgen rules independently of gameplay balance.

use crt_core::{Catalog, MapSpec, Point};
use serde_json::{json, Value};

fn catalog(extra: Vec<Value>) -> anyhow::Result<Catalog> {
    let mut records = vec![
        json!({"type":"terrain","id":"a","move_cost":2,"name":"grass","symbol":"."}),
        json!({"type":"terrain","id":"b","move_cost":3,"name":"dirt","symbol":","}),
        json!({"type":"furniture","id":"bench","move_cost_mod":1,"name":"bench","symbol":"="}),
    ];
    records.extend(extra);
    Catalog::from_json(&serde_json::to_string(&records)?)
}

/// A child defined before its parent, an inline mapping and a local placement apply in order.
#[test]
fn ordered_layers_keep_earlier_non_null_placements() {
    let data = catalog(vec![
        json!({"type":"palette","id":"child","palettes":["parent"],"terrain":{"x":"b"}}),
        json!({"type":"palette","id":"parent","terrain":{"x":"a","y":"a"},
            "furniture":{"x":"bench","y":"bench"}}),
    ])
    .unwrap();
    let spec: MapSpec = serde_json::from_value(json!({
        "rows":["xy."], "fill_ter":"a", "palettes":["child"],
        "mapping":{"x":{"terrain":"t_null","furniture":"f_null"}, "y":{"terrain":"b"}},
        "terrain":{"y":{"ter":"a","palette":"paint"}}, "furniture":{".":"f_null"}
    }))
    .unwrap();
    let map = spec.build(&data).unwrap();
    let at = |x| map.at(Point { x, y: 0 }).unwrap();
    assert_eq!(at(0).terrain.id, "b");
    assert_eq!(at(1).terrain.id, "a");
    assert_eq!(at(0).furniture.unwrap().id, "bench");
    assert!(at(2).furniture.is_none());
}

/// A palette distribution is sampled once for the whole map, not on each occurrence.
#[test]
fn palette_selection_is_map_wide() {
    let data = catalog(vec![
        json!({"type":"palette","id":"grass","terrain":{"x":"a"}}),
        json!({"type":"palette","id":"dirt","terrain":{"x":"b"}}),
    ])
    .unwrap();
    let spec: MapSpec = serde_json::from_value(json!({
        "rows":["xxxx"], "palettes":[{"distribution":[["grass",2],"dirt"]}]
    }))
    .unwrap();
    for (seed, expected) in [(0, "a"), (1, "b")] {
        let map = spec.build_seeded(&data, seed).unwrap();
        for x in 0..4 {
            assert_eq!(map.at(Point { x, y: 0 }).unwrap().terrain.id, expected);
        }
    }
}

/// Array weights and repetition use exactly the same tickets for every cell in row order.
#[test]
fn alternative_counts_match_repetition() {
    let data = catalog(vec![]).unwrap();
    let generate = |choices| {
        let spec: MapSpec = serde_json::from_value(json!({
            "rows":["xxxxxxxx"], "terrain":{"x":choices}
        }))
        .unwrap();
        let map = spec.build_seeded(&data, 42).unwrap();
        (0..8)
            .map(|x| map.at(Point { x, y: 0 }).unwrap().terrain.symbol)
            .collect::<String>()
    };
    let weighted = generate(json!([["a", 2], "b"]));
    assert_eq!(weighted, generate(json!(["a", "a", "b"])));
    assert!(weighted.contains('.') && weighted.contains(','));
}

/// Detect missing or circular palette references, including an unselected alternative.
#[test]
fn broken_palettes_are_rejected_before_sampling() {
    let cases = [
        (
            vec![json!({"type":"palette","id":"p","palettes":["p"]})],
            "cycle",
        ),
        (
            vec![
                json!({"type":"palette","id":"p","palettes":["q"]}),
                json!({"type":"palette","id":"q","palettes":[{"distribution":["p","q"]}]}),
            ],
            "cycle",
        ),
        (
            vec![json!({"type":"palette","id":"p","palettes":["absent"]})],
            "absent",
        ),
        (
            vec![json!({"type":"palette","id":"p","terrain":{"x":[["a",1000000],"missing"]}})],
            "missing",
        ),
        (
            vec![
                json!({"type":"palette","id":"p"}),
                json!({"type":"palette","id":"p"}),
            ],
            "duplicate",
        ),
    ];
    for (records, msg) in cases {
        let err = catalog(records).unwrap_err();
        assert!(format!("{err:#}").contains(msg), "{err:#}");
    }
}

/// Invalid mapgen requests must not silently become floor tiles or depend on the seed.
#[test]
fn rejects_bad_map_specs() {
    let data = catalog(vec![]).unwrap();
    for object in [
        json!({"rows":["x"],"fill_ter":"a","palettes":["gone"]}),
        json!({"rows":["x"],"terrain":{"x":[]}}),
        json!({"rows":["x"],"terrain":{"x":[["a",0]]}}),
        json!({"rows":["x"],"terrain":{"x":[["a",-1]]}}),
        json!({"rows":["x"],"terrain":{"x":[["a",1,"b"]]}}),
        json!({"rows":["x"],"terrain":{"x":[["a",1.5]]}}),
        json!({"rows":["x"],"terrain":{"x":{"furn":"bench"}}}),
        json!({"rows":["x"],"terrain":{"x":{"param":"absent"}}}),
        json!({"rows":["x"],"terrain":{"x":{"switch":{"param":"p","fallback":"a"},"cases":{"b":"b"}}}}),
        json!({"rows":["x"],"fill_ter":"a","terrain":{"xy":"a"}}),
        json!({"rows":["한"],"fill_ter":"a"}),
        json!({"rows":["x"],"fill_ter":"a","terrian":{"x":"b"}}),
    ] {
        if let Ok(spec) = serde_json::from_value::<MapSpec>(object.clone()) {
            assert!(spec.build(&data).is_err(), "accepted {object}");
        }
    }
}

/// Combining marks are part of their map key, without normalization or an extra column.
#[test]
fn combining_marks_preserve_map_width() {
    let data = catalog(vec![]).unwrap();
    let spec: MapSpec = serde_json::from_value(json!({
        "rows":["pp̄","p̄p"], "terrain":{"p":"a","p̄":"b"}
    }))
    .unwrap();
    let map = spec.build(&data).unwrap();
    assert_eq!(map.width(), 2);
    assert_eq!(map.at(Point { x: 1, y: 0 }).unwrap().terrain.id, "b");
    assert_eq!(map.at(Point { x: 1, y: 1 }).unwrap().terrain.id, "a");
}
