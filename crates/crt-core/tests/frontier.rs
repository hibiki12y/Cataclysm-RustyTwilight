//! Adjacent, lazily generated BN sites and the original valley.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::OnceLock;

use crt_core::overmap::{Frontier, FrontierRegion, Overmap, RegionCoord, RegionKind, SECTOR_SIZE};
use crt_core::{Catalog, Direction::*, Distance, GeneratedMap, Map, MapLibrary, Point, World};

const SIDES: [crt_core::Direction; 4] = [North, East, South, West];
const ORIGIN: RegionCoord = RegionCoord::VALLEY;

fn checkout() -> &'static (Catalog, MapLibrary) {
    static DATA: OnceLock<(Catalog, MapLibrary)> = OnceLock::new();
    DATA.get_or_init(|| {
        Catalog::load_with_maps(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json"))
            .unwrap()
    })
}

fn region(plan: &Frontier, coord: RegionCoord) -> FrontierRegion<'static> {
    let (data, maps) = checkout();
    plan.generate(data, maps, coord)
        .unwrap_or_else(|e| panic!("{coord:?}: {e:#}"))
}

const fn p(x: u16, y: u16) -> Point {
    Point { x, y }
}

fn copy_generated<'a>(generated: &GeneratedMap<'a>) -> GeneratedMap<'a> {
    GeneratedMap {
        map: generated.map.clone(),
        spawns: generated.spawns.clone(),
    }
}

fn tile<'a>(map: &Map<'a>, at: Point) -> (&'a str, Option<&'a str>) {
    let cell = map.at(at).unwrap();
    (
        cell.terrain.id.as_str(),
        cell.furniture.map(|f| f.id.as_str()),
    )
}

/// The origin has only one zone id. Adjacent coordinates use checked signed
/// arithmetic, so a checkpoint cannot alias a zone or wrap across the world.
#[test]
fn canonical_zone_ids_and_checked_neighbors() {
    assert_eq!(ORIGIN.zone_id(), "valley");
    for coord in [
        ORIGIN,
        RegionCoord::new(-1, 2),
        RegionCoord::new(i32::MIN, i32::MAX),
    ] {
        assert_eq!(RegionCoord::from_zone_id(&coord.zone_id()), Some(coord));
    }
    assert_eq!(RegionCoord::new(-1, 2).zone_id(), "frontier/-1/2");
    for id in [
        "",
        "frontier/0/0",
        "frontier/-0/1",
        "frontier/00/1",
        "frontier/1/+2",
        "frontier/1/2/",
        "frontier/2147483648/0",
        "cave",
        "valley/",
    ] {
        assert!(RegionCoord::from_zone_id(id).is_none(), "{id}");
    }
    assert_eq!(ORIGIN.neighbor(NorthWest), None);
    let corner = RegionCoord::new(i32::MIN, i32::MAX);
    assert_eq!(corner.neighbor(West), None);
    assert_eq!(corner.neighbor(South), None);
    let plan = Frontier::new(u64::MAX);
    let map = region(&plan, corner).generated.map;
    for direction in [West, South] {
        assert!(!plan.road(corner, direction));
        assert_eq!(plan.exit(corner, &map, direction), None);
    }
    assert_eq!(plan.exit(corner, &map, NorthEast), None);
    assert_eq!(plan.entry(corner, &map, North), None);
}

/// Verify the arterial and city street graph over negative and positive
/// districts without having to generate a single local BN map.
#[test]
fn both_sides_of_every_road_agree() {
    let mut kinds = [false; 5];
    for seed in [0, 1, 42, 81991, u64::MAX] {
        let plan = Frontier::new(seed);
        for y in -16..=16 {
            for x in -16..=16 {
                let coord = RegionCoord::new(x, y);
                let kind = plan.kind(coord);
                let index = match kind {
                    RegionKind::Valley => 0,
                    RegionKind::City => 1,
                    RegionKind::Road => 2,
                    RegionKind::Wilderness => 3,
                    RegionKind::Special => 4,
                };
                kinds[index] = true;
                for (i, d) in SIDES.into_iter().enumerate() {
                    let other = coord.neighbor(d).unwrap();
                    assert_eq!(
                        plan.road(coord, d),
                        plan.road(other, SIDES[(i + 2) % 4]),
                        "seed {seed} {coord:?} {d:?}"
                    );
                }
                if x == 0 {
                    assert!(plan.road(coord, North) && plan.road(coord, South));
                }
                if y == 0 {
                    assert!(plan.road(coord, East) && plan.road(coord, West));
                }
            }
        }
    }
    assert_eq!(kinds, [true; 5]);
}

/// Compare every square to the legacy map and exercise the real walking
/// planner from the shelter to each automatically selected valley exit.
#[test]
fn valley_exits_preserve_the_entire_original_map() {
    let (data, _) = checkout();
    let plan = Frontier::new(42);
    let region = region(&plan, ORIGIN);
    let original = Overmap::new(42);
    let old = original.generate(data).unwrap();
    let map = &region.generated.map;
    assert_eq!(region.kind, RegionKind::Valley);
    assert_eq!(region.map_id, "valley");
    assert_eq!((map.width(), map.height()), (120, 120));
    assert!(region.modified.is_empty() && region.generated.spawns.is_empty());
    for y in 0..120 {
        for x in 0..120 {
            assert_eq!(tile(map, p(x, y)), tile(&old, p(x, y)));
        }
    }
    let home = original.landmark(crt_core::overmap::Site::Shelter).unwrap();
    for (dir, at) in SIDES
        .into_iter()
        .zip([p(60, 0), p(119, 58), p(60, 119), p(0, 63)])
    {
        assert_eq!(plan.exit(ORIGIN, map, dir), Some(at));
        assert!(map.route(home, at, Distance::Circular).is_some());
    }
    assert_eq!(plan.exit(RegionCoord::new(1, 0), map, West), None);
}

/// The same map must survive unrelated visits without changing its seed,
/// loot, original cell contents, or the exact list of road edits.
#[test]
fn road_edits_preserve_the_source_and_visit_order() {
    let (data, maps) = checkout();
    let plan = Frontier::new(42);
    let coord = RegionCoord::new(1, 0);
    let first = region(&plan, coord);
    assert_eq!(first.map_id, "cs_public_art_piece");
    assert_eq!(first.seed, 7198941824018843477);
    assert_eq!(first.modified.len(), 54);
    let other = region(&plan, RegionCoord::new(2, 0));
    assert_eq!(other.map_id, "4way_road");
    let a = plan.exit(coord, &first.generated.map, East).unwrap();
    let b = plan.entry(other.coord, &other.generated.map, East).unwrap();
    assert_eq!((a, b), (p(23, 11), p(0, 11)));
    let second = region(&plan, coord);
    assert_eq!(first.map_id, second.map_id);
    assert_eq!(first.modified, second.modified);
    assert_eq!(first.generated.spawns, second.generated.spawns);
    let source = maps
        .build_populated(data, &first.map_id, first.seed)
        .unwrap();
    assert_eq!(source.spawns, first.generated.spawns);
    let mut changes = Vec::new();
    for y in 0..SECTOR_SIZE {
        for x in 0..SECTOR_SIZE {
            let at = p(x, y);
            let new = tile(&first.generated.map, at);
            assert_eq!(new, tile(&second.generated.map, at));
            if new != tile(&source.map, at) {
                assert_eq!(new, ("t_pavement", None));
                let old = source.map.at(at).unwrap();
                assert!(old.furniture.is_none() && old.move_cost().is_some());
                changes.push(at);
            }
        }
    }
    assert_eq!(first.modified, changes);
}

/// Arrival direction cannot reserve a tile before a pack draws its members.
/// Compare all monster state and rolled drops, then try a blocked arrival.
#[test]
fn entry_changes_only_the_player_position() {
    let plan = Frontier::new(42);
    let coord = RegionCoord::new(-1, 1);
    let region = region(&plan, coord);
    assert_eq!(region.map_id, "park");
    let sample = |d| {
        let arrival = plan.entry(coord, &region.generated.map, d).unwrap();
        World::from_frontier(copy_generated(&region.generated), region.seed, arrival).unwrap()
    };
    let north = sample(North);
    let east = sample(East);
    assert_ne!(north.player(), east.player());
    assert_eq!(north.monsters().len(), 9);
    assert_eq!(north.monsters(), east.monsters());
    assert_eq!(north.unplaced_monsters(), 0);
    let auto = World::from_sector(copy_generated(&region.generated), region.seed).unwrap();
    assert_eq!(auto.monsters(), north.monsters());
    let blocked = north.monsters()[0].position;
    assert!(World::from_frontier(region.generated, region.seed, blocked).is_err());
}

/// Leave a quiet town through a different side. Re-enter it at another
/// edge and make sure a failed jump cannot consume the parked state.
#[test]
fn quiet_town_and_revisit_use_the_requested_gate() {
    let plan = Frontier::new(42);
    let coord = RegionCoord::new(1, 0);
    let id = coord.zone_id();
    let valley = region(&plan, ORIGIN);
    let departure = plan.exit(ORIGIN, &valley.generated.map, East).unwrap();
    let mut world = World::new(valley.generated.map, departure).unwrap();
    let town = region(&plan, coord);
    assert!(World::from_encounter(copy_generated(&town.generated), town.seed).is_err());
    let auto = World::from_sector(copy_generated(&town.generated), town.seed).unwrap();
    assert!(auto.monsters().is_empty());
    let at = plan.entry(coord, &town.generated.map, East).unwrap();
    let dest = World::from_frontier(town.generated, town.seed, at).unwrap();
    assert!(dest.monsters().is_empty());
    let items = dest.instances().count();
    assert_eq!(auto.instances().count(), items);
    assert!(items > 0);
    world.enter_zone_at(&id, Some(dest), at).unwrap();
    assert_eq!(world.player(), at);
    assert_eq!(world.instances().count(), items);
    assert_eq!(world.zone_map("valley").unwrap().width(), 120);
    world.enter_zone_at("valley", None, departure).unwrap();
    assert_eq!(world.player(), departure);
    assert!(world.enter_zone_at(&id, None, p(24, 0)).is_err());
    assert_eq!(world.active_zone(), "valley");
    assert_eq!(world.player(), departure);
    let gate = plan
        .entry(coord, world.zone_map(&id).unwrap(), South)
        .unwrap();
    assert_ne!(gate, at);
    world.enter_zone_at(&id, None, gate).unwrap();
    assert_eq!(world.player(), gate);
    assert_eq!(world.instances().count(), items);
    assert_eq!(world.elapsed_moves(), 0);
}

/// Generate complete districts at eight seeds. Prove the playable entrance
/// on every side, reciprocal street markings, and transverse coordinates of
/// all matching 24×24 boundaries. Pin final data counts separately.
#[test]
#[ignore = "extended generation and boundary sweep"]
fn frontier_region_sweep() {
    let mut ids = BTreeSet::new();
    let mut stats = [0usize; 6];
    for seed in [42, 0, 1, 7, 1999, 3006, 81991, u64::MAX] {
        let plan = Frontier::new(seed);
        let mut seen = BTreeMap::<RegionCoord, [Point; 4]>::new();
        for y in -6..=6 {
            for x in -6..=6 {
                let coord = RegionCoord::new(x, y);
                let region = region(&plan, coord);
                let map = &region.generated.map;
                let gates = SIDES.map(|d| plan.exit(coord, map, d).unwrap());
                if coord != ORIGIN {
                    ids.insert(region.map_id.clone());
                    for &gate in &gates {
                        let w = World::from_frontier(
                            copy_generated(&region.generated),
                            region.seed,
                            gate,
                        )
                        .unwrap();
                        assert!(w.items_at(gate).is_empty());
                        assert!(w.monsters().iter().all(|actor| actor.position != gate));
                        assert!(map.route(gates[0], gate, Distance::Circular).is_some());
                    }
                }
                for (i, d) in SIDES.into_iter().enumerate() {
                    let next = coord.neighbor(d).unwrap();
                    assert_eq!(region.road(d), plan.road(next, SIDES[(i + 2) % 4]));
                    if coord != ORIGIN && region.road(d) {
                        assert_eq!(tile(map, gates[i]).0, "t_pavement");
                    }
                    if coord != ORIGIN && next != ORIGIN {
                        if let Some(pair) = seen.get(&next) {
                            let other = pair[(i + 2) % 4];
                            match d {
                                North | South => assert_eq!(gates[i].x, other.x),
                                East | West => assert_eq!(gates[i].y, other.y),
                                _ => unreachable!(),
                            }
                        }
                    }
                }
                seen.insert(coord, gates);
                let mut monsters = 0;
                for spawn in &region.generated.spawns {
                    if spawn.kind == crt_core::SpawnKind::Monster {
                        monsters += spawn.count as usize;
                    } else {
                        stats[0] += spawn.count as usize;
                    }
                }
                stats[1] += monsters;
                stats[2] += region.modified.len();
                stats[3] += usize::from(!region.modified.is_empty());
                stats[4] += usize::from(SIDES.into_iter().any(|d| region.road(d)));
                stats[5] += usize::from(monsters > 0);
            }
        }
        assert_eq!(seen.len(), 169);
    }
    assert_eq!(ids.len(), 46);
    assert_eq!(stats, [34_242, 6456, 13_838, 409, 426, 362]);
}

/// Sweep the original valley seeds independently of BN site selection.
/// An edge may be a riverbank or forest, so require a reachable dry square
/// on every side without changing any underlying mission terrain.
#[test]
#[ignore = "extended check of valley boundary routes at 1024 seeds"]
fn frontier_valley_exit_sweep() {
    let (catalog, _) = checkout();
    for seed in 0..1024 {
        let map = Overmap::new(seed).generate(catalog).unwrap();
        let plan = Frontier::new(seed);
        for direction in SIDES {
            let at = plan
                .exit(ORIGIN, &map, direction)
                .unwrap_or_else(|| panic!("no {direction:?} exit at seed {seed}"));
            let cell = map.at(at).unwrap();
            assert!(cell.move_cost().is_some());
            assert!(!cell.terrain.flags.contains("SWIMMABLE"));
            assert!(at
                .neighbor(direction)
                .and_then(|next| map.at(next))
                .is_none());
        }
    }
}

/// Walk from the valley through a quiet clinic to a populated park. Restore
/// the two BN originals from their coordinates via different entry gates and
/// confirm that the parked drop, live monster clock, and roads still agree.
#[test]
fn frontier_snapshot_recreates_sites_by_coordinate() {
    use crt_core::{Action, Outcome, WorldSnapshot};
    let (data, maps) = checkout();
    let plan = Frontier::new(42);
    let fresh = || {
        let valley = Overmap::new(42).generate(data).unwrap();
        let exit = plan.exit(ORIGIN, &valley, West).unwrap();
        let mut world = World::new(valley, exit).unwrap();
        world
            .give_starting_item(data.item_kind("rock").unwrap())
            .unwrap();
        world
    };
    let original = |plan: &Frontier, coord, direction| -> anyhow::Result<_> {
        let site = plan.generate(data, maps, coord)?;
        let gate = plan.entry(coord, &site.generated.map, direction).unwrap();
        World::from_frontier(site.generated, site.seed, gate)
    };
    let bytes = |world: &World| serde_json::to_vec(&world.snapshot().unwrap()).unwrap();
    let clinic = RegionCoord::new(-1, 0);
    let park = RegionCoord::new(-1, 1);
    let mut live = fresh();
    let office = original(&plan, clinic, West).unwrap();
    let drop_at = office.player();
    live.enter_zone_at(&clinic.zone_id(), Some(office), drop_at)
        .unwrap();
    assert!(matches!(
        live.apply(Action::Drop {
            id: 1,
            count: 1,
            position: drop_at
        }),
        Outcome::Dropped(_)
    ));
    let exit = plan.exit(clinic, live.map(), South).unwrap();
    let route = live
        .map()
        .route(live.player(), exit, Distance::Circular)
        .unwrap();
    for dir in route.steps {
        live.apply(Action::Step(dir));
    }
    assert_eq!(live.player(), exit);
    let next = original(&plan, park, South).unwrap();
    let at = next.player();
    live.enter_zone_at(&park.zone_id(), Some(next), at).unwrap();
    assert_eq!(live.monsters().len(), 9);
    live.apply(Action::Wait);
    let save: WorldSnapshot = serde_json::from_slice(&bytes(&live)).unwrap();
    let mut loaded = fresh();
    let initial = bytes(&loaded);
    let load = |world: &mut World<'static>, plan: &Frontier| {
        world.restore_snapshot(&save, |id| {
            let coord = RegionCoord::from_zone_id(id).unwrap();
            original(plan, coord, North)
        })
    };
    assert!(load(&mut loaded, &Frontier::new(43)).is_err());
    assert_eq!(bytes(&loaded), initial);
    load(&mut loaded, &plan).unwrap();
    assert_eq!(bytes(&live), bytes(&loaded));
    for world in [&mut live, &mut loaded] {
        world.apply(Action::Wait);
        let office = world.zone_map(&clinic.zone_id()).unwrap();
        let arrival = plan.entry(clinic, office, North).unwrap();
        assert_eq!(arrival, exit);
        world
            .enter_zone_at(&clinic.zone_id(), None, arrival)
            .unwrap();
        assert_eq!(world.instance(1).unwrap().position, Some(drop_at));
        assert_eq!(tile(world.map(), arrival).0, "t_pavement");
    }
    assert_eq!(bytes(&live), bytes(&loaded));
}

/// Current-wave frontier generation populates outer wilderness and city sites
/// with real BN wildlife and zombies and preserves safe non-gate vehicle
/// annotations on road-connected tiles, while `0.209.0` stays identical to
/// legacy generation.
#[test]
fn current_wave_frontier_populates_outer_wildlife_city_spawns_and_safe_vehicles() {
    use crt_core::{annotations::Note, SpawnKind, Wave};
    static FULL: OnceLock<(Catalog, MapLibrary)> = OnceLock::new();
    let (data, maps) = FULL.get_or_init(|| {
        Catalog::load_with_start_maps(
            &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json"),
        )
        .unwrap()
    });
    let gen = |plan: &Frontier, coord: RegionCoord| {
        plan.generate(data, maps, coord)
            .unwrap_or_else(|e| panic!("{coord:?}: {e:#}"))
    };
    let legacy = Frontier::new(2026);
    let old = Frontier::new(2026).with_wave(Wave::of_release("0.209.0"));
    let pre_flag = Frontier::new(2026).with_wave(Some(Wave::CURRENT));
    let current = Frontier::new(2026)
        .with_wave(Some(Wave::CURRENT))
        .with_frontier_spawns(true);

    let mut wildlife_regions = 0usize;
    let mut city_regions = 0usize;
    let mut vehicle_regions = 0usize;
    for y in -2..=2 {
        for x in 15..=20 {
            let coord = RegionCoord::new(x, y);
            let base = gen(&legacy, coord);
            let prev = gen(&old, coord);
            assert_eq!(prev.map_id, base.map_id);
            assert_eq!(prev.seed, base.seed);
            assert_eq!(prev.generated.spawns, base.generated.spawns);

            let site = gen(&current, coord);
            let pre_site = gen(&pre_flag, coord);
            assert_eq!(pre_site.map_id, site.map_id);
            assert_eq!(pre_site.seed, site.seed);
            if !pre_site.modified.is_empty() {
                assert!(
                    pre_site
                        .generated
                        .map
                        .annotations()
                        .all(|a| !matches!(a.note, Note::Vehicle(_))),
                    "pre-flag 0.210.0 frontier must keep legacy road-connected stripping"
                );
            }
            let gates: Vec<Point> = SIDES
                .into_iter()
                .filter_map(|d| current.exit(coord, &site.generated.map, d))
                .collect();
            if gates.is_empty() {
                continue;
            }
            let monsters: Vec<&str> = site
                .generated
                .spawns
                .iter()
                .filter(|s| s.kind == SpawnKind::Monster)
                .map(|s| s.id.as_str())
                .collect();
            let world =
                World::from_frontier(copy_generated(&site.generated), site.seed, gates[0]).unwrap();
            assert_eq!(world.unplaced_monsters(), 0, "{coord:?}");
            for &gate in &gates {
                assert!(
                    world.monsters().iter().all(|m| m.position != gate),
                    "spawn blocked gate at {coord:?}"
                );
            }
            if site.kind == RegionKind::Wilderness
                && monsters.iter().any(|id| !id.starts_with("mon_zombie"))
            {
                wildlife_regions += 1;
            }
            if site.kind == RegionKind::City && !monsters.is_empty() {
                city_regions += 1;
            }
            if !site.modified.is_empty() {
                let vehicles: Vec<Point> = site
                    .generated
                    .map
                    .annotations()
                    .filter_map(|a| matches!(a.note, Note::Vehicle(_)).then_some(a.position))
                    .collect();
                for at in &vehicles {
                    assert!(!site.modified.contains(at), "{coord:?} vehicle on roadbed");
                    assert!(
                        gates
                            .iter()
                            .all(|g| at.x.abs_diff(g.x).max(at.y.abs_diff(g.y)) > 4),
                        "{coord:?} vehicle too close to gate"
                    );
                }
                if !vehicles.is_empty() {
                    vehicle_regions += 1;
                }
            }
        }
    }
    assert!(
        wildlife_regions > 0,
        "expected outer wilderness wildlife spawns"
    );
    assert!(city_regions > 0, "expected outer city monster spawns");
    // Also check a road-connected Rest_Area / parking tile carries safe vehicle notes.
    let mut found_road_vehicles = vehicle_regions > 0;
    if !found_road_vehicles {
        for seed in [42, 2026] {
            let cur = Frontier::new(seed)
                .with_wave(Some(Wave::CURRENT))
                .with_frontier_spawns(true);
            for y in -4..=4 {
                for x in -4..=4 {
                    if x == 0 && y == 0 {
                        continue;
                    }
                    let coord = RegionCoord::new(x, y);
                    let site = gen(&cur, coord);
                    if !site.modified.is_empty()
                        && site
                            .generated
                            .map
                            .annotations()
                            .any(|a| matches!(a.note, Note::Vehicle(_)))
                    {
                        found_road_vehicles = true;
                        break;
                    }
                }
                if found_road_vehicles {
                    break;
                }
            }
        }
    }
    assert!(
        found_road_vehicles,
        "expected road-connected frontier vehicle notes preserved under W_MAPGEN_VEHICLES"
    );
}
