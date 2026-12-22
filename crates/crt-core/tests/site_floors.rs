//! Compare assembled BN layouts with the actual generated sections, then traverse them.
use crt_core::{
    character::CharacterCatalog,
    overmap::{Frontier, Overmap, RegionCoord, Site, SiteCatalog, SiteStairs, SECTOR_SIZE},
    Action, Catalog, Direction, Distance, MapLibrary, Outcome, Point, SpawnKind, World,
};
use std::{path::Path, sync::OnceLock};

fn checkout() -> &'static (Catalog, MapLibrary, SiteCatalog, CharacterCatalog) {
    static DATA: OnceLock<(Catalog, MapLibrary, SiteCatalog, CharacterCatalog)> = OnceLock::new();
    DATA.get_or_init(|| {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
        let (data, maps) = Catalog::load_with_start_maps(&root).unwrap();
        (
            data,
            maps,
            SiteCatalog::load(&root).unwrap(),
            CharacterCatalog::load(&root).unwrap(),
        )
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

fn exercise(seed: u64, extended: bool) {
    let (data, maps, sites, chars) = checkout();
    let region = Overmap::new(seed);
    let plan = Frontier::new(seed);
    let home = region.landmark(Site::Shelter).unwrap();
    let initial = World::new(region.generate(data).unwrap(), home).unwrap();
    let mut missed = Vec::new();
    let mut linked = Vec::new();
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
        assert_eq!(
            sites
                .prepare_start(&mut restored, &region, maps, loc, &ids)
                .unwrap(),
            start
        );
        start.activate(&mut w, maps).unwrap();
        assert_eq!(w.player(), start.site.position, "{seed} {loc}");
        assert!(w.items_at(w.player()).is_empty());
        assert!(!w.monsters().iter().any(|m| m.position == w.player()));
        assert_eq!(w.elapsed_moves(), 0);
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
    } else {
        assert_eq!(linked, ["sloc_basement_meth", "sloc_lmoe_empty"]);
        assert_eq!(missed, ["sloc_basement_game"]);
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
