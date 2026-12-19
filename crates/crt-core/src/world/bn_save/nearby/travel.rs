//! Walk the saved BN graph, without generating any new map data. Each area
//! covers exactly five overmap tiles per axis, even at negative coordinates.
use super::{Abs, Inventory, Map, Nearby, Point, Source, World, SIDE};
use crate::{overmap::Vertical, Direction};
use anyhow::{ensure, Context, Result};
use std::collections::{BTreeMap, BTreeSet, VecDeque};

pub(in crate::world) const MAX_AREAS: usize = 64;
const WIDTH: i32 = SIDE as i32;
const LAST: u16 = SIDE - 1;

// Opposite faces are consecutive pairs. A stair must return in the same
// 24×24 overmap tile, while an edge must match the exact row or column.
const DELTAS: [Abs; 6] = [
    [0, 0, -1],
    [0, 0, 1],
    [-WIDTH, 0, 0],
    [WIDTH, 0, 0],
    [0, -WIDTH, 0],
    [0, WIDTH, 0],
];
fn adjacent([x, y, z]: Abs, side: usize) -> Abs {
    let [dx, dy, dz] = DELTAS[side];
    [x + dx, y + dy, z + dz]
}
fn edge(side: usize, n: u16) -> Point {
    match side {
        2 => Point { x: 0, y: n },
        3 => Point { x: LAST, y: n },
        4 => Point { x: n, y: 0 },
        5 => Point { x: n, y: LAST },
        _ => unreachable!(),
    }
}
pub(super) fn connections(map: &Map) -> [u128; 6] {
    let mut result = [0; 6];
    for y in 0..SIDE {
        for x in 0..SIDE {
            let cell = map.at(Point { x, y }).expect("BN map dimensions");
            for (i, dir) in [Vertical::Down, Vertical::Up].into_iter().enumerate() {
                if dir.available(cell) {
                    result[i] |= 1 << (y / 24 * 5 + x / 24);
                }
            }
        }
    }
    for (side, mask) in result.iter_mut().enumerate().skip(2) {
        for n in 0..SIDE {
            if map.standing_cost(edge(side, n)).is_some() {
                *mask |= 1 << n;
            }
        }
    }
    result
}
pub(super) fn name(origin: Abs, start: Abs) -> String {
    let [x, y, z] = origin;
    if origin == start {
        "valley".into()
    } else if origin[..2] == start[..2] {
        format!("bn/{z}")
    } else {
        format!("bn/{x}/{y}/{z}")
    }
}

// The same rejected neighbor may be reached later from a different side.
// Read it only once, and charge item counts only when its link is accepted.
struct Candidate {
    area: Nearby,
    connections: [u128; 6],
    items: usize,
    warnings: BTreeSet<String>,
}
impl Candidate {
    fn read(source: &mut Source, [x, y, z]: Abs, inv: &Inventory) -> Result<Option<Self>> {
        let mut warnings = BTreeSet::new();
        let mut probe = Inventory {
            native_world: inv.native_world,
            data: inv.data,
            warnings: &mut warnings,
            remaining: super::MAX_ITEMS,
        };
        let Some(area) = Nearby::read(source, [x + 48, y + 48, z], &mut probe, false)? else {
            return Ok(None);
        };
        let items = super::MAX_ITEMS - probe.remaining;
        let connections = area
            .map(inv.data, true)?
            .native
            .expect("native map")
            .connections;
        Ok(Some(Self {
            area,
            connections,
            items,
            warnings,
        }))
    }
}

// Prioritize stairs so even a broad surface cannot consume the area
// budget before the original column has been read.
fn enqueue(pending: &mut VecDeque<(Abs, usize, u128)>, origin: Abs, links: [u128; 6]) {
    for (side, mask) in links.into_iter().enumerate() {
        if mask == 0 {
            continue;
        }
        if side < 2 {
            pending.push_front((origin, side, mask));
        } else {
            pending.push_back((origin, side, mask));
        }
    }
}

impl Nearby {
    pub(super) fn connected_floors(
        &self,
        source: &mut Source,
        inv: &mut Inventory,
    ) -> Result<Vec<Self>> {
        let links = self
            .map(inv.data, true)?
            .native
            .expect("native map")
            .connections;
        let mut pending = VecDeque::new();
        enqueue(&mut pending, self.origin, links);
        let mut included = BTreeSet::from([self.origin]);
        let mut candidates = BTreeMap::new();
        let mut floors = vec![];
        while let Some((origin, side, mask)) = pending.pop_front() {
            let to = adjacent(origin, side);
            if included.contains(&to)
                || !(-10..=10).contains(&to[2])
                || (to[0] + 48).unsigned_abs() > 2_000_000_000
                || (to[1] + 48).unsigned_abs() > 2_000_000_000
            {
                continue;
            }
            if included.len() == MAX_AREAS {
                inv.warnings.insert(format!(
                    "Only the first {MAX_AREAS} connected BN areas were imported."
                ));
                break;
            }
            if let std::collections::btree_map::Entry::Vacant(slot) = candidates.entry(to) {
                slot.insert(Candidate::read(source, to, inv)?);
            }
            let Some(candidate) = &candidates[&to] else {
                if side < 2 {
                    inv.warnings
                        .insert("Stairs without a saved destination are blocked.".into());
                }
                continue;
            };
            if mask & candidate.connections[side ^ 1] == 0 {
                if side < 2 {
                    inv.warnings.insert(
                        "Stairs without a matching return in the same overmap tile are blocked."
                            .into(),
                    );
                }
                continue;
            }
            let candidate = candidates.remove(&to).flatten().expect("matched candidate");
            inv.remaining = inv
                .remaining
                .checked_sub(candidate.items)
                .context("too many BN items")?;
            inv.warnings.extend(candidate.warnings);
            included.insert(to);
            enqueue(&mut pending, to, candidate.connections);
            floors.push(candidate.area);
        }
        floors.sort_by_key(|a| a.origin);
        Ok(floors)
    }
}

impl World<'_> {
    pub(crate) fn validate_native_floors(&self) -> Result<()> {
        let start = self
            .zone_map("valley")
            .and_then(|m| m.native.as_ref())
            .context("missing native start")?
            .origin;
        let mut maps = BTreeMap::new();
        for id in self.visited_zones() {
            let map = self.zone_map(id).context("missing BN floor")?;
            let area = map.native.as_ref().context("missing BN origin")?;
            ensure!(
                area.origin[2] == i32::from(map.elevation())
                    && id == name(area.origin, start)
                    && maps.insert(area.origin, area.connections).is_none(),
                "invalid BN area"
            );
        }
        let mut seen = BTreeSet::from([start]);
        let mut pending = vec![start];
        while let Some(origin) = pending.pop() {
            for (side, mask) in maps[&origin].iter().enumerate() {
                let to = adjacent(origin, side);
                if maps
                    .get(&to)
                    .is_some_and(|links| mask & links[side ^ 1] != 0)
                    && seen.insert(to)
                {
                    pending.push(to);
                }
            }
        }
        ensure!(seen.len() == maps.len(), "disconnected BN floors");
        Ok(())
    }

    /// Pick the closest aligned saved crossing for the guide. When the
    /// player stands at a crossing, their own square always wins.
    fn native_crossing(&self, dir: Direction) -> Option<(String, Point, Point)> {
        let origin = self.map.native.as_ref()?.origin;
        let start = self.zone_map("valley")?.native.as_ref()?.origin;
        let (side, along) = match dir {
            Direction::West => (2, self.player.y),
            Direction::East => (3, self.player.y),
            Direction::North => (4, self.player.x),
            Direction::South => (5, self.player.x),
            _ => return None,
        };
        let id = name(adjacent(origin, side), start);
        let zone = self.zones.parked.get(&id)?;
        let n = (0..SIDE)
            .filter(|&n| {
                let at = edge(side ^ 1, n);
                self.map.standing_cost(edge(side, n)).is_some()
                    && zone.map.standing_cost(at).is_some()
                    && self.npc_in_zone(&id, at).is_none()
                    && self.vehicle_in_zone(&id, at).is_none()
                    && !zone.monsters.iter().any(|m| m.position == at)
            })
            .min_by_key(|&n| n.abs_diff(along))?;
        Some((id, edge(side, n), edge(side ^ 1, n)))
    }
    /// Source edge and absolute BN landing square, without entering it.
    pub fn native_exit(&self, dir: Direction) -> Option<(Point, Abs)> {
        let (id, from, to) = self.native_crossing(dir)?;
        Some((from, self.zone_map(&id)?.absolute_position(to)?))
    }
    pub fn travel_native_horizontal(&mut self, dir: Direction) -> Result<()> {
        let (id, from, to) = self
            .native_crossing(dir)
            .context("missing or blocked BN crossing")?;
        ensure!(from == self.player, "stand at the BN border first");
        let cost = self.distance.cost(
            self.map
                .standing_cost(from)
                .context("invalid BN departure")?,
            self.zone_map(&id)
                .and_then(|m| m.standing_cost(to))
                .context("invalid BN arrival")?,
            false,
        );
        let elapsed = self.elapsed_cost(cost);
        let mut next = self.clone();
        next.enter_zone_at(&id, None, to)?;
        next.advance_travel(elapsed)?;
        *self = next;
        Ok(())
    }
}
