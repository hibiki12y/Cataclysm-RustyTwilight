use serde_json::{json, Value};

use super::MapLibrary;
use crate::Catalog;
use crate::{
    catalog::checkout::checkout,
    mapgen::{paint, LabRules},
    Neighbors, Point,
};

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

/// These BN maps used to turn into open ground when a single child failed.
/// Check each weighted variant and draw the rotated sections through world creation.
#[test]
fn scenario_repairs_preserve_the_legacy_map_lists() {
    let (data, maps) = checkout();
    let rules = maps.rules.as_ref().unwrap();
    for (id, variants, weight) in [
        ("bungalow20", 1, 1000),
        ("bungalow15", 1, 1000),
        ("cs_car_showroom", 1, 1000),
        ("2StoryModern04_1_1", 1, 250),
        ("2StoryModern04_1_2", 1, 250),
        ("lab_escape_entrance", 3, 100),
        ("lab_maintenance_z-2&3_A", 3, 200),
        ("lab_maintenance_z-2&3_B", 3, 200),
        ("mall_a_19", 1, 1000),
        ("mall_a_20", 1, 1000),
        ("mall_a_21", 1, 1000),
        ("mall_a_22", 1, 1000),
    ] {
        assert!(!maps.has_start(data, id), "{id}");
        assert!(!maps.has_ruled(data, id), "{id}");
        let weights: Vec<_> = rules.special(data, id).map(|(_, n)| n).collect();
        assert_eq!(weights, vec![weight; variants], "{id}");
        let name = format!("{id}_east");
        let tile = maps
            .scenario_tile(
                data,
                &name,
                &Neighbors::default(),
                (42, -1),
                LabRules::Beside,
            )
            .unwrap();
        assert_eq!((tile.map.width(), tile.map.height()), (24, 24));
        assert!(tile
            .spawns
            .iter()
            .all(|s| tile.map.at(s.position).is_some()));
        assert_eq!(tile.map.section.as_ref().unwrap().turns, 1);
    }
}

/// Several houses use the same nested backyard. Keep all three original
/// floor plans and their relative chances when loading the repaired chunk.
#[test]
fn scenario_backyards_keep_their_weights() {
    let (data, maps) = checkout();
    let rules = maps.rules.as_ref().unwrap();
    let weights = rules
        .special(data, "house_fence04")
        .map(|(_, w)| w)
        .collect::<Vec<_>>();
    assert_eq!(weights, [25, 15, 25]);
}

/// The escape rooms need the original conditional stair and the brute that
/// can break the cell glass. Change only the overmap tile above the entrance.
#[test]
fn scenario_escape_entrance_keeps_its_neighbor_rules() {
    let (data, maps) = checkout();
    for above in ["lab_stairs", "empty_rock"] {
        let around = Neighbors::default()
            .with("north", "lab_escape_cells")
            .with("above", above);
        for seed in 0..12 {
            let tile = maps
                .scenario_tile(
                    data,
                    "lab_escape_entrance",
                    &around,
                    (seed, -1),
                    LabRules::Beside,
                )
                .unwrap();
            let has_stairs = paint::points((24, 24))
                .any(|p| tile.map.at(p).unwrap().terrain.id == "t_stairs_up");
            assert_eq!(has_stairs, above == "lab_stairs");
            assert!(tile.spawns.iter().any(|s| s.id == "mon_zombie_brute"));
        }
    }
}

/// Compare every rotated tower section to its damaged source grid. Visiting
/// the basement before the mission must leave its quest item unplaced.
#[test]
fn scenario_tower_crops_damaged_siblings_before_rotation() {
    let (data, maps) = checkout();
    let floor = maps.tower_floor(data, 0, &[], 42, true).unwrap();
    let neighbors = Neighbors::default();
    for section in &floor.sections {
        let name = format!("{}_south", section.map);
        let tile = maps
            .scenario_tile(data, &name, &neighbors, (42, 0), LabRules::Beside)
            .unwrap();
        for p in paint::points((24, 24)) {
            let absolute = section.translate(p).unwrap();
            let original = floor.generated.map.at(absolute).unwrap();
            let turned = tile.map.at(paint::rotate(p, (24, 24), 2)).unwrap();
            assert_eq!(original.terrain.id, turned.terrain.id);
            assert_eq!(
                original.furniture.map(|f| &f.id),
                turned.furniture.map(|f| &f.id)
            );
        }
    }
    let basement = maps
        .scenario_tile(
            data,
            "office_tower_collapse_b_a0",
            &neighbors,
            (42, -1),
            LabRules::Beside,
        )
        .unwrap();
    assert!(!basement.spawns.iter().any(|s| s.id == "template_photonics"));
    assert_eq!(
        basement.map.at(Point { x: 10, y: 22 }).unwrap().terrain.id,
        "t_metal_floor"
    );
    assert!(maps.tower_floor(data, -1, &[], 42, true).is_err());
}
