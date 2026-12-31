//! Orthogonal underground connections. A special owns its platforms and
//! basements. Only the exit squares and unoccupied rock join the network.
use super::super::{
    index, points,
    sites::{rotate, Connection, LINES},
};
use super::{add, interior, Grid, Land, Pos, Tile, DIRS};
use std::{
    cmp::Reverse,
    collections::{BTreeMap, BTreeSet, BinaryHeap},
};

#[derive(Clone, Copy)]
struct Line {
    name: &'static str,
    z: i32,
}

impl Line {
    fn tile(self, [x, y]: Pos) -> Tile {
        [x, y, self.z]
    }

    fn mask(self, id: &str) -> Option<usize> {
        let suffix = id.strip_prefix(self.name)?;
        LINES.iter().position(|&s| s == suffix)
    }

    fn open(self, grid: &Grid, at: Pos) -> bool {
        if !interior(at) {
            return false;
        }
        match grid.tiles.get(&self.tile(at)) {
            Some(id) => self.mask(id).is_some(),
            None => self.z < -5 || !matches!(grid.get(at), Land::Lake | Land::Shore),
        }
    }

    fn join(self, grid: &mut Grid, at: Pos, dir: usize) {
        let p = self.tile(at);
        let old = grid.tiles.get(&p).and_then(|id| self.mask(id)).unwrap_or(0);
        grid.put(p, format!("{}{}", self.name, LINES[old | (1 << dir)]));
    }

    /// Search first, then lay the track in both directions along each edge.
    /// Existing tunnels get the same fivefold preference as surface roads.
    fn connect(self, grid: &mut Grid, from: Pos, to: Pos) -> bool {
        if !self.open(grid, from) || !self.open(grid, to) {
            return false;
        }
        let mut previous = vec![u8::MAX; grid.land.len()];
        let mut frontier = BinaryHeap::new();
        let mut serial = 0;
        previous[index(from)] = 4;
        frontier.push(Reverse((0, serial, from)));
        while let Some(Reverse((_, _, mut at))) = frontier.pop() {
            if at == to {
                while at != from {
                    let back = usize::from(previous[index(at)]);
                    let parent = add(at, DIRS[back]);
                    self.join(grid, at, back);
                    self.join(grid, parent, (back + 2) % 4);
                    at = parent;
                }
                return true;
            }
            for (dir, offset) in DIRS.into_iter().enumerate() {
                let p = add(at, offset);
                if !interior(p) || previous[index(p)] != u8::MAX || !self.open(grid, p) {
                    continue;
                }
                previous[index(p)] = ((dir + 2) % 4) as u8;
                let cost = if grid.tiles.contains_key(&self.tile(p)) {
                    1
                } else {
                    5
                };
                let distance = (to[0] - p[0]).abs() + (to[1] - p[1]).abs();
                serial += 1;
                frontier.push(Reverse((cost * distance, serial, p)));
            }
        }
        false
    }
}

const SEWER: Line = Line {
    name: "sewer",
    z: -1,
};

/// Reserve the outlet while the lot is built. A later basement may not
/// overwrite it, and abandoned city layouts remove it with the other tiles.
pub(super) fn reserve(
    grid: &mut Grid,
    link: &Connection,
    origin: Pos,
    turns: usize,
) -> Option<Tile> {
    let name = match link.kind.as_str() {
        "sewer_tunnel" => "sewer",
        "subway_tunnel" => "subway",
        _ => return None,
    };
    let line = Line {
        name,
        z: link.at[2],
    };
    let at = link.pos(origin, turns);
    if line.z >= 0 || grid.tiles.contains_key(&line.tile(at)) || !line.open(grid, at) {
        return None;
    }
    let [x, y, _] = link.from?;
    let from = add(origin, rotate([x, y], turns));
    let dir = DIRS.iter().position(|&d| add(at, d) == from)?;
    line.join(grid, at, dir);
    Some(line.tile(at))
}

fn distance(a: Pos, b: Pos) -> i32 {
    (a[0] - b[0]).pow(2) + (a[1] - b[1]).pow(2)
}

/// The top five layers under a lake contain water or the lake bed. Label
/// dry patches once so an island station need not exhaust every mainland
/// tunnel search to discover that no shallow crossing is possible.
fn dry_patches(grid: &Grid) -> Vec<u16> {
    let mut patches = vec![0; grid.land.len()];
    let mut pending = Vec::new();
    let mut next = 0;
    for start in points() {
        if patches[index(start)] != 0 || matches!(grid.get(start), Land::Lake | Land::Shore) {
            continue;
        }
        next += 1;
        patches[index(start)] = next;
        pending.push(start);
        while let Some(p) = pending.pop() {
            for d in DIRS {
                let q = add(p, d);
                if interior(q)
                    && patches[index(q)] == 0
                    && !matches!(grid.get(q), Land::Lake | Land::Shore)
                {
                    patches[index(q)] = next;
                    pending.push(q);
                }
            }
        }
    }
    patches
}

/// The main sewer belongs to its town. Subway links instead seek the
/// nearest available station exit on their own depth.
pub(super) fn generate(grid: &mut Grid) {
    let mut sewers = Vec::new();
    let mut tracks: BTreeMap<i32, Vec<(Pos, usize)>> = BTreeMap::new();
    let mut stubs: BTreeMap<i32, Vec<Pos>> = BTreeMap::new();
    for (&[x, y, z], id) in &grid.tiles {
        let p = [x, y];
        if z == -1 && SEWER.mask(id).is_some_and(|mask| mask.count_ones() < 2) {
            sewers.push(p);
        }
        if z >= 0 {
            continue;
        }
        if id == "lab_train_depot" {
            tracks.entry(z).or_default().push((p, 0));
        } else if id.starts_with("underground_sub_station_") || id.starts_with("urban_subway_") {
            let axis = usize::from(id.ends_with("_east") || id.ends_with("_west"));
            tracks
                .entry(z)
                .or_default()
                .extend([(p, axis), (p, axis + 2)]);
        } else if grid.codex_links
            && (Line { name: "subway", z })
                .mask(id)
                .is_some_and(|mask| mask.count_ones() == 1)
        {
            stubs.entry(z).or_default().push(p);
        }
    }
    let patches = ((!tracks.is_empty() || !stubs.is_empty()) && grid.land.contains(&Land::Lake))
        .then(|| dry_patches(grid));
    for at in sewers {
        let Some(center) = grid
            .cities
            .iter()
            .map(|city| city.at)
            .min_by_key(|&p| distance(p, at))
        else {
            continue;
        };
        if at != center {
            SEWER.connect(grid, center, at);
        }
    }
    let depths: BTreeSet<i32> = tracks.keys().chain(stubs.keys()).copied().collect();
    for z in depths {
        let line = Line { name: "subway", z };
        let mut previous: Vec<(Pos, Pos)> = Vec::new();
        for (station, dir) in tracks.remove(&z).unwrap_or_default() {
            let exit = add(station, DIRS[dir]);
            if !line.open(grid, exit) {
                continue;
            }
            line.join(grid, exit, (dir + 2) % 4);
            previous.sort_by_key(|&(_, q)| distance(exit, q));
            for &(_, target) in previous
                .iter()
                .filter(|(other, _)| *other != station)
                .take(11)
            {
                if z >= -5
                    && patches
                        .as_ref()
                        .is_some_and(|ids| ids[index(exit)] != ids[index(target)])
                {
                    continue;
                }
                if line.connect(grid, exit, target) {
                    break;
                }
            }
            previous.push((station, exit));
        }
        for exit in stubs.remove(&z).unwrap_or_default() {
            if !line.open(grid, exit) {
                continue;
            }
            previous.sort_by_key(|&(_, q)| distance(exit, q));
            for &(_, target) in previous.iter().filter(|(other, _)| *other != exit).take(11) {
                if z >= -5
                    && patches
                        .as_ref()
                        .is_some_and(|ids| ids[index(exit)] != ids[index(target)])
                {
                    continue;
                }
                if line.connect(grid, exit, target) {
                    break;
                }
            }
            previous.push((exit, exit));
        }
    }
}
