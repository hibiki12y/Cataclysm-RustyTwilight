//! Compare assembled BN layouts with the actual generated sections, then traverse them.
use crt_core::{
    character::CharacterCatalog,
    overmap::{
        Building, BuildingStart, Frontier, LevelCoord, Overmap, RegionCoord, Site, SiteCatalog,
        SiteStairs, Vertical, SECTOR_SIZE,
    },
    Action, Catalog, Direction, Distance, MapLibrary, Outcome, Point, SpawnKind, World,
};
use std::{path::Path, sync::OnceLock};

fn checkout() -> &'static (Catalog, MapLibrary, SiteCatalog, CharacterCatalog) {
    static DATA: OnceLock<(Catalog, MapLibrary, SiteCatalog, CharacterCatalog)> = OnceLock::new();
    DATA.get_or_init(|| {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
        let (data, maps) = Catalog::load_with_start_maps(&root).unwrap();
        let sites = data.site_catalog().unwrap();
        let characters = data.character_catalog().unwrap();
        (data, maps, sites, characters)
    })
}

fn point(x: u16, y: u16) -> Point {
    Point { x, y }
}

/// Compare every square and placement with its sibling map. Cells containing roads,
/// doors, stairs and furniture must survive the merge at the original OMT offsets.
#[test]
fn originals_survive_assembly() {
    let (data, maps, sites, _) = checkout();
    let (mut stairs, mut road, mut furniture) = (0, 0, 0);
    for (id, z, side) in [
        ("hospital", 0, 3),
        ("school", 0, 3),
        ("campground", 0, 2),
        ("town_hall", 0, 2),
        ("town_hall", 1, 2),
        ("town_hall", 2, 2),
    ] {
        let floor = sites.build_floor(data, maps, id, z, 42).unwrap();
        let width = side * SECTOR_SIZE;
        assert_eq!(floor.offset, [0, 0]);
        assert_eq!(floor.sections.len(), usize::from(side * side));
        assert_eq!(
            (floor.generated.map.width(), floor.generated.map.height()),
            (width, width)
        );
        assert_eq!(floor.section_at(point(width, 0)), None);
        let mut spawns = Vec::new();
        for s in &floor.sections {
            let chunk = maps.build_start(data, &s.map, 42).unwrap();
            assert_eq!(s.turns, 0, "{id} {}", s.map);
            assert_eq!(s.translate(point(24, 0)), None);
            for y in 0..24 {
                for x in 0..24 {
                    let p = point(x, y);
                    let at = s.translate(p).unwrap();
                    assert_eq!(floor.section_at(at), Some(s));
                    let expected = chunk.map.at(p).unwrap();
                    let actual = floor.generated.map.at(at).unwrap();
                    assert_eq!(expected.terrain.id, actual.terrain.id);
                    assert_eq!(
                        expected.furniture.map(|f| &f.id),
                        actual.furniture.map(|f| &f.id)
                    );
                    furniture += usize::from(actual.furniture.is_some());
                    stairs += usize::from(
                        actual.terrain.flags.contains("GOES_DOWN")
                            || actual.terrain.flags.contains("GOES_UP"),
                    );
                    road += usize::from(actual.terrain.id.contains("pavement"));
                }
            }
            for mut spawn in chunk.spawns {
                spawn.position = s.translate(spawn.position).unwrap();
                spawns.push(spawn);
            }
        }
        assert_eq!(floor.generated.spawns, spawns);
        if z == 0 {
            let count: u64 = spawns
                .iter()
                .filter(|s| s.kind == SpawnKind::Monster)
                .map(|s| u64::from(s.count))
                .sum();
            let world = World::from_sector(floor.generated, 42).unwrap();
            assert!(world.instances().count() > 0 && count > 0);
            assert_eq!(
                world.monsters().len() as u64 + world.unplaced_monsters(),
                count
            );
            for s in &floor.sections {
                assert!(
                    (0..24).any(|y| (0..24).any(|x| world
                        .map()
                        .route(
                            world.player(),
                            s.translate(point(x, y)).unwrap(),
                            Distance::Circular
                        )
                        .is_some())),
                    "{id} {}",
                    s.map
                );
            }
        }
    }
    assert!(stairs > 0 && road > 0 && furniture > 0);
    assert!(sites.build_floor(data, maps, "mall", 0, 42).is_err());
    assert!(sites.build_floor(data, maps, "town_hall", -10, 42).is_err());
}

fn resume(world: &World<'_>, mut base: World<'_>, stairs: Option<&SiteStairs>) {
    let snap = world.snapshot().unwrap();
    let catalog = base.map().catalog();
    base.restore_snapshot(&snap, |zone| {
        assert_eq!(zone, SiteStairs::ZONE);
        stairs.unwrap().generate(catalog, &checkout().1)
    })
    .unwrap();
    assert_eq!(
        serde_json::to_vec(&snap).unwrap(),
        serde_json::to_vec(&base.snapshot().unwrap()).unwrap()
    );
}

/// Regenerate every parked level from the separately prepared start. A
/// matching player square alone would not catch lost items or changed actors.
fn resume_building<'a>(w: &World<'a>, mut valley: World<'a>, b: &Building<'a>) -> World<'a> {
    let snap = w.snapshot().unwrap();
    valley
        .restore_snapshot(&snap, |zone| {
            let at = LevelCoord::from_zone_id(zone).unwrap();
            assert_eq!(at.region, Building::REGION);
            b.fresh(at.z)
        })
        .unwrap();
    valley.validate_layered_zones().unwrap();
    assert_eq!(
        serde_json::to_vec(&snap).unwrap(),
        serde_json::to_vec(&valley.snapshot().unwrap()).unwrap()
    );
    valley
}

fn check_path(w: &World<'_>, start: &BuildingStart<'_>) {
    start.validate(w).unwrap();
    let mut z = start.z;
    let mut at = w.player();
    let stair = if z > 0 { Vertical::Down } else { Vertical::Up };
    let back = if z > 0 { Vertical::Up } else { Vertical::Down };
    let floor = |z| {
        w.zone_map(
            &LevelCoord {
                region: Building::REGION,
                z,
            }
            .zone_id(),
        )
        .unwrap()
    };
    for &(from, to) in start.stairs() {
        let map = floor(z);
        assert!(map.route(at, from, Distance::Circular).is_some());
        assert!(stair.available(map.at(from).unwrap()));
        z -= z.signum();
        assert!(back.available(floor(z).at(to).unwrap()));
        at = to;
    }
    assert_eq!(z, 0);
    let west = start.building.gate(Direction::West).unwrap();
    let ground = floor(0);
    let route = ground.route(at, west, Distance::Circular);
    match start.building.id.as_str() {
        "s_restaurant_foodplace" => {
            assert!(route.is_none());
            assert_eq!(
                ground
                    .at(at.neighbor(Direction::North).unwrap())
                    .unwrap()
                    .terrain
                    .id,
                "t_door_metal_locked"
            );
        }
        "lab_mutagen_6_level" => {
            assert!(route.is_none());
            assert_eq!(
                ground.at(point(52, 9)).unwrap().terrain.id,
                "t_card_science"
            );
            assert_eq!(
                ground.at(point(52, 8)).unwrap().terrain.id,
                "t_door_metal_locked"
            );
            assert!(ground.route(at, point(53, 9), Distance::Circular).is_some());
        }
        _ => assert!(route.is_some()),
    }
}

fn exercise(seed: u64, extended: bool) {
    let (data, maps, sites, chars) = checkout();
    let region = Overmap::new(seed);
    let plan = Frontier::new(seed);
    let home = region.landmark(Site::Shelter).unwrap();
    let initial = World::new(region.generate(data).unwrap(), home).unwrap();
    let mut missed = Vec::new();
    let mut linked = Vec::new();
    let mut buildings = Vec::new();
    for loc in chars.start_locations() {
        if !extended
            && !matches!(
                loc,
                "sloc_basement_meth"
                    | "sloc_lmoe_empty"
                    | "sloc_basement_game"
                    | "sloc_subway"
                    | "sloc_mine_finale"
                    | "sloc_swamp"
            )
        {
            continue;
        }
        let ids = chars.projected_start_maps(loc, data, maps);
        let mut w = initial.clone();
        let start = sites
            .prepare_start(&mut w, &region, maps, loc, &ids)
            .unwrap();
        if start.site.fallback {
            missed.push(loc);
        }
        let mut restored = initial.clone();
        let other = sites
            .prepare_start(&mut restored, &region, maps, loc, &ids)
            .unwrap();
        assert_eq!(other, start);
        start.activate(&mut w, maps).unwrap();
        assert_eq!(w.player(), start.site.position, "{seed} {loc}");
        assert!(w.items_at(w.player()).is_empty());
        assert!(!w.monsters().iter().any(|m| m.position == w.player()));
        assert_eq!(w.elapsed_moves(), 0);
        if let Some(floor) = &start.building {
            assert!(!start.site.fallback && start.stairs.is_none());
            buildings.push(loc);
            assert!(ids.contains(&start.site.map));
            assert_ne!(floor.z, 0);
            assert_eq!(
                w.level_coord(),
                Some(LevelCoord {
                    region: Building::REGION,
                    z: floor.z
                })
            );
            assert!(floor
                .building
                .sections(floor.z)
                .unwrap()
                .iter()
                .any(|s| s.map == start.site.map
                    && Overmap::sector_of(s.origin) == Overmap::sector_of(w.player())));
            assert_eq!(
                w.visited_zones().count(),
                usize::from(floor.z.unsigned_abs()) + 2
            );
            assert!(start.activate(&mut w, maps).is_err());
            check_path(&w, floor);
            let copy = resume_building(&w, restored, &other.building.as_ref().unwrap().building);
            check_path(&copy, floor);
            let valley = copy.zone_map("valley").unwrap();
            for d in [
                Direction::North,
                Direction::East,
                Direction::South,
                Direction::West,
            ] {
                let exit = plan.exit(RegionCoord::VALLEY, valley, d).unwrap();
                assert!(valley.route(home, exit, Distance::Circular).is_some());
            }
            continue;
        }
        resume(&w, restored.clone(), start.stairs.as_ref());
        if let Some(stairs) = &start.stairs {
            linked.push(loc);
            assert_eq!(w.active_zone(), SiteStairs::ZONE);
            assert!(start.activate(&mut w, maps).is_err());
            assert_eq!(w.player(), stairs.up);
            assert!(w
                .map()
                .at(stairs.up)
                .unwrap()
                .terrain
                .flags
                .contains("GOES_UP"));
            stairs.travel(&mut w).unwrap();
            assert!(w.elapsed_moves() > 0);
            assert_eq!(w.player(), stairs.down);
            assert!(w
                .map()
                .at(stairs.down)
                .unwrap()
                .terrain
                .flags
                .contains("GOES_DOWN"));
            resume(&w, restored.clone(), Some(stairs));
        }
        assert_eq!(w.active_zone(), "valley");
        assert!(
            w.map()
                .route(w.player(), home, Distance::Circular)
                .is_some(),
            "{seed} {loc}"
        );
        for d in [
            Direction::North,
            Direction::East,
            Direction::South,
            Direction::West,
        ] {
            assert!(
                plan.exit(RegionCoord::VALLEY, w.map(), d).is_some(),
                "{seed} {loc} {d:?}"
            );
        }
        if let Some(stairs) = &start.stairs {
            let before = w.elapsed_moves();
            stairs.travel(&mut w).unwrap();
            assert_eq!(w.player(), stairs.up);
            assert!(w.elapsed_moves() > before);
            resume(&w, restored, Some(stairs));
        }
        if matches!(loc, "sloc_swamp" | "sloc_mine_finale" | "sloc_subway") {
            let sector = Overmap::sector_of(w.player());
            let ids = (0..24)
                .flat_map(|x| (0..24).map(move |y| point(sector.x * 24 + x, sector.y * 24 + y)))
                .map(|p| w.map().at(p).unwrap().terrain.id.as_str())
                .collect::<Vec<_>>();
            let (map, tile) = match loc {
                "sloc_swamp" => ("forest_water", "t_water_sh"),
                "sloc_mine_finale" => ("mine_finale", "t_rock"),
                _ => ("subway", "t_railroad_track"),
            };
            assert_eq!(start.site.map, map);
            assert!(ids.contains(&tile), "{seed} {loc} {tile}");
        }
    }
    eprintln!(
        "seed {seed}: {} linked {linked:?}, {} alternative {missed:?}",
        linked.len(),
        missed.len()
    );
    if extended {
        assert_eq!(linked.len(), 7);
        assert_eq!(missed.len(), 9);
        assert_eq!(
            buildings,
            [
                "nuclear_plant",
                "sloc_apartments_house",
                "sloc_apartments_rooftop",
                "sloc_convention_center_rooftop",
                "sloc_lab_concourse_area",
                "sloc_mall_loading_area_roof",
                "sloc_oil_platform",
                "sloc_private_resort",
                "sloc_restaraunt_foodplace_break_room",
            ]
        );
    } else {
        assert_eq!(linked, ["sloc_basement_meth", "sloc_lmoe_empty"]);
        assert_eq!(missed, ["sloc_basement_game"]);
    }
}

/// Some world seeds roll only blocked layouts in their first nine attempts.
/// Both starting modes must find real stairs and regenerate the same floors.
#[test]
fn obstructed_rolls_keep_the_requested_building() {
    let (data, maps, sites, chars) = checkout();
    for (seed, loc, z) in [
        (104, "sloc_lab_concourse_area", -3),
        (161, "sloc_lab_concourse_area", -3),
        (297, "sloc_lab_concourse_area", -3),
        (397, "nuclear_plant", 1),
    ] {
        let region = Overmap::new(seed);
        let home = region.landmark(Site::Shelter).unwrap();
        let mut w = World::new(region.generate_layered(data).unwrap(), home).unwrap();
        let mut valley = w.clone();
        let ids = chars.projected_start_maps(loc, data, maps);
        let start = sites
            .prepare_expedition(&mut w, &region, maps, loc, &ids)
            .unwrap();
        let other = sites
            .prepare_start(&mut valley, &region, maps, loc, &ids)
            .unwrap();
        assert_eq!(start, other);
        assert!(!start.site.fallback, "{seed} {loc}");
        assert!(ids.contains(&start.site.map));
        let floor = start.building.as_ref().unwrap();
        assert_eq!(floor.building.seed, seed);
        assert_eq!(floor.z, z);
        start.activate(&mut w, maps).unwrap();
        check_path(&w, floor);
        let copy = resume_building(&w, valley, &other.building.unwrap().building);
        check_path(&copy, floor);
    }
}

/// Walk both ways through a real column, crossing a section boundary
/// and saving on the surface. An elevation label cannot substitute for travel.
#[test]
fn scenario_stairs_return_to_the_same_floor() {
    let (data, maps, sites, chars) = checkout();
    let walk = |w: &mut World<'_>, goal| {
        // A monster can cross the route while we walk through the resort.
        // Replan after each action instead of walking a stale list of steps.
        for _ in 0..256 {
            if w.player() == goal {
                break;
            }
            assert!(w.hp() > 0);
            let route = w.walking_route(goal).unwrap();
            w.apply(Action::Step(route.steps[0]));
        }
        assert_eq!(w.player(), goal);
        assert!(w.hp() > 0);
    };
    for (location, seed, z) in [
        ("nuclear_plant", 0, 1),
        ("sloc_convention_center_rooftop", 42, 2),
        ("sloc_mall_loading_area_roof", 42, 2),
        ("sloc_oil_platform", 42, 2),
        ("sloc_private_resort", 9, 1),
        ("sloc_apartments_rooftop", 12345, 6),
        ("sloc_apartments_house", 42, 3),
        ("sloc_restaraunt_foodplace_break_room", 42, 1),
    ] {
        let region = Overmap::new(seed);
        let home = region.landmark(Site::Shelter).unwrap();
        let mut w = World::new(region.generate_layered(data).unwrap(), home).unwrap();
        let ids = chars.projected_start_maps(location, data, maps);
        let start = sites
            .prepare_expedition(&mut w, &region, maps, location, &ids)
            .unwrap();
        let column = start.building.as_ref().unwrap();
        assert_eq!(column.z, z);
        let valley = w.clone();
        assert!(column.validate(&w).is_err());
        start.activate(&mut w, maps).unwrap();
        check_path(&w, column);
        let building = &column.building;
        for &(from, to) in column.stairs() {
            walk(&mut w, from);
            building.travel(&mut w, Vertical::Down).unwrap();
            assert_eq!(w.player(), to);
        }
        assert_eq!(w.elevation(), 0);
        if location != "sloc_restaraunt_foodplace_break_room" {
            let west = building.gate(Direction::West).unwrap();
            walk(&mut w, west);
            if location == "sloc_oil_platform" {
                let water = west.neighbor(Direction::West).unwrap();
                assert!(w
                    .map()
                    .at(water)
                    .unwrap()
                    .terrain
                    .flags
                    .contains("SWIMMABLE"));
                assert!(!w
                    .map()
                    .at(west)
                    .unwrap()
                    .terrain
                    .flags
                    .contains("SWIMMABLE"));
            }
        }
        let mut w = resume_building(&w, valley, building);
        for &(from, to) in column.stairs().iter().rev() {
            walk(&mut w, to);
            building.travel(&mut w, Vertical::Up).unwrap();
            assert_eq!(w.player(), from);
        }
        walk(&mut w, start.site.position);
        assert_eq!(w.elevation(), z);
        assert!(w.elapsed_moves() >= 2 * z as u64 * u64::from(crt_core::MOVES_PER_TURN));
    }
}

/// Recreate both sides of a real house and shelter before and after climbing,
/// and sample three terrains that BN generates without a JSON tile grid.
#[test]
fn lower_start_and_procedural_terrain() {
    exercise(42, false);
}

/// Sweep all scenario choices at four seeds, including both sides of each lower
/// start and a regeneration from the original valley for every checkpoint.
#[test]
#[ignore = "extended assembled site and restore sweep"]
fn all_linked_starts() {
    for seed in [0, 42, 12345, u64::MAX] {
        exercise(seed, true);
    }
}

/// Start at a marked entrance in the real campground, cross both OMT seams
/// in each direction with ordinary movement and resume the populated map.
#[test]
fn walk_across_all_four_quadrants() {
    let (data, maps, sites, _) = checkout();
    let fresh = || {
        let g = sites.build_floor(data, maps, "campground", 0, 42).unwrap();
        World::from_frontier(g.generated, 42, point(23, 23)).unwrap()
    };
    let mut w = fresh();
    assert!(!w.monsters().is_empty() && w.instances().count() > 0);
    for p in [point(24, 23), point(24, 24), point(23, 24), point(23, 23)] {
        let path = w.walking_route(p).unwrap();
        assert_eq!(path.steps.len(), 1);
        assert_eq!(w.apply(Action::Step(path.steps[0])), Outcome::Moved);
        assert_eq!(w.player(), p);
    }
    resume(&w, fresh(), None);
}

/// Roof sections retain their original transparent air, but the assembled level must
/// reject both a path and an entrance on an unsupported square.
#[test]
fn upper_floor_enforces_real_support() {
    let (data, maps, sites, _) = checkout();
    let floor = sites.build_floor(data, maps, "town_hall", 2, 42).unwrap();
    let map = &floor.generated.map;
    let points = || (0..map.height()).flat_map(|y| (0..map.width()).map(move |x| point(x, y)));
    let air = points()
        .find(|&p| map.at(p).unwrap().terrain.flags.contains("NO_FLOOR"))
        .unwrap();
    let stair = points()
        .find(|&p| map.at(p).unwrap().terrain.flags.contains("GOES_DOWN"))
        .unwrap();
    assert!(map.standing_cost(stair).is_some());
    assert_eq!(map.standing_cost(air), None);
    assert!(map.route(stair, air, Distance::Circular).is_none());
    assert!(World::from_frontier(floor.generated, 42, air).is_err());
}

/// A scenario can add stairs inside the same valley as the shelter. Check
/// both directions, wrong-zone rejection and a restored basement's own link.
#[test]
fn a_house_basement_is_not_the_shelter() {
    use crt_core::overmap::Vertical::{Down, Up};
    let (data, maps, sites, chars) = checkout();
    let region = Overmap::new(43);
    let home = region.landmark(Site::Shelter).unwrap();
    let loc = "sloc_basement_meth";
    let ids = chars.projected_start_maps(loc, data, maps);
    let fresh = || {
        let mut w = World::new(region.generate_layered(data).unwrap(), home).unwrap();
        let start = sites
            .prepare_start(&mut w, &region, maps, loc, &ids)
            .unwrap();
        w.set_survivor(crt_core::Survivor::new(data)).unwrap();
        w.enable_needs().unwrap();
        let calendar = crt_core::Calendar::default();
        w.enable_settlement(calendar).unwrap();
        w.enable_senses(calendar).unwrap();
        w.enable_environment(calendar, 43).unwrap();
        (w, start)
    };
    let (mut w, start) = fresh();
    let stairs = start.stairs.as_ref().unwrap();
    assert!(w.validate_site_zones(Some(stairs)).is_err());
    start.activate(&mut w, maps).unwrap();
    assert!(w.validate_layered_zones().is_err());
    assert!(stairs.matches_vertical(&w, Up));
    assert!(!stairs.matches_vertical(&w, Down));
    let (mut restored, other) = fresh();
    restored
        .restore_snapshot(&w.snapshot().unwrap(), |id| {
            assert_eq!(id, SiteStairs::ZONE);
            other.stairs.as_ref().unwrap().generate(data, maps)
        })
        .unwrap();
    restored.validate_site_zones(other.stairs.as_ref()).unwrap();
    assert_eq!(restored.map().initial_fields().len(), 5);
    assert_eq!(
        serde_json::to_vec(&w.snapshot().unwrap()).unwrap(),
        serde_json::to_vec(&restored.snapshot().unwrap()).unwrap()
    );
    stairs.travel(&mut restored).unwrap();
    assert!(stairs.matches_vertical(&restored, Down));
    assert!(!stairs.matches_vertical(&restored, Up));
    let before = restored.elapsed_moves();
    assert!(Frontier::new(43)
        .travel_vertical(&mut restored, maps, Down)
        .is_err());
    assert_eq!(restored.elapsed_moves(), before);
    stairs.travel(&mut restored).unwrap();
    restored.validate_site_zones(Some(stairs)).unwrap();
}

/// What: settling `office_tower_hiddenlab` under `Wave::CURRENT` packs stackable
/// `paper` piles into one object per stack (preserving all sheets and snapshot
/// round-trip), while closed-gate `0.209.0` preserves legacy single-sheet stacks
/// and rejects tampered snapshots with `loose > default_charges` on `paper`.
/// Why: guards `[LPB-02]` against `office_tower_hiddenlab`'s 38k-item explosion
/// and verifies strict `W_MAPGEN_RULES` wave gating.
/// How: builds and enters `office_tower_hiddenlab` z=0 in `Wave::CURRENT`, checks
/// counts/sheets/snapshot parity, then verifies a synthetic `paper` spawn under
/// `Wave::of_release("0.209.0")`.
#[test]
fn office_tower_hiddenlab_packs_stackable_paper_and_gates_legacy_wave() {
    use crt_core::{Calendar, MapSpec, Survivor, Wave};
    use serde_json::json;

    let (data, maps, sites, _) = checkout();
    let region = Overmap::new(42);
    let home = region.landmark(Site::Shelter).unwrap();
    let new_campaign = |wave: Wave| {
        let mut w = World::new(region.generate(data).unwrap(), home).unwrap();
        w.enable_wave(wave).unwrap();
        w.set_survivor(Survivor::new(data)).unwrap();
        w.enable_needs().unwrap();
        w.enable_settlement(Calendar::default()).unwrap();
        w
    };

    let floor = sites
        .build_floor(data, maps, "office_tower_hiddenlab", 0, 42)
        .unwrap();
    let mut w = new_campaign(Wave::CURRENT);
    w.enter_zone(
        "office_tower_hiddenlab:z0",
        Some(World::from_sector(floor.generated, 42).unwrap()),
    )
    .unwrap();

    let total_instances = w.instances().count();
    let paper_stacks: Vec<(u64, u16)> = w
        .instances()
        .filter(|it| w.item_id(it.kind) == "paper")
        .map(|it| (it.id, w.pack_charges(it.id).unwrap_or(1)))
        .collect();
    let total_sheets: u64 = paper_stacks.iter().map(|&(_, n)| u64::from(n)).sum();
    let max_stack = paper_stacks.iter().map(|&(_, n)| n).max().unwrap_or(0);
    assert!(
        total_instances < 3_000,
        "expected compact instance count, got {total_instances}"
    );
    assert!(
        !paper_stacks.is_empty() && paper_stacks.len() <= 200,
        "expected stacked paper piles, got {}",
        paper_stacks.len()
    );
    assert!(
        total_sheets >= 10_000 && max_stack >= 100,
        "expected preserved paper sheets (total={total_sheets}, max_stack={max_stack})"
    );

    // Mid-state save/resume round-trip preserves exact stacked paper counts and snapshot bytes.
    let snap = w.snapshot().unwrap();
    let mut reloaded = new_campaign(Wave::CURRENT);
    reloaded
        .restore_snapshot(&snap, |zone| {
            assert_eq!(zone, "office_tower_hiddenlab:z0");
            let regen = sites
                .build_floor(data, maps, "office_tower_hiddenlab", 0, 42)
                .unwrap();
            World::from_sector(regen.generated, 42)
        })
        .unwrap();
    assert_eq!(
        serde_json::to_vec(&snap).unwrap(),
        serde_json::to_vec(&reloaded.snapshot().unwrap()).unwrap()
    );

    // Closed-gate `0.209.0` keeps legacy 1-sheet paper stacks and rejects loose > 1.
    let spec: MapSpec = serde_json::from_value(json!({
        "rows": ["...", "...", "..."],
        "fill_ter": "t_floor",
        "place_items": [{
            "item": [{"item": "paper", "charges": [25, 25], "prob": 100}],
            "x": 2,
            "y": 1,
            "chance": 100
        }]
    }))
    .unwrap();
    let gen_paper = || {
        let g = spec.build_populated(data, 7).unwrap();
        World::from_sector(g, 7)
    };
    let legacy_wave = Wave::of_release("0.209.0").unwrap();
    let mut current = new_campaign(Wave::CURRENT);
    current
        .enter_zone("paper_room", Some(gen_paper().unwrap()))
        .unwrap();
    let cur_papers: Vec<u16> = current
        .instances()
        .filter(|it| current.item_id(it.kind) == "paper")
        .map(|it| current.pack_charges(it.id).unwrap_or(1))
        .collect();
    assert_eq!(cur_papers, vec![25]);

    let mut legacy = new_campaign(legacy_wave);
    legacy
        .enter_zone("paper_room", Some(gen_paper().unwrap()))
        .unwrap();
    let old_papers: Vec<u16> = legacy
        .instances()
        .filter(|it| legacy.item_id(it.kind) == "paper")
        .map(|it| legacy.pack_charges(it.id).unwrap_or(1))
        .collect();
    assert_eq!(old_papers.len(), 25);
    assert!(old_papers.iter().all(|&n| n == 1));

    // Tampered 0.209.0 snapshot with loose=25 on paper must be rejected.
    let mut bad: serde_json::Value = serde_json::to_value(legacy.snapshot().unwrap()).unwrap();
    let first_paper = bad["zones"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .flat_map(|zone| zone["ground"].as_array_mut().unwrap().iter_mut())
        .find(|row| row["object"]["kind"] == "paper")
        .expect("paper row in legacy snapshot");
    first_paper["loose"] = json!(25);
    let bad_snap = serde_json::from_value(bad).unwrap();
    let mut check_old = new_campaign(legacy_wave);
    assert!(check_old
        .restore_snapshot(&bad_snap, |_| gen_paper())
        .is_err());
}
