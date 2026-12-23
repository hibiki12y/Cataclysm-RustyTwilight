//! Public map-library tests for BN's additional overlay and rotation rules.

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::OnceLock;

use crt_core::{Catalog, MapLibrary, Point, SpawnKind};
use serde_json::{json, Value};

const fn p(x: u16, y: u16) -> Point {
    Point { x, y }
}

fn root(id: Value, object: Value) -> Value {
    json!({"type":"mapgen","method":"json","om_terrain":id,"object":object})
}

fn chunk(id: &str, object: Value) -> Value {
    json!({"type":"mapgen","method":"json","nested_mapgen_id":id,"object":object})
}

fn fixture(records: Vec<Value>) -> (Catalog, MapLibrary) {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let dir = std::env::temp_dir().join(format!(
        "crt-nested-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir(&dir).unwrap();
    let mut data = vec![
        json!({"type":"terrain","id":"a","move_cost":2,"name":"grass","symbol":"."}),
        json!({"type":"terrain","id":"b","move_cost":3,"name":"dirt","symbol":","}),
        json!({"type":"terrain","id":"wall","move_cost":0,"name":"wall","symbol":"#","flags":["WALL"]}),
        json!({"type":"furniture","id":"bench","move_cost_mod":1,"name":"bench","symbol":"="}),
        json!({"type":"furniture","id":"chair","move_cost_mod":2,"name":"chair","symbol":"y"}),
        json!({"type":"GENERIC","id":"wood"}),
        json!({"type":"MONSTER","id":"mon_demo"}),
    ];
    data.extend(records);
    fs::write(dir.join("maps.json"), serde_json::to_vec(&data).unwrap()).unwrap();
    let result = Catalog::load_with_maps(&dir);
    fs::remove_dir_all(dir).unwrap();
    result.unwrap()
}

fn checkout() -> &'static (Catalog, MapLibrary) {
    static DATA: OnceLock<(Catalog, MapLibrary)> = OnceLock::new();
    DATA.get_or_init(|| {
        Catalog::load_with_maps(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json"))
            .unwrap()
    })
}

/// A shared extension appears before a legacy variant in the file. Its huge
/// weight must affect only the new id, regardless of load order or seed.
#[test]
fn legacy_variants_keep_their_original_weights() {
    let mut shared = root(json!(["old", "new"]), json!({"fill_ter":"b","rotation":1}));
    shared["weight"] = json!(2_000_000);
    let (data, maps) = fixture(vec![
        shared,
        root(
            json!("old"),
            json!({"rows":vec![".".repeat(24);24],"fill_ter":"a"}),
        ),
        root(json!("old"), json!({"fill_ter":"b"})),
    ]);
    assert_eq!(maps.ids().collect::<Vec<_>>(), ["old"]);
    assert_eq!(maps.additional_ids(&data).collect::<Vec<_>>(), ["new"]);
    assert_eq!(
        (maps.record_count(), maps.additional_record_count(&data)),
        (1, 1)
    );
    for seed in [0, 1, 42, u64::MAX] {
        for (id, tile) in [("old", "a"), ("new", "b")] {
            assert_eq!(
                maps.build(&data, id, seed)
                    .unwrap()
                    .at(p(0, 0))
                    .unwrap()
                    .terrain
                    .id,
                tile
            );
        }
    }
}

/// Rotate a 2×3 room into the second grid section, then rotate the cropped
/// section back. Both spawn layers must land on their corresponding tiles.
#[test]
fn rectangular_overlays_rotate_their_tiles_and_spawns() {
    let (data, maps) = fixture(vec![
        root(
            json!([["null", "east"]]),
            json!({
                "fill_ter":"a","rows":vec![".".repeat(48);24],"rotation":3,
                "furniture":{".":"bench"},
                "place_nested":[{"x":28,"y":7,"chunks":["room"],"rotation":1}]
            }),
        ),
        chunk(
            "room",
            json!({
                "mapgensize":[2,3],"rows":["x.",".y",".."],"rotation":2,
                "terrain":{"x":"b","y":"t_null"},"furniture":{"x":"f_null"},
                "item":{"x":{"item":"wood","amount":2}},
                "nested":{"y":{"chunks":["seat"]}}
            }),
        ),
        chunk(
            "seat",
            json!({
                "mapgensize":[1,1],"place_furniture":[{"x":0,"y":0,"furn":"chair"}],
                "place_monster":[{"x":0,"y":0,"monster":"mon_demo"}]
            }),
        ),
    ]);
    assert_eq!(maps.additional_ids(&data).collect::<Vec<_>>(), ["east"]);
    let sample = maps.build_populated(&data, "east", 42).unwrap();
    let tile = |at| {
        let cell = sample.map.at(at).unwrap();
        (
            cell.terrain.id.as_str(),
            cell.furniture.unwrap().id.as_str(),
        )
    };
    assert_eq!(tile(p(7, 17)), ("b", "bench"));
    assert_eq!(tile(p(8, 18)), ("a", "chair"));
    assert_eq!(tile(p(7, 18)), ("a", "bench"));
    assert_eq!(
        sample
            .spawns
            .iter()
            .map(|s| (s.id.as_str(), s.count, s.position))
            .collect::<Vec<_>>(),
        [("wood", 2, p(7, 17)), ("mon_demo", 1, p(8, 18))]
    );
}

/// Without rows, the target grid still determines the bounds. A sparse
/// placement belongs to the southeast section, even with two grid holes.
#[test]
fn grid_dimensions_also_apply_to_fill_only_maps() {
    let (data, maps) = fixture(vec![root(
        json!([["nw", "null"], ["null", "se"]]),
        json!({"fill_ter":"a","place_terrain":[{"x":47,"y":24,"ter":"b"}],
               "place_item":[{"x":47,"y":24,"item":"wood"}]}),
    )]);
    let nw = maps.build_populated(&data, "nw", 0).unwrap();
    let se = maps.build_populated(&data, "se", 0).unwrap();
    let corner = p(23, 0);
    assert_eq!(nw.map.at(corner).unwrap().terrain.id, "a");
    assert!(nw.spawns.is_empty());
    assert_eq!(se.map.at(corner).unwrap().terrain.id, "b");
    assert_eq!(se.spawns.len(), 1);
    assert_eq!(se.spawns[0].position, corner);
}

/// A nested entry inside mapping is sufficient to request the new renderer.
/// Check the second symbol too, so an overlay cannot leak across the row.
#[test]
fn mapping_alone_can_embed_a_chunk() {
    let mut rows = vec![".".repeat(24); 24];
    rows[0].replace_range(0..1, "x");
    let (data, maps) = fixture(vec![
        root(
            json!("embed"),
            json!({"fill_ter":"a","rows":rows,
            "mapping":{"x":{"nested":{"chunks":["dot"]}}}}),
        ),
        chunk(
            "dot",
            json!({"mapgensize":[1,1],"rows":["."],"terrain":{".":"b"}}),
        ),
    ]);
    let map = maps.build(&data, "embed", 0).unwrap();
    assert_eq!(map.at(p(0, 0)).unwrap().terrain.id, "b");
    assert_eq!(map.at(p(1, 0)).unwrap().terrain.id, "a");
}

/// An inherited mapping expands before inline nested symbols. Unused vehicle
/// symbols are harmless, but a map that draws one cannot be advertised.
#[test]
fn named_and_inline_overlay_keys_stack_in_order() {
    let mut rows = vec![".".repeat(24); 24];
    rows[1].replace_range(2..3, "x");
    let mut object = json!({"fill_ter":"a","rows":rows,"rotation":0,"palettes":["base"],
        "nested":{"x":{"chunks":["seat"]}}});
    let valid = root(json!("valid"), object.clone());
    object["rows"][1] = json!("v".repeat(24));
    let (data, maps) = fixture(vec![
        valid,
        root(json!("vehicle"), object),
        json!({"type":"palette","id":"base","mapping":{"x":{"nested":{"chunks":["bench"]}}},
            "vehicles":{"v":{"vehicle":"car"}}}),
        chunk(
            "bench",
            json!({"mapgensize":[1,1],"rows":["b"],"terrain":{"b":"b"},
            "furniture":{"b":"bench"},"item":{"b":{"item":"wood"}}}),
        ),
        chunk(
            "seat",
            json!({"mapgensize":[1,1],"place_furniture":[{"furn":"chair","x":0,"y":0}]}),
        ),
    ]);
    assert_eq!(maps.additional_ids(&data).collect::<Vec<_>>(), ["valid"]);
    let sample = maps.build_populated(&data, "valid", 0).unwrap();
    let cell = sample.map.at(p(2, 1)).unwrap();
    assert_eq!(cell.terrain.id, "b");
    assert_eq!(cell.furniture.unwrap().id, "chair");
    assert_eq!(sample.spawns.len(), 1);
    assert_eq!(sample.spawns[0].position, p(2, 1));
}

/// A bare chunk has weight 100, as does the explicit null. The independent
/// second roll selects one of the 1000:3000 variants of the chosen chunk.
#[test]
fn null_and_two_stage_weights_are_seeded() {
    let mut heavy = chunk(
        "pair",
        json!({"mapgensize":[1,1],"rows":["."],"terrain":{".":"wall"}}),
    );
    heavy["weight"] = json!(3000);
    let (data, maps) = fixture(vec![
        root(
            json!("sample"),
            json!({"fill_ter":"a","place_nested":[{"x":0,"y":0,"chunks":["pair",["null",100]]}]}),
        ),
        chunk(
            "pair",
            json!({"mapgensize":[1,1],"rows":["."],"terrain":{".":"b"}}),
        ),
        heavy,
    ]);
    for (seed, tile) in [(0, "a"), (1, "b"), (3, "wall"), (1, "b")] {
        assert_eq!(
            maps.build(&data, "sample", seed)
                .unwrap()
                .at(p(0, 0))
                .unwrap()
                .terrain
                .id,
            tile
        );
    }
}

/// The set phase covers both endpoints. Rows then terrain objects may replace
/// the result before the row furniture and explicit furniture finish painting.
#[test]
fn set_lines_squares_and_object_phases_preserve_layer_order() {
    let mut rows = vec![".".repeat(24); 24];
    rows[2].replace_range(2..5, "xyz");
    let (data, maps) = fixture(vec![root(
        json!("paint"),
        json!({
            "fill_ter":"a","rows":rows,"terrain":{"x":"a"},"furniture":{"y":"chair","z":"chair"},
            "set":[
                {"square":"terrain","id":"b","x":4,"y":3,"x2":1,"y2":1},
                {"point":"furniture","id":"bench","x":1,"y":2},
                {"line":"furniture","id":"bench","x":5,"y":5,"x2":1,"y2":5},
                {"point":"terrain","id":"wall","x":5,"y":5,"repeat":0}
            ],
            "place_terrain":[{"ter":"wall","x":1,"y":2},{"ter":"wall","x":3,"y":2}],
            "place_furniture":[{"furn":"bench","x":4,"y":2}]
        }),
    )]);
    let map = maps.build(&data, "paint", 0).unwrap();
    let tile = |x, y| {
        let cell = map.at(p(x, y)).unwrap();
        (
            cell.terrain.id.as_str(),
            cell.furniture.map(|f| f.id.as_str()),
        )
    };
    assert_eq!(tile(1, 1), ("b", None));
    assert_eq!(tile(4, 3), ("b", None));
    assert_eq!(tile(2, 2), ("a", None));
    assert_eq!(tile(1, 2), ("wall", None));
    assert_eq!(tile(3, 2), ("wall", Some("chair")));
    assert_eq!(tile(4, 2), ("b", Some("bench")));
    for x in 1..=5 {
        assert_eq!(tile(x, 5), ("a", Some("bench")));
    }
    assert_eq!(tile(6, 5), ("a", None));
}

/// One unsupported or out-of-bounds alternative disqualifies the referencing
/// map. Never renormalize away a rare invalid variant, a cycle or neighbors.
#[test]
fn unsupported_dependencies_do_not_enter_the_index() {
    let mut records = vec![
        chunk("mixed", json!({"mapgensize":[1,1],"rows":["."]})),
        chunk("mixed", json!({"mapgensize":[1,1],"place_vehicles":[]})),
        chunk(
            "loop",
            json!({"mapgensize":[1,1],"place_nested":[{"x":0,"y":0,"chunks":["loop"]}]}),
        ),
        chunk("wide", json!({"mapgensize":[2,1],"rows":[".."]})),
        root(
            json!("radiation"),
            json!({"fill_ter":"a","set":[{"point":"radiation","x":1,"y":0,"amount":3}]}),
        ),
        root(
            json!("conditional"),
            json!({"fill_ter":"a","place_nested":[
            {"chunks":["wide"],"x":0,"y":0,"neighbors":{"north":"road"}}]}),
        ),
        root(
            json!("rotated"),
            json!({"fill_ter":"a","place_nested":[
            {"chunks":["wide"],"x":0,"y":23,"rotation":[0,1]}]}),
        ),
        root(
            json!("seam"),
            json!({"fill_ter":"a","rows":vec![".".repeat(48);24],
            "place_nested":[{"chunks":["wide"],"x":23,"y":0}]}),
        ),
    ];
    records.last_mut().unwrap()["om_terrain"] = json!([["seam", "other"]]);
    for id in ["missing", "mixed", "loop", "wide"] {
        records.push(root(
            json!(id),
            json!({"fill_ter":"a","place_nested":[
            {"chunks":[["null",100000],[id,1]],"x":23,"y":0}]}),
        ));
    }
    let (data, maps) = fixture(records);
    assert_eq!(maps.additional_ids(&data).len(), 0);
    assert_eq!(maps.additional_record_count(&data), 0);
    assert!(maps.build(&data, "loop", 0).is_err());
}

/// Runtime expansion also needs a shared budget for repeated empty chunks.
/// These two levels alone would otherwise request billions of null placements.
#[test]
fn repeated_null_placements_share_the_work_budget() {
    let (data, maps) = fixture(vec![
        root(
            json!("large"),
            json!({"fill_ter":"a","place_nested":[
            {"x":0,"y":0,"repeat":65535,"chunks":["child"]}]}),
        ),
        chunk(
            "child",
            json!({"mapgensize":[1,1],"place_nested":[
            {"x":0,"y":0,"repeat":65535,"chunks":["null"]}]}),
        ),
    ]);
    let err = maps.build(&data, "large", 42).unwrap_err();
    assert!(
        format!("{err:#}").contains("expansion too large"),
        "{err:#}"
    );
}

/// The jewelry roof uses two sparse furniture chunks and one terrain chunk.
/// The substation roof reverses the gutter position with a fixed half-turn.
#[test]
fn checkout_extends_the_index_without_changing_old_ids() {
    let (data, maps) = checkout();
    let old = maps.ids().collect::<BTreeSet<_>>();
    let extra = maps.additional_ids(data).collect::<Vec<_>>();
    assert_eq!((maps.record_count(), old.len()), (1281, 2261));
    assert_eq!(
        (maps.additional_record_count(data), extra.len()),
        (232, 240)
    );
    assert!(extra.windows(2).all(|w| w[0] < w[1]));
    assert!(extra.iter().all(|id| *id != "null" && !old.contains(id)));
    let jewelry = maps.build(data, "s_jewelry_roof", 0).unwrap();
    assert_eq!(jewelry.at(p(8, 10)).unwrap().terrain.id, "t_switchgear_s");
    assert_eq!(jewelry.at(p(8, 11)).unwrap().terrain.id, "t_sai_box");
    for (at, id) in [
        (p(18, 19), "f_vent_pipe"),
        (p(7, 21), "f_cellphone_booster"),
    ] {
        assert_eq!(jewelry.at(at).unwrap().furniture.unwrap().id, id);
    }
    let roof = maps.build(data, "pwr_sub_s_roof", 0).unwrap();
    assert_eq!(roof.at(p(3, 9)).unwrap().terrain.id, "t_gutter_drop");
    assert_eq!(roof.at(p(20, 14)).unwrap().terrain.id, "t_open_air");
}

/// Exercise every additional section with four seeds, checking final coordinates,
/// regional replacement and the separate item and monster totals at seed 42.
#[test]
#[ignore = "extended release check for additional BN sections"]
fn additional_mapgen_id_sweep() {
    let (data, maps) = checkout();
    let mut sections = [0; 2];
    let mut placements = [0; 2];
    for id in maps.additional_ids(data) {
        for seed in [0, 1, 42, u64::MAX] {
            let sample = maps
                .build_populated(data, id, seed)
                .unwrap_or_else(|e| panic!("{id} {seed}: {e:#}"));
            assert_eq!((sample.map.width(), sample.map.height()), (24, 24), "{id}");
            let mut seen = [false; 2];
            for spawn in sample.spawns {
                assert!(
                    sample.map.at(spawn.position).is_some() && spawn.count > 0,
                    "{id}: {spawn:?}"
                );
                let (i, known) = match spawn.kind {
                    SpawnKind::Item => (0, data.has_item(&spawn.id)),
                    SpawnKind::Monster => (1, data.has_monster(&spawn.id)),
                };
                assert!(known, "{id}: {spawn:?}");
                if seed == 42 {
                    seen[i] = true;
                    placements[i] += 1;
                }
            }
            for i in 0..2 {
                sections[i] += usize::from(seen[i]);
            }
            for y in 0..24 {
                for x in 0..24 {
                    let cell = sample.map.at(p(x, y)).unwrap();
                    assert!(!cell.terrain.id.starts_with("t_region_"), "{id} {seed}");
                    if let Some(f) = cell.furniture {
                        assert!(!f.id.starts_with("f_region_"), "{id} {seed}");
                    }
                }
            }
        }
    }
    assert_eq!(sections, [50, 36]);
    assert_eq!(placements, [2695, 490]);
}
