//! The floors that `W_MAPGEN_LEVELS` plans below the frontier from the seed alone.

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

/// All planned floors within two cities of the valley.
fn floors(plan: &Frontier, z: i8) -> Vec<(RegionCoord, Tunnel)> {
    (-9..=9)
        .flat_map(|y| (-9..=9).map(move |x| RegionCoord::new(x, y)))
        .filter_map(|r| Some((r, plan.tunnel(below(r, z))?)))
        .collect()
}

fn covers(world: &World<'_>) -> Vec<Point> {
    let map = world.map();
    (0..map.height())
        .flat_map(|y| (0..map.width()).map(move |x| Point { x, y }))
        .filter(|&p| map.at(p).is_some_and(|c| c.terrain.id == "t_manhole_cover"))
        .collect()
}

/// What: the sewers of a seed. Why: each floor must be reachable from a manhole, a passage
/// must continue into its neighbor, and the seed must choose the layout. How: walk the plan
/// from every manhole, then compare the plans of several seeds and two equal seeds.
#[test]
fn every_sewer_section_is_joined_to_a_manhole() {
    let mut layouts = BTreeSet::new();
    for seed in SEEDS {
        let plan = plan(seed);
        let all = floors(&plan, -1);
        assert!(all.len() >= 8, "seed {seed}: {}", all.len());
        let mut reached = BTreeSet::new();
        let mut pending: Vec<_> = all
            .iter()
            .filter(|(_, t)| matches!(t, Tunnel::Sewer { manhole: true, .. }))
            .map(|&(r, _)| r)
            .collect();
        while let Some(at) = pending.pop() {
            if !reached.insert(at) {
                continue;
            }
            let tunnel = plan.tunnel(below(at, -1)).unwrap();
            for (direction, open) in SIDES.into_iter().zip(tunnel.sides()) {
                if !open {
                    continue;
                }
                let next = at.neighbor(direction).unwrap();
                let back = plan.tunnel(below(next, -1)).expect("open on both sides");
                let turned = SIDES.iter().position(|&d| d == direction).unwrap() + 2;
                assert!(back.sides()[turned % 4], "{at:?} {direction:?}");
                pending.push(next);
            }
        }
        assert_eq!(reached.len(), all.len(), "seed {seed}");
        assert_eq!(all, floors(&self::plan(seed), -1));
        layouts.insert(format!("{all:?}"));
    }
    assert_eq!(layouts.len(), SEEDS.len());
}

/// What: the maps of the sewers and of the regions above them. Why: a manhole needs a cover
/// above and a ladder below, and each passage must be walkable from its edge to the ladder.
/// How: generate every floor and its surface for two seeds.
#[test]
fn sewer_maps_have_ladders_under_manholes_and_open_passages() {
    let (data, maps) = checkout();
    let mut manholes = 0;
    for seed in [42, 212] {
        let plan = plan(seed);
        for (region, tunnel) in floors(&plan, -1) {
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
            let Tunnel::Sewer { manhole, .. } = tunnel;
            assert_eq!(ladders.len(), usize::from(manhole), "{seed} {region:?}");
            let gates: Vec<_> = SIDES
                .into_iter()
                .filter_map(|d| plan.tunnel_gate(coord, d))
                .collect();
            assert_eq!(
                gates.len(),
                tunnel.sides().into_iter().filter(|&s| s).count()
            );
            let connected = map_reach(&floor.world, gates[0]);
            for &p in gates.iter().chain(&ladders) {
                assert!(connected.contains(&p), "{seed} {region:?} {p:?}");
                assert!(floor.world.monsters().iter().all(|m| m.position != p));
            }
            let surface = plan.generate(data, maps, region).unwrap();
            let surface = World::from_sector(surface.generated, seed).unwrap();
            assert_eq!(covers(&surface).len(), usize::from(manhole));
            assert_eq!(
                maps.level_id(&plan.generate(data, maps, region).unwrap().map_id, -1),
                None
            );
            manholes += usize::from(manhole);
        }
    }
    assert!(manholes > 4);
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
/// them again. How: they plan no tunnel, and the digests of 49 regions of two seeds are those
/// that the build before this package gave.
#[test]
fn earlier_rules_keep_their_maps() {
    let earlier = Wave::of_release("0.209.0").unwrap();
    for wave in [None, Some(earlier)] {
        let plan = Frontier::new(42).with_wave(wave);
        assert!(floors(&plan, -1).is_empty());
    }
    assert_eq!(digest(None), 0xb870_b6dc_5466_53a1);
    assert_eq!(digest(Some(earlier)), 0xb870_b6dc_5466_53a1);
}
