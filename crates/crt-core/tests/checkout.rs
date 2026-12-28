use std::path::Path;
use std::sync::OnceLock;

use crt_core::{
    Action, BandageStats, Catalog, Direction, Distance, Map, MapSpec, Outcome, Point, World,
};

fn catalog() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        let data = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
        Catalog::load(&data).unwrap()
    })
}

fn map(rows: &[&str]) -> Map<'static> {
    let spec: MapSpec = serde_json::from_value(serde_json::json!({
        "rows": rows,
        "fill_ter": "t_floor",
        "terrain": { "#": "t_wall", "+": "t_door_c", "~": "t_water_sh", "w": "t_window" },
        "furniture": { "B": "f_bench", "X": "f_crate_c", "D": "f_cardboard_door" }
    }))
    .unwrap();
    spec.build(catalog()).unwrap()
}

const fn p(x: u16, y: u16) -> Point {
    Point { x, y }
}

/// Check the migration baseline, including definitions outside furniture_and_terrain.
#[test]
fn loads_checkout() {
    let catalog = catalog();
    assert_eq!(catalog.terrains().len(), 815);
    assert_eq!(catalog.furnishings().len(), 495);
    assert_eq!(catalog.terrain("t_floor").unwrap().cost, 2);
    assert_eq!(catalog.terrain("t_wall").unwrap().symbol, '─');
    assert!(catalog.terrain("t_cvdmachine").is_some());
    assert_eq!(catalog.terrain("t_secretdoor_metal_o").unwrap().open, None);
    assert_eq!(catalog.furniture("f_bench").unwrap().cost, 1);
    assert!(catalog.furniture("f_minifridge_base").is_none());
    assert_eq!(catalog.furniture("f_minifridge_off").unwrap().cost, -1);
}

/// Wall definitions also declare mining loot with external item references. A partial
/// checkout can play the fixed mission, while map tools still flag the missing items.
#[test]
fn mission_tiles_do_not_require_unrelated_mining_loot() {
    let tiles = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json/furniture_and_terrain");
    let mission = Catalog::load_for_mission(&tiles).unwrap();
    assert_eq!(mission.terrain("t_floor").unwrap().cost, 2);
    assert_eq!(mission.item_group_count(), 0);
    for err in [
        Catalog::load(&tiles).unwrap_err(),
        Catalog::check(&tiles).unwrap_err(),
    ] {
        let why = format!("{err:#}");
        assert!(
            why.contains("rock_mining_extra") && why.contains("material_rocksalt"),
            "{why}"
        );
    }
}

/// Pin the battery, bandage and equipment values used in the terminal missions.
#[test]
fn reads_mission_supplies_from_bn() {
    assert_eq!(catalog().battery_capacity(), Some(500));
    assert_eq!(catalog().bat_damage(), Some(26));
    assert_eq!(catalog().jacket_protection(), Some(3));
    let stats = catalog().bandage().unwrap();
    assert_eq!(
        stats,
        BandageStats {
            charges: 3,
            power: 4,
            move_cost: 300
        }
    );
    assert_eq!(stats.healing(), 20);
}

/// Supplies belong on an empty indoor floor even when the building faces the other way.
#[test]
fn supplies_follow_shelter_and_cabin_orientation() {
    use crt_core::overmap::{Landscape, Overmap, Site, REGION_SIZE};
    for seed in [0, 1, 2, 42, u64::MAX] {
        let region = Overmap::new(seed);
        let map = region.generate(catalog()).unwrap();
        let mut supplies = 0;
        for y in 0..REGION_SIZE {
            for x in 0..REGION_SIZE {
                let pos = p(x, y);
                let square = region.supply_square(pos);
                if matches!(
                    region.sector(pos).unwrap().landscape,
                    Landscape::Building(Site::Shelter | Site::Cabin)
                ) {
                    let square = square.unwrap();
                    let cell = map.at(square).unwrap();
                    assert_eq!(cell.terrain.id, "t_floor");
                    assert!(cell.furniture.is_none());
                    assert_eq!(Overmap::sector_of(square), pos);
                    let exit = region.doorstep(pos).unwrap();
                    assert_eq!(exit.x, square.x);
                    assert_eq!(exit.y.abs_diff(square.y), 4);
                    supplies += 1;
                } else {
                    assert!(square.is_none());
                }
            }
        }
        assert_eq!(supplies, 4);
        assert!(region.supply_square(p(REGION_SIZE, 0)).is_none());
    }
}

/// A real static BN mapgen object uses fill_ter for unmapped squares and preserves spaces.
#[test]
fn reads_a_static_mapgen_object_from_bn() {
    let file = include_str!("../../../data/json/mapgen/barracks.json");
    let objects: Vec<serde_json::Value> = serde_json::from_str(file).unwrap();
    let record = objects
        .into_iter()
        .find(|m| m["om_terrain"] == "mil_barracks_roof")
        .unwrap();
    let spec: MapSpec = serde_json::from_value(record["object"].clone()).unwrap();
    let roof = spec.build(catalog()).unwrap();
    assert_eq!((roof.width(), roof.height()), (24, 24));
    assert_eq!(roof.at(p(0, 0)).unwrap().terrain.id, "t_open_air");
    assert_eq!(roof.at(p(3, 2)).unwrap().terrain.id, "t_metal_flat_roof");
}

/// Check map::combined_movecost for flat ground, a bench, water and both CIRCLEDIST settings.
#[test]
fn step_cost_includes_both_endpoints_and_rounds_after_scaling() {
    let map = map(&["...~", ".B.."]);
    let step = |a, b| map.step_cost(a, b, Distance::Circular);
    assert_eq!(step(p(0, 0), p(1, 0)), Some(100));
    assert_eq!(step(p(1, 0), p(2, 1)), Some(142));
    assert_eq!(step(p(2, 0), p(3, 0)), Some(175));
    assert_eq!(step(p(1, 1), p(1, 0)), Some(125));
    assert_eq!(step(p(0, 0), p(1, 1)), Some(177));
    assert_eq!(map.step_cost(p(0, 0), p(1, 1), Distance::Square), Some(125));
    assert_eq!(step(p(0, 0), p(0, 0)), None);
    assert_eq!(step(p(0, 0), p(2, 0)), None);
}

/// Zero-cost terrain, negative-cost furniture and bounds never allow travel or spend moves.
#[test]
fn collisions_are_free_and_do_not_wrap() {
    use Direction::*;
    let mut world = World::new(map(&[".#", "X."]), p(0, 0)).unwrap();
    for direction in [North, West, East, South] {
        assert_eq!(world.apply(Action::Step(direction)), Outcome::Blocked);
    }
    assert_eq!((world.player(), world.elapsed_moves()), (p(0, 0), 0));
    assert_eq!(world.apply(Action::Step(SouthEast)), Outcome::Moved);
    assert_eq!(world.apply(Action::Step(East)), Outcome::Blocked);
    assert_eq!(world.apply(Action::Step(South)), Outcome::Blocked);
    assert_eq!(world.apply(Action::Wait), Outcome::Waited);
    assert_eq!(world.elapsed_moves(), 242);
    assert!(World::new(map(&["#"]), p(0, 0)).is_err());
    assert!(World::new(map(&["."]), p(1, 0)).is_err());
}

/// Wood and cardboard doors both open. Only the open wood door has TRANSPARENT.
/// Even with current rules, a map outside a scenario keeps its full-turn close.
#[test]
fn door_transitions_affect_los_and_movement() {
    use Direction::*;
    for (row, visible, step_cost, wave) in [
        (".+.", true, 100, None),
        (".D.", false, 125, None),
        (".+.", true, 100, Some(crt_core::Wave::CURRENT)),
    ] {
        let mut world = World::new(map(&[row]), p(0, 0)).unwrap();
        if let Some(wave) = wave {
            world.enable_wave(wave).unwrap();
        }
        assert!(world.map().sees(p(0, 0), p(1, 0)));
        assert!(!world.map().sees(p(0, 0), p(2, 0)));
        assert_eq!(world.apply(Action::Step(East)), Outcome::Opened);
        assert_eq!(world.map().sees(p(0, 0), p(2, 0)), visible);
        assert_eq!(world.player(), p(0, 0));
        assert_eq!(world.apply(Action::Close(East)), Outcome::Closed);
        assert_eq!(world.elapsed_moves(), 200);
        assert!(!world.map().sees(p(0, 0), p(2, 0)));
        assert_eq!(world.apply(Action::Close(East)), Outcome::Blocked);
        assert_eq!(world.apply(Action::Open(East)), Outcome::Opened);
        assert_eq!(world.elapsed_moves(), 300);
        assert_eq!(world.apply(Action::Step(East)), Outcome::Moved);
        assert_eq!(world.player(), p(1, 0));
        assert_eq!(world.elapsed_moves(), 300 + step_cost);
    }
}

/// Sight is separate from walkability. A window permits sight while blocking the player.
#[test]
fn transparent_barriers_and_map_edges() {
    let map = map(&[".w.#."]);
    assert!(map.sees(p(0, 0), p(3, 0)));
    assert!(!map.sees(p(0, 0), p(4, 0)));
    assert!(!map.sees(p(0, 0), p(5, 0)));
    assert!(!map.sees(p(5, 0), p(5, 0)));
    assert!(map.at(p(1, 0)).unwrap().move_cost().is_none());
}

/// Match BN's four-direction wall symbols. Doors and glass connect but keep their own glyph.
#[test]
fn auto_walls_join_corners_and_junctions() {
    let map = map(&["##+##", "#.#.#", "#w###", "#.#.#", "#####"]);
    let rows: Vec<String> = (0..map.height())
        .map(|y| {
            (0..map.width())
                .map(|x| map.terrain_symbol(p(x, y)).unwrap())
                .collect()
        })
        .collect();
    assert_eq!(rows, ["┌─+─┐", "│.│.│", r#"├"┼─┤"#, "│.│.│", "└─┴─┘"]);
    assert_eq!(map.terrain_symbol(p(5, 0)), None);
}

/// Old mapgen ids must resolve to the same tile without changing the number of definitions.
#[test]
fn legacy_mapgen_ids_resolve_to_canonical_tiles() {
    let catalog = catalog();
    for (alias, current) in [
        ("t_wall_h", "t_wall"),
        ("t_wall_v", "t_wall"),
        ("t_hole", "t_open_air"),
    ] {
        assert!(std::ptr::eq(
            catalog.terrain(alias).unwrap(),
            catalog.terrain(current).unwrap()
        ));
    }
    assert_eq!(
        catalog.furniture("f_floor_canvas").unwrap().id,
        "f_punching_bag"
    );
}

/// Rebuild a BN cabin from nested palettes and weighted local overrides, checking both layers.
#[test]
fn real_cabin_is_reproducible_per_seed() {
    let data = catalog();
    assert_eq!(data.palette_names().len(), 207);
    let file = include_str!("../../../data/json/mapgen/cabin.json");
    let records: Vec<serde_json::Value> = serde_json::from_str(file).unwrap();
    let record = records
        .into_iter()
        .find(|m| m["om_terrain"] == "cabin_3")
        .unwrap();
    let spec: MapSpec = serde_json::from_value(record["object"].clone()).unwrap();
    let generate = |seed| {
        let map = spec.build_seeded(data, seed).unwrap();
        assert_eq!((map.width(), map.height()), (24, 24));
        assert_eq!(map.at(p(10, 5)).unwrap().terrain.id, "t_wall_log");
        assert_eq!(
            map.at(p(11, 6)).unwrap().furniture.unwrap().id,
            "f_cupboard"
        );
        assert_eq!(map.at(p(11, 15)).unwrap().terrain.id, "t_grass");
        assert_eq!(map.at(p(11, 15)).unwrap().furniture.unwrap().id, "f_bench");
        let mut cells = Vec::new();
        for y in 0..map.height() {
            for x in 0..map.width() {
                let cell = map.at(p(x, y)).unwrap();
                cells.push((
                    cell.terrain.id.as_str(),
                    cell.furniture.map(|f| f.id.as_str()),
                ));
            }
        }
        cells
    };
    let a = generate(42);
    let b = generate(43);
    assert_eq!(a, generate(42));
    assert_ne!(a, b);
}

/// An entire fence shares one sampled parameter and the gate must match the selected material.
#[test]
fn map_parameters_are_shared_across_tiles() {
    let spec: MapSpec =
        serde_json::from_str(r#"{"rows":["$$f$$"],"palettes":["farm_dairy_palette"]}"#).unwrap();
    for seed in [0, 1, 2, 3, 42, u64::MAX] {
        let map = spec.build_seeded(catalog(), seed).unwrap();
        let id = |x| map.at(p(x, 0)).unwrap().terrain.id.as_str();
        assert!([1, 3, 4].into_iter().all(|x| id(x) == id(0)));
        let gate = match id(0) {
            "t_splitrail_fence" => "t_splitrail_fencegate_c",
            "t_chainfence" => "t_chaingate_c",
            "t_fence_barbed" => "t_gate_metal_c",
            "t_privacy_fence" => "t_privacy_fencegate_c",
            other => panic!("unexpected fence {other}"),
        };
        assert_eq!(id(2), gate);
    }
}

/// A region assembled at once must match the same sectors generated individually in reverse order.
#[test]
fn sector_generation_is_independent_of_visit_order() {
    use crt_core::overmap::{Overmap, REGION_SIZE, SECTOR_SIZE};
    let plan = Overmap::new(42);
    let data = catalog();
    let map = plan.generate(data).unwrap();
    assert_eq!((map.width(), map.height()), (120, 120));
    assert!(plan.generate_sector(data, p(REGION_SIZE, 0)).is_err());
    for sy in (0..REGION_SIZE).rev() {
        for sx in (0..REGION_SIZE).rev() {
            let local = plan.generate_sector(data, p(sx, sy)).unwrap();
            for y in 0..SECTOR_SIZE {
                for x in 0..SECTOR_SIZE {
                    let a = local.at(p(x, y)).unwrap();
                    let b = map
                        .at(p(sx * SECTOR_SIZE + x, sy * SECTOR_SIZE + y))
                        .unwrap();
                    assert_eq!(a.terrain.id, b.terrain.id);
                    assert_eq!(a.furniture.map(|f| &f.id), b.furniture.map(|f| &f.id));
                }
            }
        }
    }
}

/// Two road lanes and both river banks must meet exactly on opposite sides of each seam.
#[test]
fn road_and_river_seams_are_continuous() {
    use crt_core::overmap::{Overmap, REGION_SIZE, SECTOR_SIZE};
    use Direction::*;
    for seed in [0, 1, 42, u64::MAX] {
        let plan = Overmap::new(seed);
        let map = plan.generate(catalog()).unwrap();
        for y in 0..REGION_SIZE {
            for x in 0..REGION_SIZE {
                let sector = plan.sector(p(x, y)).unwrap();
                for (dir, edge) in [(East, x + 1), (South, y + 1)] {
                    if edge == REGION_SIZE {
                        continue;
                    }
                    for offset in 0..SECTOR_SIZE {
                        let (dx, dy) = if dir == East {
                            (SECTOR_SIZE - 1, offset)
                        } else {
                            (offset, SECTOR_SIZE - 1)
                        };
                        let a = p(x * SECTOR_SIZE + dx, y * SECTOR_SIZE + dy);
                        let b = a.neighbor(dir).unwrap();
                        let first = map.at(a).unwrap().terrain;
                        let second = map.at(b).unwrap().terrain;
                        let water = first.flags.contains("SWIMMABLE");
                        assert_eq!(
                            water,
                            second.flags.contains("SWIMMABLE"),
                            "seed {seed} seam {a:?}"
                        );
                        if water {
                            assert_eq!(first.id, second.id);
                        }
                        let road = sector.road(dir) && (11..=12).contains(&offset);
                        for terrain in [first, second] {
                            assert_eq!(
                                road,
                                matches!(terrain.id.as_str(), "t_pavement" | "t_pavement_y"),
                                "seed {seed} seam {a:?}"
                            );
                        }
                    }
                }
            }
        }
    }
}

/// A route through closed doors must be playable with ordinary step keys and no hidden mutations.
#[test]
fn route_prices_each_door_only_when_opening_it() {
    use Direction::*;
    let mut world = World::new(map(&[".+.D."]), p(0, 0)).unwrap();
    let outward = world
        .map()
        .route(world.player(), p(4, 0), world.distance)
        .unwrap();
    assert_eq!(outward.steps, [East; 6]);
    assert_eq!(outward.moves, 650);
    assert_eq!(world.map().at(p(1, 0)).unwrap().terrain.id, "t_door_c");
    for step in outward.steps {
        assert_ne!(world.apply(Action::Step(step)), Outcome::Blocked);
    }
    assert_eq!(world.elapsed_moves(), outward.moves);
    let back = world
        .map()
        .route(world.player(), p(0, 0), world.distance)
        .unwrap();
    assert_eq!(back.steps, [West; 4]);
    assert_eq!(back.moves, 450);
}

/// The two diagonal steps around the water are cheaper than the direct route through it.
#[test]
fn route_uses_the_selected_metric_and_handles_impossible_goals() {
    use Direction::*;
    let terrace = map(&[".~.#.", "...#."]);
    for (distance, moves) in [(Distance::Circular, 284), (Distance::Square, 200)] {
        let route = terrace.route(p(0, 0), p(2, 0), distance).unwrap();
        assert_eq!(route.steps, [SouthEast, NorthEast]);
        assert_eq!(route.moves, moves);
        for end in [p(3, 0), p(4, 0), p(5, 0)] {
            assert!(terrace.route(p(0, 0), end, distance).is_none());
        }
        let stay = terrace.route(p(0, 0), p(0, 0), distance).unwrap();
        assert_eq!(stay.moves, 0);
        assert!(stay.steps.is_empty());
    }
}

/// Exercise both legs in a real World, including door bumps, on different river orientations.
#[test]
fn generated_routes_can_be_walked() {
    use crt_core::overmap::{Overmap, Site};
    for seed in [0, 1, 2, 3, 7, 42, 2026, u64::MAX] {
        let plan = Overmap::new(seed);
        let mut world = World::new(
            plan.generate(catalog()).unwrap(),
            plan.landmark(Site::Shelter).unwrap(),
        )
        .unwrap();
        for site in [Site::Depot, Site::Tower] {
            let target = plan.landmark(site).unwrap();
            let before = world.elapsed_moves();
            let route = world
                .map()
                .route(world.player(), target, world.distance)
                .unwrap();
            for step in route.steps {
                assert_ne!(
                    world.apply(Action::Step(step)),
                    Outcome::Blocked,
                    "seed {seed}"
                );
            }
            assert_eq!(world.player(), target);
            assert_eq!(world.elapsed_moves() - before, route.moves);
        }
    }
}

/// Check both regional layers against the actual default ground and aquatic plant tables.
#[test]
fn default_region_replaces_templates_on_every_square() {
    let data = catalog();
    assert_eq!(data.regional_template_count(), 19);
    let spec: MapSpec = serde_json::from_value(serde_json::json!({
        "rows":["........................"], "fill_ter":"t_region_groundcover",
        "furniture":{".":"f_region_water_plant"}
    }))
    .unwrap();
    let mut terrain = std::collections::BTreeSet::new();
    let mut furniture = std::collections::BTreeSet::new();
    for seed in 0..8 {
        let map = spec.build_seeded(data, seed).unwrap();
        for x in 0..map.width() {
            let cell = map.at(p(x, 0)).unwrap();
            terrain.insert(cell.terrain.id.as_str());
            furniture.insert(cell.furniture.unwrap().id.as_str());
        }
    }
    assert_eq!(terrain, ["t_dirt", "t_grass", "t_grass_dead"].into());
    assert_eq!(furniture, ["f_cattails", "f_lilypad", "f_lotus"].into());
}
