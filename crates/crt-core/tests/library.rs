//! Exercise the public map index using both the BN checkout and small, isolated JSON files.

use std::fs;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::OnceLock;

use crt_core::{Catalog, MapLibrary, MapSpec, Point, SpawnKind};
use serde_json::{json, Value};

fn checkout() -> &'static (Catalog, MapLibrary) {
    static DATA: OnceLock<(Catalog, MapLibrary)> = OnceLock::new();
    DATA.get_or_init(|| {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
        Catalog::load_with_maps(&root).unwrap()
    })
}

fn fixture(records: Vec<Value>) -> anyhow::Result<(Catalog, MapLibrary)> {
    let mut data = vec![
        json!({"type":"terrain","id":"a","move_cost":2,"name":"grass","symbol":"."}),
        json!({"type":"terrain","id":"b","move_cost":3,"name":"dirt","symbol":","}),
        json!({"type":"furniture","id":"bench","move_cost_mod":1,"name":"bench","symbol":"="}),
    ];
    data.extend(records);
    load_file("maps.json", &serde_json::to_string(&data)?)
}

fn load_file(name: &str, text: &str) -> anyhow::Result<(Catalog, MapLibrary)> {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let dir = std::env::temp_dir().join(format!(
        "crt-library-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir(&dir)?;
    let result = fs::write(dir.join(name), text)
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

/// BN permits comments and trailing commas only in JSONC. Preserve quoted markers and escapes.
#[test]
fn jsonc_definitions_and_strict_json() {
    let text = r#"// start
        [ /* 여러 줄
          comment **/ {"type":"terrain","id":"a","name":"x \" // /* */","symbol":".","move_cost":2,},
          {"type":"MONSTER","id":"mon_demo"}, // another comment
          {"type":"GENERIC","id":"wood"}, /* trailing comma */ ] // no newline"#;
    let (data, _) = load_file("test.jsonc", text).unwrap();
    assert_eq!(data.terrain("a").unwrap().name, "x \" // /* */");
    assert!(data.has_monster("mon_demo") && data.has_item("wood"));
    assert!(!data.has_monster("wood") && !data.has_item("mon_demo"));
    assert!(load_file("test.json", text).is_err());
    assert!(Catalog::from_json(text).is_err());
}

/// Malformed JSONC must report its source path even if a full record precedes the broken token.
#[test]
fn malformed_jsonc_identifies_the_file() {
    let valid = r#"{"type":"terrain","id":"a","name":"a","symbol":".","move_cost":2}"#;
    for tail in [" /* unfinished", " /", " /*/", " # shell", ",", " {"] {
        let err = load_file("broken.jsonc", &format!("{valid}{tail}")).unwrap_err();
        assert!(
            format!("{err:#}").contains("broken.jsonc"),
            "{tail} {err:#}"
        );
    }
}

/// Reject empty or non-printable ids at the definition, before they reach a terminal preview.
#[test]
fn item_and_monster_ids_are_checked() {
    for kind in ["GENERIC", "MONSTER"] {
        for id in [
            json!(""),
            json!("x\ny"),
            json!("\u{1b}[2J"),
            json!(null),
            json!(123),
        ] {
            let err = fixture(vec![json!({"type":kind,"id":id})]).unwrap_err();
            let reason = format!("{err:#}");
            assert!(
                reason.contains("maps.json") && reason.contains("entry 4"),
                "{reason}"
            );
        }
    }
    let (data, _) = fixture(vec![
        json!({"type":"GENERIC","abstract":"wood"}),
        json!({"type":"MONSTER","abstract":"mon_demo"}),
        json!({"type":"item_group","id":"wood"}),
    ])
    .unwrap();
    assert!(!data.has_item("wood") && !data.has_monster("mon_demo"));
}

/// Pin the supported record and distinct id counts separately. Grid holes must never be listed.
#[test]
fn checkout_index_is_sorted_and_unique() {
    let (data, maps) = checkout();
    assert_eq!(data.item_group_count(), 2828);
    assert_eq!(maps.record_count(), 1281);
    let ids: Vec<_> = maps.ids().collect();
    assert_eq!(ids.len(), 2261);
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

/// Compare the cropped sections with one full draw, including the unused northeast quadrant.
#[test]
fn spawns_keep_their_rolls_across_grid_holes() {
    let mut grid = flat(json!([["nw", "null"], ["sw", "se"]]), "a");
    let mut rows = vec![".".repeat(48); 48];
    for (x, y) in [(23, 23), (24, 23), (23, 24), (24, 24)] {
        rows[y].replace_range(x..x + 1, "x");
    }
    grid["object"] = json!({
        "rows":rows, "fill_ter":"a",
        "items":{"x":{"item":"parts","chance":100}},
        "item":{"x":{"item":"wood","amount":[1,100]}},
        "place_loot":[{"group":"parts","x":[24,47],"y":[24,47]}],
        "place_monster":[{"x":[24,47],"y":[24,47],"monster":"mon_demo","pack_size":[1,4]}]
    });
    let spec: MapSpec = serde_json::from_value(grid["object"].clone()).unwrap();
    let (data, maps) = fixture(vec![
        grid,
        json!({"type":"GENERIC","id":"wood"}),
        json!({"type":"GENERIC","id":"nail"}),
        json!({"type":"item_group","id":"parts","subtype":"collection",
            "items":[{"item":"nail","count":[1,50]},"wood"]}),
        json!({"type":"MONSTER","id":"mon_demo"}),
    ])
    .unwrap();
    for seed in [0, 42, u64::MAX] {
        let all = spec.build_populated(&data, seed).unwrap().spawns;
        // Four corners each draw a two-entry collection and a single item. The southeast
        // also receives an explicit collection and a monster at independent coordinates.
        assert_eq!(all.len(), 15);
        for (id, index, local) in [
            ("se", 9, p(0, 0)),
            ("sw", 6, p(23, 0)),
            ("nw", 0, p(23, 23)),
        ] {
            let spawns = maps.build_populated(&data, id, seed).unwrap().spawns;
            assert_eq!(spawns.len(), if id == "se" { 6 } else { 3 });
            for (offset, item) in ["nail", "wood", "wood"].into_iter().enumerate() {
                assert_eq!(spawns[offset].position, local);
                assert_eq!(spawns[offset].count, all[index + offset].count);
                assert_eq!(spawns[offset].id, item);
            }
            if id == "se" {
                assert_eq!(spawns[3].position, spawns[4].position);
                for (spawn, mut expected) in spawns[3..].iter().zip(all[12..].iter().cloned()) {
                    expected.position.x -= 24;
                    expected.position.y -= 24;
                    assert_eq!(*spawn, expected);
                }
            }
        }
    }
}

/// The television sits on the east seam. All three turrets belong to the southern section.
#[test]
fn checkout_placements_use_section_coordinates() {
    let (data, maps) = checkout();
    let positions = |id, target: &str| {
        maps.build_populated(data, id, 42)
            .unwrap()
            .spawns
            .into_iter()
            .filter(|s| s.id == target)
            .map(|s| s.position)
            .collect::<Vec<_>>()
    };
    assert!(positions("urban_13_5", "television").is_empty());
    assert_eq!(positions("urban_13_6", "television"), [p(0, 19)]);
    assert!(positions("aircraft_carrier_1a_3", "mon_turret_medium").is_empty());
    assert_eq!(
        positions("aircraft_carrier_2a_3", "mon_turret_medium"),
        [p(5, 10), p(3, 11), p(3, 13)]
    );
}

/// Group references and the rooftop sniper both require definitions from feral_humans.jsonc.
#[test]
fn checkout_monsters_include_jsonc() {
    let (data, maps) = checkout();
    assert!(data.has_monster("mon_feral_labsecurity_9mm"));
    assert!(data.has_monster("mon_feral_soldier_sniper"));
    let roof = maps
        .build_populated(data, "mil_barracks_roof_2", 42)
        .unwrap();
    assert!(roof.spawns.iter().any(|s| s.kind == SpawnKind::Monster
        && s.id == "mon_feral_soldier_sniper"
        && s.position == p(17, 21)));
}

/// A lab cell's three item rules must coexist. The four zombie symbols are independent of rolls.
#[test]
fn lab_cells_preserve_each_placement() {
    let (data, maps) = checkout();
    for seed in [0, 42] {
        let spawns = maps
            .build_populated(data, "lab_escape_cells", seed)
            .unwrap()
            .spawns;
        let zombies: Vec<_> = spawns
            .iter()
            .filter(|s| s.kind == SpawnKind::Monster)
            .map(|s| (s.position, s.id.as_str(), s.count))
            .collect();
        assert_eq!(
            zombies,
            [p(1, 21), p(5, 21), p(15, 22), p(19, 22)].map(|pos| (pos, "mon_zombie", 1))
        );
        for x in [3, 7, 11, 15, 19] {
            let items: Vec<_> = spawns
                .iter()
                .filter(|s| s.position == p(x, 18))
                .map(|s| s.id.as_str())
                .collect();
            assert_eq!(
                items,
                ["bottle_plastic", "can_food_unsealed", "steel_chunk"]
            );
        }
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
    for key in [
        "rotation",
        "liquids",
        "place_fields",
        "place_vehicles",
        "nested",
    ] {
        let mut excluded = flat(json!(key), "b");
        excluded["object"][key] = json!(1);
        records.push(excluded);
    }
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

/// Check every 24×24 section, including regional replacements and all placement references.
#[test]
#[ignore = "extended release check for all indexed BN sections"]
fn mapgen_id_sweep() {
    let (data, maps) = checkout();
    assert_eq!(maps.ids().len(), 2261);
    let mut sections = [0; 2];
    let mut placements = [0; 2];
    for id in maps.ids() {
        let generated = maps
            .build_populated(data, id, 42)
            .unwrap_or_else(|err| panic!("{id}: {err:#}"));
        let map = generated.map;
        assert_eq!((map.width(), map.height()), (24, 24), "{id}");
        let mut present = [false; 2];
        for spawn in &generated.spawns {
            assert!(map.at(spawn.position).is_some(), "{id}: {spawn:?}");
            assert!(spawn.count > 0, "{id}: {spawn:?}");
            let (layer, known) = match spawn.kind {
                SpawnKind::Item => (0, data.has_item(&spawn.id)),
                SpawnKind::Monster => (1, data.has_monster(&spawn.id)),
            };
            assert!(known, "{id}: {spawn:?}");
            present[layer] = true;
            placements[layer] += 1;
        }
        for layer in 0..2 {
            sections[layer] += i32::from(present[layer]);
        }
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
    assert_eq!(sections, [781, 581]);
    assert_eq!(placements, [31_254, 4072]);
}
