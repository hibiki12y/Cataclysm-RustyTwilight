//! Compare scenario projections to actual BN locations without moving the preview baseline.

use crt_core::{
    character::CharacterCatalog,
    overmap::{Frontier, Overmap, RegionCoord, Site, SECTOR_SIZE},
    Catalog, Direction, Distance, MapLibrary, Point, SpawnKind, World,
};
use serde_json::json;
use std::path::Path;
use std::sync::OnceLock;

fn checkout() -> &'static (Catalog, MapLibrary, CharacterCatalog) {
    static DATA: OnceLock<(Catalog, MapLibrary, CharacterCatalog)> = OnceLock::new();
    DATA.get_or_init(|| {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
        let (data, maps) = Catalog::load_with_start_maps(&root).unwrap();
        let characters = data.character_catalog().unwrap();
        (data, maps, characters)
    })
}

fn point(x: u16, y: u16) -> Point {
    Point { x, y }
}

/// Keep the two pre-existing indices and PREFIX semantics frozen while exposing the
/// real hospital grid, inherited houses and cemetery base to the new location resolver.
#[test]
fn preview_and_scenario_pools_are_distinct() {
    let (data, maps, chars) = checkout();
    assert_eq!(
        (
            maps.record_count(),
            maps.ids().len(),
            maps.additional_record_count(data),
            maps.additional_ids(data).len()
        ),
        (1281, 2261, 232, 240)
    );
    assert!(chars.start_maps("sloc_hospital", data, maps).is_empty());
    let hospital = chars.projected_start_maps("sloc_hospital", data, maps);
    assert_eq!(hospital.len(), 18);
    assert!(hospital.contains(&"hospital_4".to_owned()));
    assert!(maps.build_populated(data, "hospital_4", 42).is_err());
    assert!(maps.build_start(data, "hospital_4", 42).is_ok());
    let house = chars.projected_start_maps("sloc_house", data, maps);
    assert!(house.contains(&"house_01".to_owned()));
    assert_eq!(
        house,
        chars.projected_start_maps("sloc_house_boarded", data, maps)
    );
    assert!(chars
        .projected_start_maps("sloc_cemetery", data, maps)
        .contains(&"cemetery_small".to_owned()));
    assert_eq!(
        chars.projected_start_maps("sloc_school", data, maps).len(),
        36
    );
    assert!(chars
        .projected_start_maps("sloc_police", data, maps)
        .contains(&"police".to_owned()));
    assert!(chars
        .projected_start_maps("sloc_missing", data, maps)
        .is_empty());
}

fn projected_fixture() -> (Catalog, MapLibrary) {
    let mut rows = vec![".".repeat(72); 24];
    rows[2].replace_range(25..28, "TVS");
    let content = json!([
        {"type":"terrain","id":"tile","name":"floor","symbol":".","move_cost":2},
        {"type":"terrain","id":"t_console","name":"console","symbol":"C","move_cost":0},
        {"type":"furniture","id":"f_toilet","name":"toilet","symbol":"T","move_cost_mod":1},
        {"type":"furniture","id":"f_vending_reinforced","name":"vending","symbol":"V","move_cost_mod":-1},
        {"type":"furniture","id":"f_plant","name":"plant","symbol":"S","move_cost_mod":1},
        {"type":"GENERIC","id":"water"},{"type":"GENERIC","id":"snack"},{"type":"GENERIC","id":"seed"},
        {"type":"palette","id":"washroom","toilets":{"T":{}},"vehicles":{"T":{"vehicle":"car"}}},
        {"type":"mapgen","method":"json","nested_mapgen_id":"B","object":{"mapgensize":[1,1],
           "place_toilets":[{"x":0,"y":0,"amount":11}]}},
        {"type":"mapgen","method":"json","om_terrain":[["hospital","hospital_ward","null"]],"object":{
            "fill_ter":"tile","rows":rows,"rotation":1,"palettes":["washroom"],
            "place_vehicles":[{"vehicle":"car","x":22,"y":3}],
            "sealed_item":{"S":{"furniture":"f_plant","item":{"item":"seed"}}},
            "vendingmachines":{"V":{"item_group":"snack","reinforced":true}},
            "place_item":[{"item":"seed","x":8,"y":7,"amount":2},{"item":"snack","x":55,"y":7}],
            "place_nested":[{"chunks":[["missing",0],"B"],"x":28,"y":2}],
            "place_liquids":[{"liquid":"water","x":29,"y":2,"amount":7}],
            "place_computers":[{"x":30,"y":2,"name":"test"}]
        }},
        {"type":"mapgen","method":"json","om_terrain":["hospitality","hospital_east"],"object":{"fill_ter":"tile"}},
        {"type":"mapgen","method":"json","om_terrain":"bad","object":{"fill_ter":"tile","place_toilets":[{"x":24,"y":2}]}},
        {"type":"mapgen","method":"json","om_terrain":"unknown","object":{"fill_ter":"tile","unsupported_layer":[]}}
    ]);
    let root = std::env::temp_dir().join(format!("crt-projected-sites-{}", std::process::id()));
    std::fs::create_dir(&root).unwrap();
    std::fs::write(root.join("sites.json"), content.to_string()).unwrap();
    let data = Catalog::load_with_start_maps(&root);
    std::fs::remove_dir_all(&root).unwrap();
    data.unwrap()
}

/// Crop the selected footprint before rotation, including palette, nested and coordinate
/// placements. Neither a sibling's supplies nor the null hole may leak into this ward.
#[test]
fn rotated_footprint_preserves_each_fixture_and_its_inventory() {
    let (catalog, maps) = projected_fixture();
    let chars=CharacterCatalog::from_json(&json!([
        {"type":"start_location","id":"prefix","name":"hospital","terrain":[{"om_terrain":"hospital","om_terrain_match_type":"PREFIX"}]},
        {"type":"start_location","id":"exact","name":"hospital","terrain":[{"om_terrain":"hospital","om_terrain_match_type":"EXACT"}]},
        {"type":"start_location","id":"type","name":"hospital","terrain":[{"om_terrain":"hospital","om_terrain_match_type":"TYPE"}]},
        {"type":"start_location","id":"contains","name":"hospital","terrain":[{"om_terrain":"pitali","om_terrain_match_type":"CONTAINS"}]}
    ]).to_string()).unwrap();
    assert_eq!(
        chars.projected_start_maps("prefix", &catalog, &maps),
        ["hospital", "hospital_east", "hospital_ward"]
    );
    assert_eq!(
        chars.projected_start_maps("type", &catalog, &maps),
        ["hospital", "hospital_east"]
    );
    assert_eq!(
        chars.projected_start_maps("exact", &catalog, &maps),
        ["hospital"]
    );
    assert_eq!(
        chars.projected_start_maps("contains", &catalog, &maps),
        ["hospitality"]
    );
    for id in ["null", "bad", "unknown"] {
        assert!(maps.build_start(&catalog, id, 42).is_err());
    }
    let left = maps.build_start(&catalog, "hospital", 42).unwrap();
    assert_eq!(left.spawns.len(), 1);
    assert_eq!(
        (left.spawns[0].position, left.spawns[0].count),
        (point(16, 8), 2)
    );
    let right = maps.build_start(&catalog, "hospital_ward", 42).unwrap();
    assert_eq!((right.map.width(), right.map.height()), (24, 24));
    assert_eq!(right.map.at(point(21, 6)).unwrap().terrain.id, "t_console");
    for (y, id) in [
        (1, "f_toilet"),
        (2, "f_vending_reinforced"),
        (3, "f_plant"),
        (4, "f_toilet"),
    ] {
        assert_eq!(
            right.map.at(point(21, y)).unwrap().furniture.unwrap().id,
            id
        );
    }
    assert_eq!(right.spawns.len(), 5);
    for (y, id, count) in [
        (1, "water", 24),
        (2, "snack", 1),
        (3, "seed", 1),
        (4, "water", 11),
        (5, "water", 7),
    ] {
        assert!(
            right.spawns.iter().any(|s| s.kind == SpawnKind::Item
                && s.position == point(21, y)
                && s.id == id
                && s.count == count),
            "{id} {y}"
        );
    }
}

/// Keep existing supplies outside the site and verify all incoming items and monsters
/// after translation. Restore into a second, independently composed initial valley.
#[test]
fn installs_resources_without_covering_earlier_placements() {
    let (data, maps, chars) = checkout();
    let seed = 42;
    let region = Overmap::new(seed);
    let home = region.landmark(Site::Shelter).unwrap();
    let fresh = World::new(region.generate(data).unwrap(), home).unwrap();
    let loc = "sloc_hospital";
    let ids = chars.projected_start_maps(loc, data, maps);
    let mut unoccupied = fresh.clone();
    let first = unoccupied
        .start_at_location(&region, maps, loc, &ids)
        .unwrap();
    assert!(!first.fallback);
    let sector = Overmap::sector_of(first.position);
    let original = (0..SECTOR_SIZE)
        .flat_map(|y| {
            (0..SECTOR_SIZE)
                .map(move |x| point(sector.x * SECTOR_SIZE + x, sector.y * SECTOR_SIZE + y))
        })
        .find(|&p| fresh.map().at(p).unwrap().move_cost().is_some())
        .unwrap();
    let mut prepared = fresh.clone();
    prepared.place_item_by_id(original, "water", 1).unwrap();
    let mut world = prepared.clone();
    let site = world.start_at_location(&region, maps, loc, &ids).unwrap();
    assert!(!site.fallback);
    let placed = Overmap::sector_of(site.position);
    assert_ne!(placed, sector);
    assert_eq!(world.items_at(original), prepared.items_at(original));
    let local = World::from_sector(maps.build_start(data, &site.map, seed).unwrap(), seed).unwrap();
    let translate = |p: Point| point(placed.x * SECTOR_SIZE + p.x, placed.y * SECTOR_SIZE + p.y);
    assert!(local.instances().count() > 0);
    for item in local.instances() {
        let p = item.position.unwrap();
        assert_eq!(world.items_at(translate(p)), local.items_at(p));
    }
    assert_eq!(world.monsters().len(), local.monsters().len());
    for (actual, expected) in world.monsters().iter().zip(local.monsters()) {
        assert_eq!(
            (actual.position, actual.kind.id()),
            (translate(expected.position), expected.kind.id())
        );
    }
    let restored_site = prepared
        .start_at_location(&region, maps, loc, &ids)
        .unwrap();
    assert_eq!(restored_site, site);
    let snapshot = world.snapshot().unwrap();
    prepared
        .restore_snapshot(&snapshot, |_| unreachable!())
        .unwrap();
    assert_eq!(
        serde_json::to_vec(&prepared.snapshot().unwrap()).unwrap(),
        serde_json::to_vec(&snapshot).unwrap()
    );
}

/// Verify all real scenario choices on four layouts. An unreachable basement must
/// use the explicit fallback, and every restored world must still have four exits.
#[test]
#[ignore = "extended projected scenario and save sweep"]
fn all_projected_starts_are_reachable_and_restorable() {
    let (data, maps, chars) = checkout();
    let sites: Vec<_> = chars
        .start_locations()
        .map(|loc| (loc, chars.projected_start_maps(loc, data, maps)))
        .collect();
    assert_eq!(sites.len(), 92);
    let indexed = sites.iter().filter(|(_, ids)| !ids.is_empty()).count();
    assert_eq!(indexed, 81);
    eprintln!(
        "{} indexed locations, {} projected maps",
        indexed,
        maps.start_ids(data).count()
    );
    for seed in [0, 42, 12345, u64::MAX] {
        let region = Overmap::new(seed);
        let plan = Frontier::new(seed);
        let home = region.landmark(Site::Shelter).unwrap();
        let fresh = World::new(region.generate(data).unwrap(), home).unwrap();
        let mut fallback = Vec::new();
        for (loc, ids) in &sites {
            let mut w = fresh.clone();
            let site = w.start_at_location(&region, maps, loc, ids).unwrap();
            if site.fallback {
                fallback.push(*loc);
            }
            assert_eq!(site.position, w.player());
            assert!(w.items_at(site.position).is_empty(), "{seed} {loc}");
            assert!(
                !w.monsters().iter().any(|m| m.position == site.position),
                "{seed} {loc}"
            );
            assert!(
                w.map()
                    .route(site.position, home, Distance::Circular)
                    .is_some(),
                "{seed} {loc}"
            );
            for dir in [
                Direction::North,
                Direction::East,
                Direction::South,
                Direction::West,
            ] {
                assert!(
                    plan.exit(RegionCoord::VALLEY, w.map(), dir).is_some(),
                    "{seed} {loc} {dir:?}"
                );
            }
            let snapshot = w.snapshot().unwrap();
            let mut restored = w.clone();
            restored
                .restore_snapshot(&snapshot, |_| unreachable!())
                .unwrap_or_else(|e| panic!("{seed} {loc}: {e:#}"));
            assert_eq!(
                serde_json::to_vec(&restored.snapshot().unwrap()).unwrap(),
                serde_json::to_vec(&snapshot).unwrap(),
                "{loc} {seed}"
            );
        }
        eprintln!(
            "seed {seed} has {} alternate starts {fallback:?}",
            fallback.len()
        );
        assert_eq!(fallback.len(), 19);
        assert!(fallback.contains(&"sloc_basement_game"));
    }
}

/// The lake special occupies three sectors. Check every cell of each
/// seed 42 projection so a missing section cannot leave the ship on land.
#[test]
fn the_floating_cargo_ship_has_three_deep_water_sectors() {
    let (data, maps, _) = checkout();
    for id in [
        "floating_cargo_ship_a",
        "floating_cargo_ship_b",
        "floating_cargo_ship_c",
    ] {
        let water = maps.build_start(data, id, 42).unwrap();
        for y in 0..SECTOR_SIZE {
            for x in 0..SECTOR_SIZE {
                assert_eq!(
                    water.map.at(point(x, y)).unwrap().terrain.id,
                    "t_water_dp",
                    "{id} ({x},{y})"
                );
            }
        }
    }
}

/// Exercise all weighted map ids at one fixed seed to catch invalid palette fixtures,
/// missing child tiles and placements leaking beyond a 24 × 24 footprint.
#[test]
#[ignore = "extended scenario map index check"]
fn projected_mapgen_id_sweep() {
    let (data, maps, _) = checkout();
    let ids: Vec<_> = maps.start_ids(data).collect();
    assert_eq!(ids.len(), 5664);
    for id in ids {
        let map = maps
            .build_start(data, id, 42)
            .unwrap_or_else(|e| panic!("{id}: {e:#}"));
        assert_eq!(
            (map.map.width(), map.map.height()),
            (SECTOR_SIZE, SECTOR_SIZE)
        );
        for spawn in &map.spawns {
            assert!(
                map.map.at(spawn.position).is_some() && spawn.count > 0,
                "{id} {spawn:?}"
            );
            let known = match spawn.kind {
                SpawnKind::Item => data.has_item(&spawn.id),
                SpawnKind::Monster => data.has_monster(&spawn.id),
            };
            assert!(known, "{id} {spawn:?}");
        }
    }
}

/// Use the campaign's rooftop candidates to check that an upper floor cannot
/// overwrite the valley. The preview pool is empty for this location, so it
/// would miss a regression. The procedural subway should still be available.
#[test]
fn non_surface_rooftop_and_subway_never_stamp_onto_surface() {
    let (data, maps, chars) = checkout();
    let sites = data.site_catalog().unwrap();
    let region = Overmap::new(42);

    let forbidden = [
        "apartments_con_tower_114",
        "apartments_con_tower_014",
        "apartments_con_tower_104",
        "apartments_con_tower_004",
    ];
    let mut world = World::new(region.generate(data).unwrap(), point(60, 60)).unwrap();
    let original = serde_json::to_vec(&world.snapshot().unwrap()).unwrap();
    let candidates = chars.projected_start_maps("sloc_apartments_rooftop", data, maps);
    for roof in forbidden {
        assert!(
            candidates.iter().any(|id| id == roof),
            "missing campaign rooftop candidate {roof}"
        );
    }
    let prepared = sites
        .prepare_start(
            &mut world,
            &region,
            maps,
            "sloc_apartments_rooftop",
            &candidates,
        )
        .unwrap();
    assert_eq!(
        original,
        serde_json::to_vec(&world.snapshot().unwrap()).unwrap()
    );
    assert!(forbidden.contains(&prepared.site.map.as_str()));
    assert!(!prepared.site.fallback && prepared.stairs.is_none());
    let building = prepared.building.as_ref().unwrap();
    assert!(matches!(building.z, 1 | 6));
    prepared.activate(&mut world, maps).unwrap();
    assert_eq!(world.elevation(), building.z);
    assert_eq!(world.player(), prepared.site.position);
    assert!(world.map().standing_cost(world.player()).is_some());

    let mut subway_world = World::new(region.generate(data).unwrap(), point(60, 60)).unwrap();
    let subway_candidates = chars.start_maps("sloc_subway", data, maps);
    let subway = sites
        .prepare_start(
            &mut subway_world,
            &region,
            maps,
            "sloc_subway",
            &subway_candidates,
        )
        .unwrap();
    assert_eq!(subway.site.map, "subway");
    assert!(!subway.site.fallback);
}
