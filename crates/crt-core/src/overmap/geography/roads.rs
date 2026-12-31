//! Ground connections on the overmap. Route first and paint only complete
//! paths, so a failed connection never leaves a half-built bridge or road.

use super::{
    add, index, inside, landscape,
    rng::{rng_seed, Rng},
    sites::Sites,
    Grid, Land, LandscapeRules, Pos, DIRS, SIZE,
};
use std::{cmp::Reverse, collections::BinaryHeap};

pub(super) fn interior(p: Pos) -> bool {
    p.into_iter().all(|n| (1..SIZE - 1).contains(&n))
}

fn distance(a: Pos, b: Pos) -> i32 {
    let [x, y] = [a[0] - b[0], a[1] - b[1]];
    f64::from(x * x + y * y).sqrt() as i32
}

#[derive(Clone, Copy, PartialEq)]
enum Route {
    Highway,
    Trail,
}

impl Route {
    /// Base costs and matching terrain sets in overmap_connections.json.
    /// The local_road "water" location contains rivers, but excludes lakes.
    fn cost(self, land: Land) -> Option<i32> {
        use Land::*;
        match (self, land) {
            (Self::Highway, Field | Road | Bridge) => Some(0),
            (Self::Highway, Forest | Thick) => Some(20),
            (Self::Highway, Trail) => Some(25),
            (Self::Highway, River) => Some(120),
            (Self::Trail, Trail | Thick) => Some(0),
            (Self::Trail, Forest) => Some(100),
            (_, Swamp) => Some(40),
            _ => None,
        }
    }

    fn existing(self, land: Land) -> bool {
        match self {
            Self::Highway => land.road(),
            Self::Trail => land == Land::Trail,
        }
    }
}

/// Crossing a channel is a single straight move between its banks. Reject
/// turns, intersections and adjacent parallel bridges over the same channel.
fn across(grid: &Grid, mut p: Pos, d: Pos, blocked: &[Pos]) -> Option<Pos> {
    let sides = [[d[1], d[0]], [-d[1], -d[0]]];
    while matches!(grid.get(p), Land::River | Land::Bridge) {
        if !interior(p) || blocked.contains(&p) || sides.iter().any(|&s| grid.get(add(p, s)).road())
        {
            return None;
        }
        p = add(p, d);
    }
    Some(p)
}

/// A bridge tile is connected only along its axis. A new road running along
/// the bank must leave the other two sides of that tile alone.
fn beside_bridge(grid: &Grid, p: Pos) -> bool {
    DIRS.into_iter().any(|d| {
        let q = add(p, d);
        grid.get(q) == Land::Bridge && grid.get(add(q, [d[1], d[0]])).road()
    })
}

/// A driveway has to meet a dry bank. The outer row is reserved for
/// shared exits, and no driveway can join the side of a bridge.
pub(super) fn road_end(grid: &Grid, p: Pos) -> bool {
    let land = grid.get(p);
    land == Land::Road
        || (interior(p) && !land.water() && land != Land::Building && !beside_bridge(grid, p))
}

/// Greedy search as in BN: local terrain cost plus distance to the target.
/// Existing links have a fivefold advantage. A crossing competes with dry
/// approaches to its far bank until the cheapest arrival leaves the queue.
fn route(grid: &Grid, from: Pos, to: Pos, kind: Route, blocked: &[Pos]) -> Option<Vec<Pos>> {
    for p in [from, to] {
        let land = grid.get(p);
        if !inside(p) || matches!(land, Land::River | Land::Bridge) || kind.cost(land).is_none() {
            return None;
        }
        if kind == Route::Highway && !road_end(grid, p) {
            return None;
        }
    }
    if from == to {
        return Some(vec![from]);
    }
    let mut previous = vec![u16::MAX; grid.land.len()];
    let mut queue = BinaryHeap::new();
    let mut order = 0;
    queue.push(Reverse((0, order, from, from)));
    while let Some(Reverse((_, _, at, parent))) = queue.pop() {
        if previous[index(at)] != u16::MAX {
            continue;
        }
        previous[index(at)] = index(parent) as u16;
        if at == to {
            let mut path = vec![to];
            let mut p = to;
            while p != from {
                let prev = i32::from(previous[index(p)]);
                let parent = [prev % SIZE, prev / SIZE];
                let step = [(parent[0] - p[0]).signum(), (parent[1] - p[1]).signum()];
                while p != parent {
                    p = add(p, step);
                    path.push(p);
                }
            }
            return Some(path);
        }
        for d in DIRS {
            let mut p = add(at, d);
            let first = grid.get(p);
            let Some(cost) = kind.cost(first) else {
                continue;
            };
            let factor = if kind.existing(first) { 1 } else { 5 };
            let score = cost + factor * distance(p, to);
            if matches!(first, Land::Bridge | Land::River) {
                let Some(bank) = across(grid, p, d, blocked) else {
                    continue;
                };
                p = bank;
            }
            if !inside(p) || (!interior(p) && p != to) || previous[index(p)] != u16::MAX {
                continue;
            }
            let land = grid.get(p);
            if kind.cost(land).is_none()
                || (kind == Route::Highway && !land.road() && beside_bridge(grid, p))
            {
                continue;
            }
            order += 1;
            queue.push(Reverse((score, order, p, at)));
        }
    }
    None
}

pub(super) fn connect(grid: &mut Grid, from: Pos, to: Pos) -> bool {
    // A winding channel can make the new approach itself touch a bridge
    // from the side. Avoid that span and try again before painting anything.
    let mut blocked = Vec::new();
    let path = loop {
        let Some(path) = route(grid, from, to, Route::Highway, &blocked) else {
            return false;
        };
        let conflict = path.windows(3).find(|part| {
            let p = part[1];
            if grid.get(p) != Land::River {
                return false;
            }
            let [dx, dy] = [part[0][0] - p[0], part[0][1] - p[1]];
            path.contains(&add(p, [dy, dx])) || path.contains(&add(p, [-dy, -dx]))
        });
        match conflict {
            Some(part) => blocked.push(part[1]),
            None => break path,
        }
    };
    for p in path {
        let land = match grid.get(p) {
            Land::River | Land::Bridge => Land::Bridge,
            _ => Land::Road,
        };
        grid.set(p, land);
    }
    true
}

/// Keep room for a short approach even if a lake cuts this corner of the
/// overmap off from the nearest town.
fn approach(p: Pos, side: usize) -> impl DoubleEndedIterator<Item = Pos> {
    let [dx, dy] = DIRS[side];
    (1..=6).map(move |n| add(p, [-n * dx, -n * dy]))
}

/// Each side has a shared owner for its coordinate roll. An exit requested
/// by either map is inherited by both, independent of exploration order.
fn exit(seed: u64, om: Pos, side: usize, rules: &LandscapeRules) -> Option<Pos> {
    let other = add(om, DIRS[side]);
    let requested = |at: Pos, edge: usize| {
        let mut rng = Rng::new(rng_seed(seed, 0, "road_exits", [at[0], at[1], 0], 0));
        let mut sides = [0, 1, 2, 3];
        rng.shuffle(&mut sides);
        sides[..2].contains(&edge)
    };
    if !requested(om, side) && !requested(other, (side + 2) % 4) {
        return None;
    }
    let [x, y] = om.min(other);
    let axis = side % 2;
    let mut rng = Rng::new(rng_seed(seed, 0, "road_border", [x, y, axis as i32], 0));
    let mut options: Vec<_> = (10..SIZE - 10).collect();
    rng.shuffle(&mut options);
    let point = |edge: usize, offset| {
        let mut p = [offset; 2];
        p[1 - axis] = if matches!(edge, 0 | 3) { 0 } else { SIZE - 1 };
        p
    };
    for offset in options {
        let clear = [(om, side), (other, (side + 2) % 4)]
            .into_iter()
            .all(|(map, edge)| {
                (offset - 1..=offset + 1)
                    .map(|n| point(edge, n))
                    .chain(approach(point(edge, offset), edge))
                    .all(|p| !landscape::water_at_border(seed, map, p, rules))
            });
        if clear {
            return Some(point(side, offset));
        }
    }
    None
}

/// City lots go down before highways. Keep the first square inside
/// each shared road exit available for the incoming connection.
pub(super) fn reserved_approach(grid: &Grid, [x, y]: Pos) -> bool {
    let (side, edge) = if y == 1 {
        (0, [x, 0])
    } else if x == SIZE - 2 {
        (1, [SIZE - 1, y])
    } else if y == SIZE - 2 {
        (2, [x, SIZE - 1])
    } else if x == 1 {
        (3, [0, y])
    } else {
        return false;
    };
    exit(grid.seed, grid.om, side, &grid.landscape) == Some(edge)
}

/// BN connects each point to the nearest later point. This yields one
/// network, with no extra shortcut between points already connected.
fn links(points: &[Pos]) -> impl Iterator<Item = (Pos, Pos)> + '_ {
    points.iter().enumerate().filter_map(|(i, &at)| {
        let other = points[i + 1..].iter().min_by_key(|&&p| distance(at, p))?;
        (at != *other).then_some((at, *other))
    })
}

pub(super) fn highways(grid: &mut Grid, rng: &mut Rng) {
    let exits: Vec<_> = (0..4)
        .filter_map(|side| Some((side, exit(grid.seed, grid.om, side, &grid.landscape)?)))
        .collect();
    let mut nodes: Vec<_> = exits.iter().map(|&(_, p)| p).collect();
    rng.shuffle(&mut nodes);
    for &(side, from) in &exits {
        grid.set(from, Land::Road);
        // A channel hugging the border has only one possible crossing
        // here. Build it before another bridge can block it from the side.
        let inward = DIRS[(side + 2) % 4];
        let first = add(from, inward);
        let reached = across(grid, first, inward, &[])
            .is_some_and(|bank| interior(bank) && connect(grid, from, bank));
        if !reached && grid.get(first) == Land::River && !beside_bridge(grid, first) {
            // A meander may end at a lake instead of a buildable far bank.
            // Extend the dry edge by one square so the road can turn along
            // the near bank without crossing the lake or moving a shared exit.
            grid.set(first, Land::Road);
        }
    }
    nodes.extend(grid.cities.iter().map(|city| city.at));
    for (from, to) in links(&nodes) {
        if !connect(grid, from, to) {
            // A lake or enclosed building can isolate the closest destination.
            // Try the remaining network without crossing forbidden terrain.
            let mut others = nodes
                .iter()
                .copied()
                .filter(|&p| p != from && p != to)
                .collect::<Vec<_>>();
            others.sort_by_key(|&p| distance(from, p));
            others.into_iter().any(|other| connect(grid, from, other));
        }
    }
    // An isolated peninsula still inherits its neighbor's road. Bring it
    // inland without replacing shoreline, a town lot or a blocked channel.
    for (side, from) in exits {
        if grid.connections(from, Land::road).count_ones() == 1 {
            approach(from, side).rev().any(|to| connect(grid, from, to));
        }
    }
}

pub(super) fn trails(grid: &mut Grid, rng: &mut Rng) {
    let mut seen = vec![false; grid.land.len()];
    let mut forest = Vec::new();
    for x in 1..SIZE - 1 {
        for y in 1..SIZE - 1 {
            let start = [x, y];
            if seen[index(start)] || !grid.get(start).forest() {
                continue;
            }
            forest.clear();
            forest.push(start);
            seen[index(start)] = true;
            let mut head = 0;
            while head < forest.len() {
                let p = forest[head];
                head += 1;
                // Preserve BN's flood-fill order for ties at forest edges.
                for side in [2, 0, 1, 3] {
                    let q = add(p, DIRS[side]);
                    if interior(q) && !seen[index(q)] && grid.get(q).forest() {
                        seen[index(q)] = true;
                        forest.push(q);
                    }
                }
            }
            if forest.len() >= 100 && rng.one_in(2) {
                forest_paths(grid, rng, &mut forest);
            }
        }
    }
}

fn forest_paths(grid: &mut Grid, rng: &mut Rng, forest: &mut [Pos]) {
    let north = *forest.iter().min_by_key(|p| p[1]).unwrap();
    let south = *forest.iter().max_by_key(|p| p[1]).unwrap();
    let west = *forest.iter().min_by_key(|p| p[0]).unwrap();
    let east = *forest.iter().max_by_key(|p| p[0]).unwrap();
    let center = [(west[0] + east[0]) / 2, (north[1] + south[1]) / 2];
    // A concave forest may surround an open clearing at its middle.
    let middle = forest
        .iter()
        .min_by_key(|p| (p[0] - center[0]).abs().max((p[1] - center[1]).abs()))
        .unwrap();
    let mut nodes = vec![*middle];
    let count = (4 + forest.len() / 100).min(50);
    rng.shuffle(forest);
    nodes.extend_from_slice(&forest[..count]);
    nodes.extend(
        [north, south, west, east]
            .into_iter()
            .filter(|_| rng.one_in(2)),
    );
    for (from, to) in links(&nodes) {
        if let Some(path) = route(grid, from, to, Route::Trail, &[]) {
            for p in path {
                grid.set(p, Land::Trail);
            }
        }
    }
}

/// The default region gives the three trailhead plans equal weights. Place
/// them after specials, on the open side of an end piece near a local road.
pub(super) fn trailheads(grid: &mut Grid, rng: &mut Rng, sites: &Sites) {
    let plans: Vec<_> = ["trailhead_basic", "trailhead_outhouse", "trailhead_shack"]
        .into_iter()
        .filter_map(|id| sites.plan(id))
        .collect();
    if plans.is_empty() {
        return;
    }
    for x in 2..SIZE - 2 {
        for y in 2..SIZE - 2 {
            let end = [x, y];
            if grid.get(end) != Land::Trail {
                continue;
            }
            let mask = grid.connections(end, |land| land == Land::Trail);
            if mask.count_ones() != 1 {
                continue;
            }
            let dir = (mask.trailing_zeros() as usize + 2) % 4;
            let at = add(end, DIRS[dir]);
            let entry = add(at, DIRS[dir]);
            let plan = plans[rng.index(plans.len())];
            if grid.get(at) != Land::Field
                || !interior(entry)
                || !plan.requirements().iter().all(|cell| {
                    let [i, j] = cell.pos(at, dir);
                    interior([i, j])
                        && !grid.tiles.contains_key(&[i, j, cell.at[2]])
                        && (cell.at[2] != 0
                            || sites.matches_for(
                                &cell.locations,
                                grid.get([i, j]),
                                grid.legacy_region,
                            ))
                })
            {
                continue;
            }
            let road = (-6..=6)
                .flat_map(|dx| (-6..=6).map(move |dy| add(at, [dx, dy])))
                .filter(|&p| grid.get(p) == Land::Road)
                .min_by_key(|&p| distance(entry, p));
            let Some(road) = road else { continue };
            // Reserve the field so the approach cannot go through the hut.
            grid.set(at, Land::Building);
            if connect(grid, road, entry) {
                plan.put(grid, at, dir);
            } else {
                grid.set(at, Land::Field);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::{points, City};
    use super::*;

    fn reachable(grid: &Grid, start: Pos, allowed: impl Fn(Land) -> bool) -> Vec<bool> {
        let mut seen = vec![false; grid.land.len()];
        let mut pending = vec![start];
        while let Some(at) = pending.pop() {
            if inside(at) && !seen[index(at)] && allowed(grid.get(at)) {
                seen[index(at)] = true;
                pending.extend(DIRS.map(|d| add(at, d)));
            }
        }
        seen
    }

    /// Neighboring maps independently roll the same dry exit even when
    /// crossing the origin. Check its offset and both river buffers.
    #[test]
    fn shared_exits() {
        let rules = LandscapeRules::default();
        for om in [[0, 0], [-1, 0], [-3, -7], [4, 7]] {
            for (side, delta) in DIRS.into_iter().enumerate() {
                let other = add(om, delta);
                let reverse = exit(42, other, (side + 2) % 4, &rules);
                let here = exit(42, om, side, &rules);
                let axis = side % 2;
                assert_eq!(here.map(|p| p[axis]), reverse.map(|p| p[axis]));
                if let Some(mut p) = here {
                    assert!((10..SIZE - 10).contains(&p[axis]));
                    assert!(!inside(add(p, delta)));
                    let offset = p[axis];
                    for n in offset - 1..=offset + 1 {
                        p[axis] = n;
                        assert!(!landscape::water_at_border(42, om, p, &rules));
                    }
                }
            }
        }
    }

    /// Small towns and their outer lots once created unpaired roads
    /// or blocked the only inward step. Check both sides after all passes.
    #[test]
    fn city_lots_preserve_shared_road_approaches() -> anyhow::Result<()> {
        let data = crate::catalog::checkout::data();
        let source = data.geography()?;
        for seed in [11, 13, 15, 20, 48] {
            let grid = source.grid(data, seed, [0, 0]);
            for (side, step) in DIRS.into_iter().enumerate() {
                let expected = exit(seed, grid.om, side, &grid.landscape);
                for n in 0..SIZE {
                    let at = match side {
                        0 => [n, 0],
                        1 => [SIZE - 1, n],
                        2 => [n, SIZE - 1],
                        _ => [0, n],
                    };
                    assert_eq!(grid.get(at).road(), expected == Some(at), "{seed} {at:?}");
                    if expected == Some(at) {
                        let inner = add(at, [-step[0], -step[1]]);
                        assert!(grid.get(inner).road(), "{seed} {at:?}");
                    }
                }
            }
        }
        Ok(())
    }

    /// A driveway for the irradiator on seed 27 used to branch off the
    /// side of a bridge. Check every span after all specials are placed.
    #[test]
    fn special_driveways_preserve_straight_bridges() -> anyhow::Result<()> {
        let data = crate::catalog::checkout::data();
        let grid = data.geography()?.grid(data, 27, [0, 0]);
        let mut bridges = 0;
        for p in points().filter(|&p| grid.get(p) == Land::Bridge) {
            bridges += 1;
            assert!(matches!(grid.connections(p, Land::road), 5 | 10), "{p:?}");
        }
        assert!(bridges > 0);
        Ok(())
    }

    /// Seed 47 has a north exit facing a long channel that ends in a lake.
    /// Keep the shared crossing and reach the interior without paving water
    /// beyond the near bank or allowing a bridge to branch sideways.
    #[test]
    fn exit_can_turn_along_the_bank_before_a_lake() {
        let mut grid = Grid::new(47, [0, 0]);
        let mut rng = Rng::overmap(47, 0, 0);
        landscape::generate(&mut grid, &mut rng);
        let from = exit(47, grid.om, 0, &grid.landscape).unwrap();
        assert_eq!(from, [103, 0]);
        assert_eq!(exit(47, [0, -1], 2, &grid.landscape), Some([103, SIZE - 1]));
        assert_eq!(grid.get([103, 1]), Land::River);
        let original = grid.land.clone();
        highways(&mut grid, &mut rng);
        assert_eq!(grid.label([103, 0, 0]), "road_ns");
        let seen = reachable(&grid, from, Land::road);
        assert!(points().any(|p| seen[index(p)] && p[1] > 6));
        for p in points() {
            if matches!(original[index(p)], Land::Shore | Land::Lake) {
                assert_eq!(grid.get(p), original[index(p)]);
            }
            if grid.get(p) == Land::Bridge {
                assert!(matches!(grid.connections(p, Land::road), 5 | 10));
            }
        }
    }

    /// Place the shipped trailhead on each open side of an end piece.
    /// Its doorway and road must face out, leaving the trail behind it.
    #[test]
    fn trailhead_faces_the_approach_road() {
        let mut sites = Sites::default();
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json/overmap");
        for file in ["special_locations.json", "overmap_special/specials.json"] {
            let bytes = std::fs::read(root.join(file)).unwrap();
            for row in serde_json::from_slice::<Vec<serde_json::Value>>(&bytes).unwrap() {
                sites.add(&row);
            }
        }
        for (n, facing) in ["north", "east", "south", "west"].into_iter().enumerate() {
            let mut grid = Grid::new(42, [0, 0]);
            let dir = DIRS[n];
            let end = [90, 90];
            let at @ [x, y] = add(end, dir);
            let entry = add(at, dir);
            // Keep the other end outside this road's trailhead radius.
            let mut p = end;
            for _ in 0..8 {
                grid.set(p, Land::Trail);
                p = add(p, DIRS[(n + 2) % 4]);
            }
            grid.set(add(entry, dir), Land::Road);
            trailheads(&mut grid, &mut Rng::new(42), &sites);
            assert_eq!(grid.get(end), Land::Trail);
            assert_eq!(grid.get(at), Land::Building);
            assert!(grid.label([x, y, 0]).ends_with(facing));
            assert_eq!(grid.get(entry), Land::Road);
        }
    }

    /// Every town and outer exit on a dry map belongs to the same road
    /// network. Turning off towns still leaves through roads.
    #[test]
    fn connected_highways() {
        for towns in [false, true] {
            let mut grid = Grid::new(71, [-1, 0]);
            if towns {
                for at in [[33, 33], [90, 112], [130, 55]] {
                    grid.set(at, Land::Road);
                    grid.cities.push(City { at, size: 6 });
                }
            }
            highways(&mut grid, &mut Rng::overmap(71, -1, 0));
            let exits: Vec<_> = points()
                .filter(|&p| !interior(p) && grid.get(p).road())
                .collect();
            assert!(exits.len() >= 2);
            let seen = reachable(&grid, exits[0], Land::road);
            for p in points() {
                assert_eq!(grid.get(p).road(), seen[index(p)]);
            }
        }
    }

    /// The only way across a full-height river is a bank-to-bank span.
    /// A second road can use it but cannot branch off in midstream.
    #[test]
    fn straight_and_reused_bridge() {
        let mut grid = Grid::new(42, [0, 0]);
        for y in 0..SIZE {
            for x in 40..=43 {
                grid.set([x, y], Land::River);
            }
        }
        assert!(connect(&mut grid, [35, 50], [48, 50]));
        assert!(connect(&mut grid, [35, 55], [48, 55]));
        let seen = reachable(&grid, [35, 50], Land::road);
        assert!(seen[index([48, 55])]);
        let bridges: Vec<_> = points().filter(|&p| grid.get(p) == Land::Bridge).collect();
        assert_eq!(bridges.len(), 4);
        for p in bridges {
            assert_eq!(grid.connections(p, Land::road), 10);
        }
    }

    /// A failed road must not alter a lake, shore, building, or its
    /// approach. Check the exact same route again after opening a gate.
    #[test]
    fn protected_terrain_blocks_a_connection() {
        let mut grid = Grid::new(42, [0, 0]);
        for y in 0..SIZE {
            grid.set([45, y], Land::Shore);
            grid.set([46, y], Land::Lake);
        }
        grid.put([45, 61, 0], "house_north".to_owned());
        grid.set([46, 61], Land::Field);
        let before = grid.land.clone();
        assert!(!connect(&mut grid, [41, 60], [48, 60]));
        assert_eq!(grid.land, before);
        for x in [45, 46] {
            grid.set([x, 62], Land::Field);
        }
        assert!(connect(&mut grid, [41, 60], [48, 60]));
        assert_eq!(grid.get([45, 62]), Land::Road);
        assert_eq!(grid.get([45, 61]), Land::Building);
        assert_eq!(grid.get([46, 60]), Land::Lake);
    }

    /// Only the four-connected forest meeting the 100-tile threshold gets
    /// a trail, and routing stays inside that forest around the clearing.
    #[test]
    fn forest_component_and_clearing() {
        let mut grid = Grid::new(42, [0, 0]);
        for x in 10..22 {
            for y in 10..22 {
                if !(13..19).contains(&x) || !(13..19).contains(&y) {
                    grid.set([x, y], Land::Thick);
                }
            }
        }
        for x in 22..31 {
            for y in 22..33 {
                grid.set([x, y], Land::Forest);
            }
        }
        let before = grid.land.clone();
        trails(&mut grid, &mut Rng::new(42));
        let start = points().find(|&p| grid.get(p) == Land::Trail).unwrap();
        let seen = reachable(&grid, start, |land| land == Land::Trail);
        assert!(seen.iter().filter(|&&n| n).count() > 5);
        for p in points() {
            if grid.get(p) == Land::Trail {
                assert_eq!(before[index(p)], Land::Thick);
                assert!(seen[index(p)]);
            }
        }
    }
}
