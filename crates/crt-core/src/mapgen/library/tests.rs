use serde_json::{json, Value};

use super::MapLibrary;
use crate::Catalog;

/// Load a catalog and its maps from a directory with these records.
fn load(name: &str, records: &[Value]) -> (Catalog, MapLibrary) {
    let dir = std::env::temp_dir().join(format!("crt-maps-{}-{name}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    let mut data = vec![
        json!({"type": "terrain", "id": "a", "move_cost": 2, "name": "grass", "symbol": "."}),
        json!({"type": "furniture", "id": "f_sign", "move_cost_mod": 1, "name": "sign", "symbol": "P"}),
        json!({"type": "GENERIC", "id": "wood"}),
        json!({"type": "GENERIC", "id": "tome"}),
        json!({"type": "GENERIC", "id": "mon_wolf"}),
        json!({"type": "MONSTER", "id": "mon_wolf"}),
    ];
    data.extend_from_slice(records);
    std::fs::write(dir.join("maps.json"), json!(data).to_string()).unwrap();
    let result = Catalog::load_with_start_maps(&dir);
    std::fs::remove_dir_all(dir).unwrap();
    result.unwrap()
}

fn map(id: &str, extra: Value) -> Value {
    let mut object = json!({"fill_ter": "a", "place_nested": []});
    let extra = extra.as_object().unwrap().clone();
    object.as_object_mut().unwrap().extend(extra);
    json!({"type": "mapgen", "method": "json", "om_terrain": id, "object": object})
}

/// Magic adds items and monsters after the maps were read. Mark the item "tome"
/// and the monster "mon_wolf" as such. A map or a chunk that places one of them
/// is then unavailable, as it was when the check ran before magic. The same
/// word in a comment, on a sign or as an id of the other kind changes nothing.
#[test]
fn only_a_placed_later_id_makes_a_map_unavailable() {
    let spot = |key: &str, id: &str| json!({key: id, "x": 1, "y": 1});
    let mut records = vec![
        map("comment", json!({"//": "tome"})),
        map(
            "sign",
            json!({"place_signs": [{"signage": "tome", "x": 3, "y": 3}]}),
        ),
        map(
            "other_kind",
            json!({"place_item": [spot("item", "mon_wolf")]}),
        ),
        map("item", json!({"place_item": [spot("item", "tome")]})),
        map("loot", json!({"place_loot": [spot("item", "tome")]})),
        map(
            "list",
            json!({"place_items": [
                {"item": {"items": [["wood", 1], ["tome", 1]]}, "x": 1, "y": 1}
            ]}),
        ),
        map(
            "monster",
            json!({"place_monster": [spot("monster", "mon_wolf")]}),
        ),
        map(
            "parent",
            json!({"place_nested": [{"chunks": ["room"], "x": 1, "y": 1}]}),
        ),
    ];
    records.push(
        json!({"type": "mapgen", "method": "json", "nested_mapgen_id": "room",
        "object": {"mapgensize": [1, 1], "rows": ["."], "terrain": {".": "a"},
                   "item": {".": {"item": "tome"}}}}),
    );
    for later in [false, true] {
        let (mut data, maps) = load(&format!("later-{later}"), &records);
        if later {
            data.late.items.insert("tome".to_owned());
            data.late.monsters.insert("mon_wolf".to_owned());
        }
        for (id, uses) in [
            ("comment", false),
            ("sign", false),
            ("other_kind", false),
            ("item", true),
            ("loot", true),
            ("list", true),
            ("monster", true),
            ("parent", true),
        ] {
            assert_eq!(maps.has_start(&data, id), !(later && uses), "{id} {later}");
            // The plain index does not support signs at all.
            let plain = id != "sign" && !(later && uses);
            assert_eq!(maps.has_map(&data, id), plain, "{id} {later}");
        }
    }
}

/// A library keeps the first answer about each map. With the catalog of
/// another load that answer could be wrong, so the mistake has to be loud.
#[test]
#[cfg(debug_assertions)]
#[should_panic(expected = "loaded with another catalog")]
fn maps_refuse_another_catalog() {
    let records = [map("field", json!({}))];
    let (data, maps) = load("owner", &records);
    assert!(maps.has_start(&data, "field"));
    let (other, _) = load("other", &records);
    maps.has_start(&other, "field");
}
