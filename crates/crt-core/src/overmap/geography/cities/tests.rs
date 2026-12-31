use super::*;
use serde_json::json;

/// The count comes from map coverage and the nominal size. A zero-size
/// region neither paints roads nor advances the next generation stage.
#[test]
fn city_coverage_and_disabled_region() {
    let mut grid = Grid::new(42, [0, 0]);
    let mut rng = Rng::overmap(42, 0, 0);
    let mut sites = Sites::default();
    let mut untouched = rng.clone();
    generate(&mut grid, &mut rng, 0, 4, &sites);
    assert!(grid.cities.is_empty() && grid.tiles.is_empty());
    assert_eq!(rng.index(100_000), untouched.index(100_000));
    sites.add(&json!({"type":"region_settings", "id":"default",
        "city":{"city_size":2, "city_spacing":6}}));
    generate(&mut grid, &mut rng, 8, 4, &sites);
    // 180² / (64 × 5² × 3/4) = 27 exactly.
    assert_eq!(grid.cities.len(), 27);
    for town in &grid.cities {
        assert_eq!(grid.get(town.at), Land::Road);
        assert!(grid.tiles[&[town.at[0], town.at[1], -1]].starts_with("sewer_"));
        assert!((1..=6).contains(&town.size));
    }
    assert!(grid.land.iter().filter(|land| land.road()).count() > 100);
}

/// A street reaches an existing road, closes a one-tile gap, and stops
/// before a river, a property or the third adjacent parallel road square.
#[test]
fn street_extent_respects_existing_terrain() {
    let mut grid = Grid::new(42, [0, 0]);
    let from = [10, 10];
    grid.set(from, Land::Road);
    assert_eq!(street_length(&grid, from, 1, 4), 4);
    grid.set([16, 10], Land::Road);
    assert_eq!(street_length(&grid, from, 1, 4), 5);
    assert_eq!(street_length(&grid, from, 1, 12), 6);
    grid.set([14, 10], Land::River);
    assert_eq!(street_length(&grid, from, 1, 12), 3);
    grid.put([13, 10, 0], "house_north".to_owned());
    assert_eq!(street_length(&grid, from, 1, 12), 2);
    for x in 11..=13 {
        grid.set([x, 9], Land::Road);
    }
    assert_eq!(street_length(&grid, from, 1, 12), 1);
    assert_eq!(street_length(&grid, [2, 10], 3, 12), 1);
}

/// A three-tile lot faces east toward the road. Occupying its cellar must
/// prevent the whole building, including the other ground tile, from landing.
#[test]
fn rotated_building_checks_every_floor_before_placement() {
    let mut sites = Sites::default();
    for row in [
        json!({"type":"overmap_location","id":"field","terrains":["field"]}),
        json!({"type":"city_building","id":"duplex","locations":["field"],
            "overmaps":[{"point":[0,0,0],"overmap":"front_north"},
                        {"point":[0,1,0],"overmap":"rear_north"},
                        {"point":[0,1,-1],"overmap":"cellar_north"}]}),
        json!({"type":"region_settings","id":"default","city":{"houses":{"duplex":100},
            "shop_radius":0,"shop_sigma":0,"apartment_radius":0,"apartment_sigma":0,
            "park_radius":0,"park_sigma":0}}),
    ] {
        sites.add(&row);
    }
    let mut grid = Grid::new(42, [0, 0]);
    let mut rng = Rng::new(1);
    let town = City {
        at: [10, 10],
        size: 8,
    };
    grid.set(town.at, Land::Road);
    grid.put([8, 10, -1], "occupied".into());
    let mut builder = Builder::new(&mut grid, &sites, &mut rng, town);
    assert!(!builder.lot(town.at, 3, false));
    assert_eq!(builder.grid.get([9, 10]), Land::Field);
    assert_eq!(
        builder.grid.tiles.remove(&[8, 10, -1]).as_deref(),
        Some("occupied")
    );
    assert!(builder.lot(town.at, 3, false));
    assert_eq!(builder.grid.tiles[&[9, 10, 0]], "front_east");
    assert_eq!(builder.grid.tiles[&[8, 10, 0]], "rear_east");
    assert_eq!(builder.grid.tiles[&[8, 10, -1]], "cellar_east");
    assert_eq!(builder.grid.get(town.at), Land::Road);
}

/// Both stations need a usable exit on their own axis. The tunnel can turn
/// around a reserved mine square but may never overwrite its explicit rock.
#[test]
fn underground_networks_preserve_platforms_and_reserved_columns() {
    let mut grid = Grid::new(42, [0, 0]);
    grid.cities.push(City {
        at: [20, 20],
        size: 9,
    });
    for (p, id) in [
        ([20, 20, -1], "sewer_isolated"),
        ([26, 20, -1], "sewer_isolated"),
        ([23, 20, -1], "cellar"),
        ([20, 20, -2], "underground_sub_station_east"),
        ([26, 20, -2], "urban_subway_west"),
        ([23, 20, -2], "empty_rock"),
        ([25, 25, -4], "lab_train_depot"),
    ] {
        grid.put(p, id.to_owned());
    }
    underground(&mut grid);
    assert_eq!(grid.tiles[&[23, 20, -1]], "cellar");
    assert_eq!(grid.tiles[&[23, 20, -2]], "empty_rock");
    assert_eq!(grid.tiles[&[20, 20, -2]], "underground_sub_station_east");
    assert_eq!(grid.tiles[&[26, 20, -2]], "urban_subway_west");
    assert_eq!(grid.tiles[&[25, 24, -4]], "subway_end_north");
    assert!(!grid.tiles.contains_key(&[25, 26, -4]));
    assert!(grid.tiles[&[19, 20, -2]].starts_with("subway_"));
    assert!(grid.tiles[&[27, 20, -2]].starts_with("subway_"));
    for (z, name) in [(-1, "sewer_"), (-2, "subway_")] {
        assert!(grid
            .tiles
            .iter()
            .any(|(&[x, y, level], id)| x == 23 && y != 20 && level == z && id.starts_with(name)));
    }
}

/// Populate a real BN lake region and require the original marina. The full
/// island must be surrounded by water and a failed site must leave no roads.
#[test]
fn isolated_city_builds_a_shore_and_rolls_back_failed_anchors() {
    let mut sites = Sites::default();
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
    for file in [
        "regional_map_settings.json",
        "overmap/special_locations.json",
        "overmap/multitile_city_buildings.json",
        "overmap/overmap_special/specials.json",
    ] {
        let bytes = std::fs::read(root.join(file)).unwrap();
        for row in serde_json::from_slice::<Vec<serde_json::Value>>(&bytes).unwrap() {
            sites.add(&row);
        }
    }
    let mut grid = Grid::new(42, [0, 0]);
    grid.land.fill(Land::Lake);
    let mut rng = Rng::new(42);
    isolated(&mut grid, &mut rng, 6, 4, &sites);
    assert_eq!(grid.cities.len(), 1);
    assert!(grid.land.contains(&Land::Shore));
    assert!(grid.tiles.values().any(|id| id.starts_with("marina_")));
    let center = grid.cities[0].at;
    assert_eq!(grid.get(center), Land::Road);
    for x in 0..SIZE {
        for p in [[x, 0], [x, SIZE - 1], [0, x], [SIZE - 1, x]] {
            assert_eq!(grid.get(p), Land::Lake);
        }
    }
    sites.add(&json!({"type":"region_overlay","regions":["default"],
        "isolated_city":{"required_specials":[{"special":"missing"}]}}));
    let mut failed = Grid::new(42, [0, 0]);
    failed.land.fill(Land::Lake);
    isolated(&mut failed, &mut Rng::new(42), 6, 4, &sites);
    assert!(failed.tiles.is_empty() && failed.cities.is_empty());
    assert!(failed.land.iter().all(|&tile| tile == Land::Lake));
}

/// A lake divides the two upper stations. A deeper line at the same
/// coordinates can pass beneath the lake bed without cutting through it.
#[test]
fn station_searches_stop_at_water_on_shallow_layers() {
    let mut grid = Grid::new(1, [0, 0]);
    for y in 0..SIZE {
        grid.set([60, y], Land::Lake);
    }
    for z in [-2, -6] {
        grid.put([55, 50, z], "underground_sub_station_east".into());
        grid.put([65, 50, z], "underground_sub_station_west".into());
    }
    underground(&mut grid);
    assert!(!grid.tiles.keys().any(|&[x, _, z]| x == 60 && z == -2));
    assert_eq!(grid.tiles[&[60, 50, -6]], "subway_ew");
}

/// Remove the random spread from BN's radii. At the strict boundaries
/// only cities larger than ten receive urban shops and apartments.
#[test]
fn district_radii_select_the_regional_lot_pool() {
    let mut sites = Sites::default();
    sites.add(&json!({"type":"region_settings","id":"default","city":{
        "shop_radius":30,"shop_sigma":0,"apartment_radius":90,"apartment_sigma":0,
        "park_radius":45,"park_sigma":0}}));
    let mut grid = Grid::new(1, [0, 0]);
    let mut rng = Rng::new(1);
    let mut builder = Builder::new(
        &mut grid,
        &sites,
        &mut rng,
        City {
            at: [80, 80],
            size: 10,
        },
    );
    assert_eq!(builder.pool(29, false), "shops");
    assert_eq!(builder.pool(30, false), "parks");
    assert_eq!(builder.pool(45, false), "houses");
    builder.town.size = 11;
    assert_eq!(builder.pool(29, false), "urban_shops");
    assert_eq!(builder.pool(30, false), "parks");
    assert_eq!(builder.pool(45, false), "urban_houses");
    assert_eq!(builder.pool(90, false), "houses");
    assert_eq!(builder.pool(0, true), "finales");
}
