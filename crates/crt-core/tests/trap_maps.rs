//! Trap catalog projections and sparse placement under each map transform.
use crt_core::{overmap::SiteCatalog, Catalog, MapLibrary, Point};
use serde_json::json;
use std::path::Path;

fn point(x: u16, y: u16) -> Point {
    Point { x, y }
}

fn fixture(with_traps: bool) -> (Catalog, MapLibrary, SiteCatalog) {
    let mut rows = vec![".".repeat(48); 24];
    rows[3].replace_range(2..3, "a");
    rows[6].replace_range(27..28, "b");
    rows[8].replace_range(28..29, "c");
    let mut main = json!({
        "fill_ter":"floor","rows":rows,"rotation":1,"palettes":["test"],
        "place_nested":[{"chunks":["hazard"],"x":29,"y":4,"rotation":1}],
        "place_fields":[{"field":"fd_smoke","x":[31,40],"y":[7,11],"repeat":4}],
        "place_item":[{"item":"nail","x":[25,36],"y":[10,19],"amount":[1,5]}]
    });
    if with_traps {
        main["mapping"] = json!({"b":{"traps":{"trap":"tr_b"}}});
        main["traps"] = json!({"c":[["tr_a",5],{"trap":"tr_b"}]});
        main["place_traps"] = json!([{"trap":"tr_a","x":[31,38],"y":[10,19],"repeat":[4,9]}]);
        main["set"] = json!([
            {"point":"trap","id":"tr_b","x":1,"y":1},
            {"line":"trap","id":"tr_a","x":3,"y":3,"x2":5,"y2":3},
            {"line":"trap","id":"tr_b","x":12,"y":12,"x2":10,"y2":10},
            {"line":"trap","id":"tr_a","x":14,"y":12,"x2":14,"y2":12},
            {"square":"trap","id":"tr_b","x":6,"y":6,"x2":7,"y2":7},
            {"point":"trap","id":"tr_null","x":7,"y":6}
        ]);
    }
    let content = json!([
        {"type":"terrain","id":"floor","name":"ground","symbol":".","move_cost":2},
        {"type":"GENERIC","id":"nail"},
        {"type":"trap","id":"tr_a","name":"barbs","symbol":"^","visibility":1,"avoidance":6,"difficulty":0,"action":"board"},
        {"type":"trap","id":"tr_b","copy-from":"tr_a","name":"shards","action":"glass"},
        {"type":"palette","id":"test","traps":{"a":"tr_a"}},
        {"type":"mapgen","method":"json","nested_mapgen_id":"hazard","object":{"mapgensize":[2,1],
            "place_traps":[{"trap":"tr_b","x":1,"y":0}]}},
        {"type":"mapgen","method":"json","om_terrain":[["a","b"]],"object":main},
        {"type":"mapgen","method":"json","om_terrain":"bad_x","object":{"fill_ter":"floor","place_traps":[{"trap":"tr_a","x":24,"y":2}]}},
        {"type":"mapgen","method":"json","om_terrain":"bad_id","object":{"fill_ter":"floor","place_traps":[{"trap":"unknown","x":1,"y":2}]}},
        {"type":"city_building","id":"both","overmaps":[{"point":[-1,0,0],"overmap":"a_north"},{"point":[0,0,0],"overmap":"b_west"}]}
    ]);
    let dir = std::env::temp_dir().join(format!("crt-traps-{}-{with_traps}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    std::fs::write(dir.join("test.json"), content.to_string()).unwrap();
    let (catalog, maps) = Catalog::load_with_start_maps(&dir).unwrap();
    let sites = SiteCatalog::load(&dir).unwrap();
    std::fs::remove_dir_all(dir).unwrap();
    (catalog, maps, sites)
}

/// Rotate a nested pair, crop a sibling and rotate its OMT back on the floor.
/// Trap, item and weather rolls must remain independent for older campaigns.
#[test]
fn traps_follow_nested_crop_facing_and_independent_random_streams() {
    let (data, maps, sites) = fixture(true);
    for id in ["bad_id", "bad_x"] {
        assert!(maps.build_start(&data, id, 42).is_err());
    }
    let a = maps.build_start(&data, "a", 42).unwrap();
    let traps = a.map.initial_traps();
    assert_eq!(traps.len(), 10);
    // Undo the clockwise rotation to compare both line endpoints with BN.
    let at = |x: u16, y: u16| {
        traps
            .iter()
            .find(|t| t.position == point(23 - y, x))
            .map(|t| t.id)
    };
    assert_eq!(at(3, 3), None);
    assert_eq!(at(4, 3), Some("tr_a"));
    assert_eq!(at(5, 3), Some("tr_a"));
    assert_eq!(at(10, 10), None);
    assert_eq!(at(11, 11), Some("tr_b"));
    assert_eq!(at(12, 12), Some("tr_b"));
    assert_eq!(at(14, 12), Some("tr_a"));
    assert!(traps
        .iter()
        .any(|t| t.id == "tr_a" && t.position == point(20, 2)));
    assert!(traps
        .iter()
        .any(|t| t.id == "tr_b" && t.position == point(22, 1)));
    assert!(!traps.iter().any(|t| t.position == point(17, 7)));
    let b = maps.build_start(&data, "b", 42).unwrap();
    let active = b.map.initial_traps();
    assert!(active
        .iter()
        .any(|t| t.id == "tr_b" && t.position == point(17, 3)));
    assert!(active
        .iter()
        .any(|t| t.id == "tr_b" && t.position == point(18, 5)));
    let (plain, base, _) = fixture(false);
    let reference = base.build_start(&plain, "b", 42).unwrap();
    assert_eq!(b.spawns, reference.spawns);
    assert_eq!(b.map.initial_fields(), reference.map.initial_fields());
    let floor = sites.build_floor(&data, &maps, "both", 0, 42).unwrap();
    let all = floor.generated.map.initial_traps();
    assert_eq!(all.len(), traps.len() + active.len());
    assert!(all
        .iter()
        .any(|t| t.id == "tr_b" && t.position == point(29, 5)));
    assert!(all
        .iter()
        .any(|t| t.id == "tr_b" && t.position == point(27, 6)));
    assert!(all.iter().any(|t| t.position == point(28, 8)));
}

/// Read all six BN files containing traps. Verify the inherited terrain
/// link and distinguish the live ammunition from spent trigger components.
#[test]
fn bundled_traps_and_terrain_keep_their_resolved_definitions() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
    let (data, maps) = Catalog::load_with_start_maps(&root).unwrap();
    assert_eq!(data.traps().len(), 77);
    assert_eq!(
        data.terrain("t_pit_spiked").unwrap().trap.as_deref(),
        Some("tr_spike_pit")
    );
    let trap = data.trap("tr_shotgun_2").unwrap();
    assert_eq!(trap.drops[2].item, "shot_00");
    assert_eq!(trap.drops[2].quantity, 2);
    assert_eq!(trap.trigger_items[2].item, "shot_hull");
    // The stock 10% restaurant line omits (14,13), even though the
    // surrounding terrain includes that square.
    let restaurant = maps.build_start(&data, "s_restaurant_fast", 10).unwrap();
    let line = restaurant.map.initial_traps();
    assert_eq!(line.len(), 2);
    assert!(line.iter().all(|t| t.id == "tr_beartrap"));
    assert_eq!(line[0].position, point(15, 13));
    assert_eq!(line[1].position, point(16, 13));
    // Sample each mapgen input form in actual campaign maps.
    for (map, count, first) in [
        ("house_detatched9", 1, "tr_nailboard"),
        ("bandit_garage_1", 24, "tr_landmine_buried"),
        ("central_lab_perimeter_edge", 11, "tr_landmine_buried"),
        ("ws_survivor_bunker_f-1", 6, "tr_tripwire"),
        ("spider_pit", 15, "tr_sinkhole"),
        ("house_prepper2", 20, "tr_shotgun_2"),
    ] {
        let site = maps.build_start(&data, map, 42).unwrap();
        let placements = site.map.initial_traps();
        assert_eq!(placements.len(), count, "{map}");
        assert_eq!(placements[0].id, first, "{map}");
    }
}
