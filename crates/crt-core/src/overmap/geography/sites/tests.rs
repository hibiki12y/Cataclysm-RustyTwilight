use super::*;
use serde_json::json;
use std::{fs, path::Path};

fn load(sites: &mut Sites, file: &str) {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
    let data = fs::read(root.join(file)).unwrap();
    for row in serde_json::from_slice::<Vec<Value>>(&data).unwrap() {
        sites.add(&row);
    }
}

/// Rotate a two-lot BN house, including the basement and roof, to catch
/// accidental rotation about each floor's corner or a loss of facing.
#[test]
fn rotated_house_has_one_origin_for_all_floors() {
    let mut sites = Sites::default();
    load(&mut sites, "overmap/multitile_city_buildings.json");
    let house = sites.plan("2StoryModern04").unwrap();
    assert_eq!(house.rotations(), 0..4);
    assert_eq!(house.width(), 2);
    assert!(house.flags.contains("ELECTRIC_GRID"));
    let mut grid = Grid::new(1, [0, 0]);
    house.put(&mut grid, [50, 60], 1);
    assert_eq!(grid.tiles.len(), 8);
    assert_eq!(grid.tiles[&[50, 61, -1]], "2StoryModern04_basement_2_east");
    assert_eq!(grid.tiles[&[50, 61, 0]], "2StoryModern04_1_2_east");
    assert_eq!(grid.tiles[&[50, 61, 2]], "2StoryModern04_roof_2_east");
    assert_eq!(grid.get([50, 61]), Land::Building);
}

/// Test the BN location alternatives, the local road and an absolute OM
/// restriction using the actual evacuation center and motel records.
#[test]
fn original_constraints_and_connections_follow_the_plan() {
    let mut sites = Sites::default();
    load(&mut sites, "overmap/overmap_special/specials.json");
    load(&mut sites, "overmap/special_locations.json");
    let center = sites.plan("evac_center").unwrap();
    assert_eq!(center.absolute, Some([0, 0]));
    assert_eq!(center.city_distance, [3, i32::MAX]);
    assert_eq!(center.city_sizes, [4, i32::MAX]);
    assert_eq!(center.occurrences, [1, 1]);
    let land = &center.cells[0].locations;
    assert!(sites.matches(land, Land::Thick));
    assert!(!sites.matches(land, Land::Swamp));
    let motel = sites.plan("Motel").unwrap();
    assert!(sites.matches(&motel.cells[0].locations, Land::Swamp));
    let link = &motel.connections[0];
    assert!(link.existing);
    assert_eq!(link.kind, "local_road");
    assert_eq!(link.from, Some([1, 0, 0]));
    assert_eq!(link.pos([30, 50], 3), [30, 48]);
    assert_eq!(sites.plan("Crater").unwrap().rotations(), 0..1);
}

/// Region settings can name a terrain directly. Resolve inherited rotation
/// flags and prove a later zero-weight overlay removes a previously drawn lot.
#[test]
fn city_pools_resolve_after_all_layers() {
    let mut sites = Sites::default();
    load(&mut sites, "regional_map_settings.json");
    assert_eq!(sites.city_param("city_size"), -1);
    assert_eq!(sites.city_param("shop_sigma"), 50);
    assert_eq!(sites.isolated_city()["min_city_size"], 6);
    sites.add(&json!({"type":"region_overlay","regions":["all"],
        "city":{"finales":{"single":10,"tower":30}},
        "isolated_city":{"min_city_size":7}}));
    assert_eq!(sites.isolated_city()["min_city_size"], 7);
    assert_eq!(sites.isolated_city()["max_city_size"], 12);
    sites.add(&json!({"type":"overmap_terrain","id":["single","unused"],"copy-from":"lot"}));
    sites.add(&json!({"type":"overmap_terrain","abstract":"lot","flags":["NO_ROTATE"]}));
    sites.add(
        &json!({"type":"city_building","id":"tower","locations":["land"],
        "overmaps":[{"point":[0,0,0],"overmap":"end_west"}]}),
    );
    assert!(sites.has_pool("finales"));
    assert_eq!(
        sites.catalog().pools["finales"].0,
        [(10, "single".into()), (40, "tower".into())]
    );
    assert_eq!(sites.plan("single").unwrap().cells[0].terrain(2), "single");
    assert_eq!(sites.plan("tower").unwrap().cells[0].terrain(2), "end_east");
    sites.add(
        &json!({"type":"region_overlay","regions":["default"],"city":{"finales":{"tower":0}}}),
    );
    let mut rng = Rng::new(42);
    assert_eq!(sites.pick("finales", &mut rng).unwrap().id, "single");
    sites
        .add(&json!({"type":"region_overlay","regions":["other"],"city":{"finales":{"single":0}}}));
    assert!(sites.has_pool("finales"));
    sites.add(&json!({"type":"region_overlay","regions":["all"],"city":{"finales":{"single":0}}}));
    assert!(!sites.has_pool("finales"));
    assert!(sites.pick("finales", &mut rng).is_none());
}

/// An override can change the flag of a site without repeating its layout.
/// Try a reversed local origin range and filtering after a cached lookup.
#[test]
fn flag_overrides_and_origin_ranges_are_independent() {
    let mut sites = Sites::default();
    sites.add(
        &json!({"type":"overmap_special","id":"mountain","occurrences":[1,1],
        "overmap_origin":{"from":[32,40,0],"to":[30,41,0]},
        "flags":["GLOBALLY_UNIQUE"],"absolute_spawn_loc":{"x":-1,"y":2},
        "overmaps":[{"overmap":"mountain","point":[0,0,0]}]}),
    );
    sites.add(
        &json!({"type":"overmap_special","id":"mountain","copy-from":"mountain",
        "delete":{"flags":["GLOBALLY_UNIQUE"]},"extend":{"flags":["UNIQUE"]}}),
    );
    let only = sites.specials().next().unwrap();
    assert_eq!(only.absolute, Some([-1, 2]));
    assert_eq!(only.occurrences, [1, 1]);
    assert!(only.flags.contains("UNIQUE"));
    assert!(!only.flags.contains("GLOBALLY_UNIQUE"));
    assert!(only.allows_origin([30, 40]));
    assert!(only.allows_origin([32, 41]));
    assert!(!only.allows_origin([33, 41]));
    sites.add(&json!({"type":"region_overlay","regions":["all"],
        "overmap_feature_flag_settings":{"whitelist":["UNIQUE"],"blacklist":["UNIQUE"]}}));
    assert!(sites.specials().next().is_none());
    sites.add(&json!({"type":"region_overlay","regions":["all"],
        "overmap_feature_flag_settings":{"clear_blacklist":true}}));
    assert_eq!(sites.specials().count(), 1);
    sites.add(&json!({"type":"region_overlay","regions":["all"],
        "overmap_feature_flag_settings":{"clear_whitelist":true}}));
    assert_eq!(sites.specials().count(), 0);
    assert_eq!(sites.plans().count(), 1);
}

/// BN checks mutable placement areas before expansion. Its nested lab
/// basement has no standalone occurrences but still supplies a lower floor.
#[test]
fn nested_roots_and_mutable_placement_checks_are_distinct() {
    let mut sites = Sites::default();
    load(&mut sites, "overmap/overmap_special/specials.json");
    load(&mut sites, "overmap/overmap_mutable/lab.json");
    load(&mut sites, "overmap/overmap_mutable/stream.json");
    load(&mut sites, "overmap/overmap_mutable/lake.json");
    let lab = sites.plan("Lab").unwrap();
    assert_eq!(lab.cells[0].locations, ["wilderness"]);
    assert_eq!(lab.cells[1].at, [0, 0, -1]);
    assert_eq!(lab.cells[1].id, "lab_core");
    assert!(sites.specials().all(|p| p.id != "lab_basement"));
    let data = sites.special_data("lab_basement").unwrap();
    assert_eq!(data["root"], "lab_core");
    let stream = sites.plan("stream_mutable").unwrap();
    assert_eq!(stream.requirements().len(), 9);
    assert_eq!(stream.width(), 3);
    assert_eq!(stream.cells.len(), 1);
    assert_eq!(stream.cells[0].terrain(1), "stream_end_east");
    let island = sites.plan("Lighthouse Island").unwrap();
    assert!(island.cells.iter().any(|c| c.at == [0, 0, -5]));
}

/// A shorthand directional terrain and a linear sewer both rotate with
/// the building. River IDs and declared fixed terrain keep their own names.
#[test]
fn orientation_uses_the_terrain_flags() {
    let mut sites = Sites::default();
    sites.add(&json!({"type":"overmap_terrain","id":"sewer","flags":["LINEAR"]}));
    sites.add(&json!({"type":"overmap_terrain","id":"hill_west","flags":["NO_ROTATE"]}));
    sites.add(&json!({"type":"overmap_terrain","id":"forest","copy-from":"woods"}));
    sites.add(&json!({"type":"overmap_terrain","abstract":"woods","flags":["SOURCE_FORAGE"]}));
    sites.add(&json!({"type":"overmap_location","id":"gather","flags":["SOURCE_FORAGE"]}));
    sites.add(
        &json!({"type":"city_building","id":"test","locations":["land"],"overmaps":[
            {"point":[0,0,-1],"overmap":"sewer_nes"},
            {"point":[0,0,0],"overmap":"river_sw"},
            {"point":[1,0,0],"overmap":"hill_west"},
            {"point":[0,0,1],"overmap":"roof_south","locations":["open_air"]}
        ]}),
    );
    let cells = &sites.plan("test").unwrap().cells;
    assert_eq!(cells[0].terrain(1), "sewer_esw");
    assert_eq!(cells[0].terrain(3), "sewer_new");
    assert_eq!(cells[1].terrain(1), "river_sw");
    assert_eq!(cells[2].terrain(1), "hill_west");
    assert_eq!(cells[3].terrain(1), "roof_west");
    assert_eq!(cells[3].locations, ["open_air"]);
    assert!(sites.matches(&["gather".into()], Land::Forest));
    assert!(!sites.matches(&["gather".into()], Land::Thick));
}

/// An emergency placement may use enabled local buildings, but a region
/// or mod removing a site must also remove it from the fallback search.
#[test]
fn start_plans_follow_the_active_specials_and_city_weights() {
    let mut sites = Sites::default();
    for (id, flag) in [
        ("mine", "WILDERNESS"),
        ("lab", "LAB"),
        ("nested", "RESTRICTED"),
    ] {
        sites.add(&json!({"type":"overmap_special", "id":id, "flags":[flag],
            "occurrences":[1,1], "overmaps":[{"point":[0,0,0], "overmap":id}]}));
    }
    sites.add(&json!({"type":"overmap_terrain","id":"shop"}));
    sites.add(&json!({"type":"city_building","id":"house",
        "overmaps":[{"point":[0,0,0], "overmap":"house_north"}]}));
    sites.add(&json!({"type":"region_settings","id":"default",
        "city":{"shops":{"shop":1,"lab":1}, "houses":{"house":1,"shop":1}}}));
    let starts = |sites: &Sites| {
        sites
            .start_plans()
            .map(|p| p.id.clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(starts(&sites), ["house", "lab", "mine", "shop"]);
    sites.add(&json!({"type":"region_overlay","regions":["all"],
        "overmap_feature_flag_settings":{"blacklist":["LAB"]}, "city":{"houses":{"house":0}}}));
    assert_eq!(starts(&sites), ["mine", "shop"]);
    sites
        .add(&json!({"type":"overmap_special","id":"mine","copy-from":"mine","occurrences":[0,0]}));
    assert_eq!(starts(&sites), ["shop"]);
}
