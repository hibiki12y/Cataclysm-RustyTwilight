//! The floors that `W_MAPGEN_LEVELS` plans below the frontier from the seed alone:
//! sewers (`z = -1`), subway (`z = -2`), and multi-floor caverns (`z = -1..-3`).

use std::collections::BTreeSet;
use std::path::Path;
use std::sync::OnceLock;

use crt_core::{
    overmap::{Frontier, LevelCoord, RegionCoord, Tunnel, Vertical},
    Catalog,
    Direction::{self, *},
    MapLibrary, Point, Wave, World,
};

const SIDES: [Direction; 4] = [North, East, South, West];
const SEEDS: [u64; 6] = [1, 7, 42, 212, 1000, 9999];

fn checkout() -> &'static (Catalog, MapLibrary) {
    static DATA: OnceLock<(Catalog, MapLibrary)> = OnceLock::new();
    DATA.get_or_init(|| {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
        Catalog::load_with_start_maps(&root).unwrap()
    })
}

fn plan(seed: u64) -> Frontier {
    Frontier::new(seed).with_wave(Some(Wave::CURRENT))
}

fn below(region: RegionCoord, z: i8) -> LevelCoord {
    LevelCoord { region, z }
}

/// All planned floors at `z` within two cities of the valley.
fn floors(plan: &Frontier, z: i8) -> Vec<(RegionCoord, Tunnel)> {
    (-9..=9)
        .flat_map(|y| (-9..=9).map(move |x| RegionCoord::new(x, y)))
        .filter_map(|r| Some((r, plan.tunnel(below(r, z))?)))
        .collect()
}

fn count_terrain(world: &World<'_>, predicate: impl Fn(crt_core::Cell<'_>) -> bool) -> Vec<Point> {
    let map = world.map();
    (0..map.height())
        .flat_map(|y| (0..map.width()).map(move |x| Point { x, y }))
        .filter(|&p| map.at(p).is_some_and(&predicate))
        .collect()
}

fn covers(world: &World<'_>) -> Vec<Point> {
    count_terrain(world, |c| c.terrain.id == "t_manhole_cover")
}

fn slopes_down(world: &World<'_>) -> Vec<Point> {
    count_terrain(world, |c| c.terrain.id == "t_slope_down")
}

fn map_reach(world: &World<'_>, from: Point) -> Vec<Point> {
    let map = world.map();
    let mut seen = vec![from];
    let mut pending = vec![from];
    while let Some(at) = pending.pop() {
        for next in Direction::ALL.into_iter().filter_map(|d| at.neighbor(d)) {
            if map.standing_cost(next).is_some() && !seen.contains(&next) {
                seen.push(next);
                pending.push(next);
            }
        }
    }
    seen
}

/// Check that every floor in `all` has mutual passages and is reachable from
/// the floor's portal predicate.
fn assert_connected(
    plan: &Frontier,
    z: i8,
    all: &[(RegionCoord, Tunnel)],
    is_portal: impl Fn(Tunnel) -> bool,
) {
    let mut reached = BTreeSet::new();
    let mut pending: Vec<_> = all
        .iter()
        .filter(|(_, t)| is_portal(*t))
        .map(|&(r, _)| r)
        .collect();
    while let Some(at) = pending.pop() {
        if !reached.insert(at) {
            continue;
        }
        let tunnel = plan.tunnel(below(at, z)).unwrap();
        for (direction, open) in SIDES.into_iter().zip(tunnel.sides()) {
            if !open {
                continue;
            }
            let next = at.neighbor(direction).unwrap();
            let back = plan.tunnel(below(next, z)).expect("open on both sides");
            let turned = SIDES.iter().position(|&d| d == direction).unwrap() + 2;
            assert!(back.sides()[turned % 4], "z={z} {at:?} {direction:?}");
            pending.push(next);
        }
    }
    assert_eq!(reached.len(), all.len(), "z={z}");
}

/// What: the sewers and subway networks of each seed. Why: every floor must be reachable from
/// a surface manhole (via `z = -1` station stairs for subway), passages must match across
/// boundaries, and each seed must produce distinct layouts. How: walk both graphs from their
/// portals, verify station alignment between `z = -1` and `z = -2`, and compare six seeds.
#[test]
fn every_sewer_section_is_joined_to_a_manhole() {
    let mut sewer_layouts = BTreeSet::new();
    let mut subway_layouts = BTreeSet::new();
    for seed in SEEDS {
        let plan = plan(seed);
        let sewers: Vec<_> = floors(&plan, -1)
            .into_iter()
            .filter(|(_, t)| matches!(t, Tunnel::Sewer { .. }))
            .collect();
        assert!(sewers.len() >= 8, "seed {seed}: {}", sewers.len());
        assert_connected(&plan, -1, &sewers, |t| {
            matches!(t, Tunnel::Sewer { manhole: true, .. })
        });
        let subways: Vec<_> = floors(&plan, -2)
            .into_iter()
            .filter(|(_, t)| matches!(t, Tunnel::Subway { .. }))
            .collect();
        assert!(subways.len() >= 2, "seed {seed}: {}", subways.len());
        assert_connected(&plan, -2, &subways, |t| {
            matches!(t, Tunnel::Subway { stairs: true, .. })
        });
        for &(region, tunnel) in &subways {
            let Tunnel::Subway { stairs, .. } = tunnel else {
                panic!("expected subway at {region:?}");
            };
            let above = plan.tunnel(below(region, -1)).expect("sewer above subway");
            assert_eq!(
                matches!(
                    above,
                    Tunnel::Sewer {
                        manhole: true,
                        station: true,
                        ..
                    }
                ),
                stairs,
                "seed {seed} {region:?}"
            );
        }
        assert_eq!(
            sewers,
            floors(&self::plan(seed), -1)
                .into_iter()
                .filter(|(_, t)| matches!(t, Tunnel::Sewer { .. }))
                .collect::<Vec<_>>()
        );
        sewer_layouts.insert(format!("{sewers:?}"));
        subway_layouts.insert(format!("{subways:?}"));
    }
    assert_eq!(sewer_layouts.len(), SEEDS.len());
    assert_eq!(subway_layouts.len(), SEEDS.len());
}

/// What: generated sewer (`z = -1`), subway (`z = -2`), and surface maps. Why: manholes,
/// station stairs, and subway tracks must be deterministic, walkable, monster-free on portals,
/// and connected across every open edge. How: generate all city underground floors and their
/// surfaces for two seeds, verifying portal counts, railroad terrain, and reachability.
#[test]
fn sewer_maps_have_ladders_under_manholes_and_open_passages() {
    let (data, maps) = checkout();
    let mut manholes = 0;
    let mut stations = 0;
    let mut subway_shapes = BTreeSet::new();
    for seed in [42, 212] {
        let plan = plan(seed);
        for (region, tunnel) in floors(&plan, -1) {
            let Tunnel::Sewer {
                manhole, station, ..
            } = tunnel
            else {
                continue;
            };
            let coord = below(region, -1);
            let floor = plan.generate_level(data, maps, coord).unwrap();
            let again = plan.generate_level(data, maps, coord).unwrap();
            assert_eq!(floor.map_id, tunnel.map_id());
            let map = floor.world.map();
            let points: Vec<_> = (0..24)
                .flat_map(|y| (0..24).map(move |x| Point { x, y }))
                .collect();
            for &p in &points {
                assert_eq!(
                    map.at(p).unwrap().terrain.id,
                    again.world.map().at(p).unwrap().terrain.id
                );
            }
            let ladders: Vec<_> = points
                .iter()
                .copied()
                .filter(|&p| map.at(p).is_some_and(|c| Vertical::Up.available(c)))
                .collect();
            let down_stairs: Vec<_> = points
                .iter()
                .copied()
                .filter(|&p| map.at(p).is_some_and(|c| Vertical::Down.available(c)))
                .collect();
            assert_eq!(ladders.len(), usize::from(manhole), "{seed} {region:?}");
            assert_eq!(down_stairs.len(), usize::from(station), "{seed} {region:?}");
            let gates: Vec<_> = SIDES
                .into_iter()
                .filter_map(|d| plan.tunnel_gate(coord, d))
                .collect();
            assert_eq!(
                gates.len(),
                tunnel.sides().into_iter().filter(|&s| s).count()
            );
            let connected = map_reach(&floor.world, gates[0]);
            for &p in gates.iter().chain(&ladders).chain(&down_stairs) {
                assert!(connected.contains(&p), "{seed} {region:?} {p:?}");
                assert!(floor.world.monsters().iter().all(|m| m.position != p));
            }
            let surface = plan.generate(data, maps, region).unwrap();
            let surface_id = surface.map_id;
            let surface = World::from_sector(surface.generated, seed).unwrap();
            assert_eq!(covers(&surface).len(), usize::from(manhole));
            assert_eq!(maps.level_id(&surface_id, -1), None);
            manholes += usize::from(manhole);
            stations += usize::from(station);
        }
        for (region, tunnel) in floors(&plan, -2) {
            let Tunnel::Subway { sides, stairs } = tunnel else {
                continue;
            };
            subway_shapes.insert(sides.into_iter().filter(|&s| s).count());
            let coord = below(region, -2);
            let floor = plan.generate_level(data, maps, coord).unwrap();
            let again = plan.generate_level(data, maps, coord).unwrap();
            assert_eq!(floor.map_id, tunnel.map_id());
            let map = floor.world.map();
            let points: Vec<_> = (0..24)
                .flat_map(|y| (0..24).map(move |x| Point { x, y }))
                .collect();
            for &p in &points {
                assert_eq!(
                    map.at(p).unwrap().terrain.id,
                    again.world.map().at(p).unwrap().terrain.id
                );
            }
            assert!(
                !count_terrain(&floor.world, |c| c.terrain.id.starts_with("t_railroad_"))
                    .is_empty(),
                "subway {seed} {region:?} missing tracks"
            );
            let up_stairs: Vec<_> = points
                .iter()
                .copied()
                .filter(|&p| map.at(p).is_some_and(|c| Vertical::Up.available(c)))
                .collect();
            assert_eq!(up_stairs.len(), usize::from(stairs), "{seed} {region:?}");
            let gates: Vec<_> = SIDES
                .into_iter()
                .filter_map(|d| plan.tunnel_gate(coord, d))
                .collect();
            assert_eq!(gates.len(), sides.into_iter().filter(|&s| s).count());
            let connected = map_reach(&floor.world, gates[0]);
            for &p in gates.iter().chain(&up_stairs) {
                assert!(connected.contains(&p), "subway {seed} {region:?} {p:?}");
                assert!(floor.world.monsters().iter().all(|m| m.position != p));
            }
        }
    }
    assert!(manholes > 4);
    assert!(stations >= 2);
    assert!(subway_shapes.len() >= 2, "shapes: {subway_shapes:?}");
}

/// What: multi-floor caverns beneath wilderness regions. Why: caverns must span 2 or 3 floors
/// with connected rock slopes, distinct per-seed layouts, mutual side edges, and walkable
/// passages. How: inspect six seeds for layout variety and depth-3 presence, then generate
/// all cavern levels (and surface entrances) for seeds 42 and 212.
#[test]
fn caverns_span_multiple_floors_with_connected_slopes() {
    let (data, maps) = checkout();
    let mut layouts = BTreeSet::new();
    let mut saw_depth_three = false;
    for seed in SEEDS {
        let plan = plan(seed);
        let top: Vec<_> = floors(&plan, -1)
            .into_iter()
            .filter(|(_, t)| matches!(t, Tunnel::Cavern { .. }))
            .collect();
        let deep: Vec<_> = floors(&plan, -3)
            .into_iter()
            .filter(|(_, t)| matches!(t, Tunnel::Cavern { .. }))
            .collect();
        assert!(!top.is_empty(), "seed {seed}");
        if !deep.is_empty() {
            saw_depth_three = true;
        }
        layouts.insert(format!("{top:?}"));
    }
    assert_eq!(layouts.len(), SEEDS.len());
    assert!(saw_depth_three, "expected at least one 3-floor cavern");

    for seed in [42, 212] {
        let plan = plan(seed);
        for z in [-1, -2, -3] {
            let level: Vec<_> = floors(&plan, z)
                .into_iter()
                .filter(|(_, t)| matches!(t, Tunnel::Cavern { .. }))
                .collect();
            for &(region, tunnel) in &level {
                let Tunnel::Cavern { sides, up, down } = tunnel else {
                    continue;
                };
                for (direction, open) in SIDES.into_iter().zip(sides) {
                    if !open {
                        continue;
                    }
                    let next = region.neighbor(direction).unwrap();
                    let back = plan.tunnel(below(next, z)).expect("matching cavern edge");
                    let turned = SIDES.iter().position(|&d| d == direction).unwrap() + 2;
                    assert!(back.sides()[turned % 4]);
                }
                let coord = below(region, z);
                let floor = plan.generate_level(data, maps, coord).unwrap();
                let again = plan.generate_level(data, maps, coord).unwrap();
                assert_eq!(floor.map_id, tunnel.map_id());
                let map = floor.world.map();
                let points: Vec<_> = (0..24)
                    .flat_map(|y| (0..24).map(move |x| Point { x, y }))
                    .collect();
                for &p in &points {
                    assert_eq!(
                        map.at(p).unwrap().terrain.id,
                        again.world.map().at(p).unwrap().terrain.id
                    );
                }
                let ups = count_terrain(&floor.world, |c| Vertical::Up.available(c));
                let downs = count_terrain(&floor.world, |c| Vertical::Down.available(c));
                assert_eq!(ups.len(), usize::from(up), "cavern {seed} {coord:?}");
                assert_eq!(downs.len(), usize::from(down), "cavern {seed} {coord:?}");
                let gates: Vec<_> = SIDES
                    .into_iter()
                    .filter_map(|d| plan.tunnel_gate(coord, d))
                    .collect();
                assert_eq!(gates.len(), sides.into_iter().filter(|&s| s).count());
                let origin = ups[0];
                let connected = map_reach(&floor.world, origin);
                for &p in gates.iter().chain(&ups).chain(&downs) {
                    assert!(connected.contains(&p), "cavern {seed} {coord:?} {p:?}");
                    assert!(floor.world.monsters().iter().all(|m| m.position != p));
                }
                if down {
                    assert!(
                        matches!(
                            plan.tunnel(below(region, z - 1)),
                            Some(Tunnel::Cavern { up: true, .. })
                        ),
                        "missing lower cavern floor beneath {seed} {coord:?}"
                    );
                }
                if z == -1 {
                    let surface = plan.generate(data, maps, region).unwrap();
                    let surface_id = surface.map_id;
                    let surface = World::from_sector(surface.generated, seed).unwrap();
                    assert_eq!(maps.level_id(&surface_id, -1), None);
                    assert_eq!(slopes_down(&surface).len(), 1, "cavern {seed} {region:?}");
                }
            }
        }
    }
}

/// The maps and candidates of a region: what a game of these rules finds there.
fn digest(wave: Option<Wave>) -> u64 {
    let (data, maps) = checkout();
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    let mut add = |text: &str| {
        for byte in text.bytes() {
            hash = (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
        }
    };
    for seed in [42, 212] {
        let plan = Frontier::new(seed).with_wave(wave);
        for y in -3..=3 {
            for x in -3..=3 {
                let region = plan.generate(data, maps, RegionCoord::new(x, y)).unwrap();
                add(&region.map_id);
                let map = &region.generated.map;
                for y in 0..map.height() {
                    for x in 0..map.width() {
                        let cell = map.at(Point { x, y }).unwrap();
                        add(&cell.terrain.id);
                        add(cell.furniture.map_or("", |f| f.id.as_str()));
                    }
                }
                for spawn in &region.generated.spawns {
                    add(&format!("{}{:?}{}", spawn.id, spawn.position, spawn.count));
                }
            }
        }
    }
    hash
}

/// What: games of earlier rules. Why: their maps are not saved whole, so a restore must draw
/// them again. How: they plan no tunnel on any underground floor, and the digests of 49
/// regions of two seeds are those that the build before this package gave.
#[test]
fn earlier_rules_keep_their_maps() {
    let earlier = Wave::of_release("0.209.0").unwrap();
    for wave in [None, Some(earlier)] {
        let plan = Frontier::new(42).with_wave(wave);
        for z in [-1, -2, -3] {
            assert!(floors(&plan, z).is_empty(), "z={z}");
        }
    }
    assert_eq!(digest(None), 0xb870_b6dc_5466_53a1);
    assert_eq!(digest(Some(earlier)), 0xb870_b6dc_5466_53a1);
}
