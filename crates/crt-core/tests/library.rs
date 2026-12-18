//! Exercise the public map index using both the BN checkout and small, isolated JSON files.

use std::fs;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::OnceLock;

use crt_core::{Catalog, MapLibrary, Point};
use serde_json::{json, Value};

fn checkout() -> &'static (Catalog, MapLibrary) {
    static DATA: OnceLock<(Catalog, MapLibrary)> = OnceLock::new();
    DATA.get_or_init(|| {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
        Catalog::load_with_maps(&root).unwrap()
    })
}

fn fixture(records: Vec<Value>) -> anyhow::Result<(Catalog, MapLibrary)> {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let mut data = vec![
        json!({"type":"terrain","id":"a","move_cost":2,"name":"grass","symbol":"."}),
        json!({"type":"terrain","id":"b","move_cost":3,"name":"dirt","symbol":","}),
        json!({"type":"furniture","id":"bench","move_cost_mod":1,"name":"bench","symbol":"="}),
    ];
    data.extend(records);
    let dir = std::env::temp_dir().join(format!(
        "crt-library-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let text = serde_json::to_vec(&data)?;
    fs::create_dir(&dir)?;
    let result = fs::write(dir.join("maps.json"), text)
        .map_err(anyhow::Error::from)
        .and_then(|()| Catalog::load_with_maps(&dir));
    fs::remove_dir_all(dir)?;
    result
}

fn flat(ids: Value, terrain: &str) -> Value {
    json!({
        "type":"mapgen", "method":"json", "om_terrain":ids,
        "object":{"rows":vec![".".repeat(24); 24], "fill_ter":terrain}
    })
}

const fn p(x: u16, y: u16) -> Point {
    Point { x, y }
}

/// Pin the supported record and distinct id counts separately. Grid holes must never be listed.
#[test]
fn checkout_index_is_sorted_and_unique() {
    let (data, maps) = checkout();
    assert_eq!(maps.record_count(), 634);
    let ids: Vec<_> = maps.ids().collect();
    assert_eq!(ids.len(), 1168);
    assert!(ids.windows(2).all(|pair| pair[0] < pair[1]));
    for id in ["null", "not_a_map"] {
        assert!(!ids.contains(&id));
        let err = maps.build(data, id, 0).unwrap_err();
        assert!(err.to_string().contains(id));
    }
}

/// The two farm halves share one fence material, including the seam, and have opposite outer edges.
#[test]
fn dairy_farm_fence_matches_across_sectors() {
    let (data, maps) = checkout();
    for (seed, fence) in [
        (0, "t_privacy_fence"),
        (1, "t_splitrail_fence"),
        (9, "t_chainfence"),
        (42, "t_fence_barbed"),
    ] {
        for (id, edge, seam) in [("dairy_farm_NW", 1, 23), ("dairy_farm_NE", 22, 0)] {
            let map = maps.build(data, id, seed).unwrap();
            let tile = |x, y| map.at(p(x, y)).unwrap().terrain.id.as_str();
            assert_eq!(tile(edge, 23), fence, "{id} seed {seed}");
            assert_eq!(tile(seam, 1), fence, "{id} seed {seed}");
            assert_ne!(tile(seam, 23), fence, "{id} seed {seed}");
        }
    }
}

/// A grid hole preserves its column, and the southeast crop must offset both layers on both axes.
#[test]
fn grid_offsets_preserve_holes_and_furniture() {
    let mut grid = flat(json!([["nw", "null"], ["sw", "se"]]), "a");
    let mut rows = vec![".".repeat(48); 48];
    rows[0].replace_range(0..1, "x");
    rows[24].replace_range(23..24, "x");
    rows[47].replace_range(47..48, "x");
    grid["object"] = json!({
        "rows":rows, "fill_ter":"a", "terrain":{"x":"b"}, "furniture":{"x":"bench"}
    });
    let (data, maps) = fixture(vec![grid]).unwrap();
    assert_eq!(maps.ids().collect::<Vec<_>>(), ["nw", "se", "sw"]);
    for (id, marker) in [("nw", p(0, 0)), ("sw", p(23, 0)), ("se", p(23, 23))] {
        let map = maps.build(&data, id, 0).unwrap();
        assert_eq!((map.width(), map.height()), (24, 24));
        let spot = map.at(marker).unwrap();
        assert_eq!(spot.terrain.id, "b");
        assert_eq!(spot.furniture.unwrap().id, "bench");
        assert_eq!(map.at(p(1, 1)).unwrap().terrain.id, "a");
    }
}

/// Shared ids select a complete map. The default weight is 1000, so a 3000 variant gets three parts.
#[test]
fn shared_ids_and_weighted_variants() {
    let shared = flat(json!(["north", "south"]), "a");
    let mut variant = flat(json!("north"), "b");
    variant["weight"] = json!(3000);
    let (data, maps) = fixture(vec![shared, variant]).unwrap();
    let tile = |id, seed| {
        maps.build(&data, id, seed)
            .unwrap()
            .at(p(23, 23))
            .unwrap()
            .terrain
            .symbol
    };
    // These seeds land on either side of the 1000-ticket boundary, including the last quarter.
    for (seed, symbol) in [(4, '.'), (1, ','), (0, ','), (4, '.')] {
        assert_eq!(tile("north", seed), symbol);
        assert_eq!(tile("south", seed), '.');
    }
}

/// Validating only the seed-zero preview would miss the broken first variant.
#[test]
fn validation_checks_unselected_variants() {
    let mut valid = flat(json!("house"), "a");
    valid["weight"] = json!(3000);
    let (data, maps) = fixture(vec![flat(json!("house"), "missing_tile"), valid]).unwrap();
    assert!(maps.build(&data, "house", 0).is_ok());
    let error = format!("{:#}", maps.validate(&data).unwrap_err());
    assert!(
        error.contains("maps.json") && error.contains("missing_tile"),
        "{error}"
    );
}

/// Records outside the preview subset must not become selectable, even when their rows are valid.
#[test]
fn excluded_records_do_not_pollute_the_index() {
    let mut records = vec![flat(json!("enabled"), "a")];
    for (key, value) in [
        ("weight", json!(0)),
        ("weight", json!(-1)),
        ("disabled", json!(true)),
        ("method", json!("lua")),
    ] {
        let mut record = flat(json!("excluded"), "b");
        record[key] = value;
        records.push(record);
    }
    let mut rotated = flat(json!("rotated"), "b");
    rotated["object"]["rotation"] = json!(1);
    records.push(rotated);
    let (_, maps) = fixture(records).unwrap();
    assert_eq!(maps.record_count(), 1);
    assert_eq!(maps.ids().collect::<Vec<_>>(), ["enabled"]);
}

/// Detect malformed target lists and grids before indexing an unreachable or out-of-bounds section.
#[test]
fn rejects_invalid_targets() {
    for ids in [
        json!(""),
        json!("x\ny"),
        json!([]),
        json!([["left", "right"]]),
        json!([["top"], []]),
        json!(["id", ["other"]]),
    ] {
        let err = fixture(vec![flat(ids.clone(), "a")]).unwrap_err();
        assert!(format!("{err:#}").contains("maps.json"), "{ids} {err:#}");
    }
}

/// Check every selectable 24×24 section, including regional replacements on both layers.
#[test]
#[ignore = "extended release check for all indexed BN sections"]
fn mapgen_id_sweep() {
    let (data, maps) = checkout();
    assert_eq!(maps.ids().len(), 1168);
    for id in maps.ids() {
        let map = maps
            .build(data, id, 42)
            .unwrap_or_else(|err| panic!("{id}: {err:#}"));
        assert_eq!((map.width(), map.height()), (24, 24), "{id}");
        for y in 0..24 {
            for x in 0..24 {
                let cell = map.at(p(x, y)).unwrap();
                assert!(!cell.terrain.id.starts_with("t_region_"), "{id} ({x},{y})");
                if let Some(furn) = cell.furniture {
                    assert!(!furn.id.starts_with("f_region_"), "{id} ({x},{y})");
                }
            }
        }
    }
}
