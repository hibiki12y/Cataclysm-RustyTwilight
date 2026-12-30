//! A* for the single-level movement rules supported by World::apply.

use std::cell::RefCell;
use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet, BinaryHeap};
use std::sync::Arc;

use super::{Distance, Map};
use crate::{Catalog, Cell, Direction, Point, MOVES_PER_TURN};

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Route {
    /// Each direction is one Step action. Closed doors require a bump and a second step.
    pub steps: Vec<Direction>,
    /// The square after each step. A step that opens a door does not move.
    pub squares: Vec<Point>,
    pub moves: u64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct Passage {
    cost: u16,
    opens: bool,
}

/// Cached base passability and cost-count histogram for `Map::route_with`.
#[derive(Clone, Debug)]
pub(super) struct PassageCache {
    entries: Arc<Vec<Option<Passage>>>,
    costs: BTreeMap<u16, u32>,
    revision: u64,
}

fn door_open_cell<'a>(catalog: &'a Catalog, mut cell: Cell<'a>) -> Option<Cell<'a>> {
    if let Some(def) = cell
        .terrain
        .open
        .as_deref()
        .and_then(|id| catalog.terrain(id))
    {
        cell.terrain = def;
        return Some(cell);
    }
    if let Some(def) = cell
        .furniture
        .and_then(|f| f.open.as_deref())
        .and_then(|id| catalog.furniture(id))
    {
        cell.furniture = Some(def);
        return Some(cell);
    }
    None
}

fn cell_passage(catalog: &Catalog, elevation: i8, cell: Cell<'_>) -> Option<Passage> {
    let walk = |c: Cell<'_>| {
        (elevation == 0 || !c.terrain.flags.contains("NO_FLOOR"))
            .then(|| c.move_cost())
            .flatten()
    };
    if let Some(cost) = walk(cell) {
        Some(Passage { cost, opens: false })
    } else if cell.can_bump_open() {
        let cost = walk(door_open_cell(catalog, cell)?)?;
        Some(Passage { cost, opens: true })
    } else {
        None
    }
}

impl PassageCache {
    pub(super) fn new(catalog: &Catalog, cells: &[Cell<'_>], elevation: i8) -> Self {
        let mut entries = Vec::with_capacity(cells.len());
        let mut costs = BTreeMap::new();
        for &cell in cells {
            let p = cell_passage(catalog, elevation, cell);
            if let Some(p) = p.filter(|p| p.cost > 0) {
                *costs.entry(p.cost).or_insert(0) += 1;
            }
            entries.push(p);
        }
        Self {
            entries: Arc::new(entries),
            costs,
            revision: 0,
        }
    }

    pub(super) fn revision(&self) -> u64 {
        self.revision
    }

    fn sync(&mut self, index: usize, next: Option<Passage>) {
        let prev = self.entries[index];
        if prev == next {
            return;
        }
        self.revision = self.revision.wrapping_add(1);
        if let Some(old) = prev.filter(|p| p.cost > 0) {
            if let Some(count) = self.costs.get_mut(&old.cost) {
                *count -= 1;
                if *count == 0 {
                    self.costs.remove(&old.cost);
                }
            }
        }
        if let Some(added) = next.filter(|p| p.cost > 0) {
            *self.costs.entry(added.cost).or_insert(0) += 1;
        }
        Arc::make_mut(&mut self.entries)[index] = next;
    }

    fn min_with_overrides(&self, indices: &[usize], values: &[Option<Passage>]) -> Option<u16> {
        if indices.is_empty() {
            return self.costs.keys().next().copied();
        }
        let mut removed: Vec<(u16, u32)> = Vec::new();
        let mut added_min: Option<u16> = None;
        for &index in indices {
            if let Some(old) = self.entries[index].filter(|p| p.cost > 0) {
                if let Some(entry) = removed.iter_mut().find(|(cost, _)| *cost == old.cost) {
                    entry.1 += 1;
                } else {
                    removed.push((old.cost, 1));
                }
            }
            if let Some(p) = values[index].filter(|p| p.cost > 0) {
                added_min = Some(added_min.map_or(p.cost, |cur| cur.min(p.cost)));
            }
        }
        let base_min = self
            .costs
            .iter()
            .find(|&(&cost, &count)| {
                let dropped = removed
                    .iter()
                    .find(|(c, _)| *c == cost)
                    .map_or(0, |&(_, n)| n);
                count > dropped
            })
            .map(|(&cost, _)| cost);
        match (base_min, added_min) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (Some(a), None) | (None, Some(a)) => Some(a),
            (None, None) => None,
        }
    }
}

#[derive(Default)]
struct RouteScratch {
    epoch: u32,
    seen: Vec<u32>,
    costs: Vec<u64>,
    previous: Vec<Option<(usize, Direction)>>,
    opened: Vec<bool>,
    queue: BinaryHeap<Reverse<(u64, u64, usize)>>,
    override_epoch: u32,
    override_seen: Vec<u32>,
    override_val: Vec<Option<Passage>>,
    override_indices: Vec<usize>,
}

impl RouteScratch {
    fn prepare(&mut self, len: usize) -> (u32, u32) {
        if self.seen.len() < len {
            self.seen.resize(len, 0);
            self.costs.resize(len, u64::MAX);
            self.previous.resize(len, None);
            self.opened.resize(len, false);
            self.override_seen.resize(len, 0);
            self.override_val.resize(len, None);
        }
        if self.epoch == u32::MAX {
            self.seen.fill(0);
            self.epoch = 1;
        } else {
            self.epoch += 1;
        }
        if self.override_epoch == u32::MAX {
            self.override_seen.fill(0);
            self.override_epoch = 1;
        } else {
            self.override_epoch += 1;
        }
        self.override_indices.clear();
        self.queue.clear();
        (self.epoch, self.override_epoch)
    }

    fn set_override(&mut self, ov_epoch: u32, index: usize, value: Option<Passage>) {
        if self.override_seen[index] != ov_epoch {
            self.override_seen[index] = ov_epoch;
            self.override_indices.push(index);
        }
        self.override_val[index] = value;
    }
}

thread_local! {
    static ROUTE_SCRATCH: RefCell<RouteScratch> = RefCell::new(RouteScratch::default());
}

/// A square of a vehicle, for somebody on foot.
pub(crate) struct Deck {
    /// The cost with everything on it open, `None` if it stays blocked then.
    pub(crate) cost: Option<u16>,
    pub(crate) vehicle: u32,
    /// Blocked until something is opened.
    pub(crate) shut: bool,
    /// Whether a step from the same vehicle, or from elsewhere, first opens
    /// something.
    pub(crate) opens: [bool; 2],
    /// The other squares that are open for good after this one is opened.
    pub(crate) leaves: Vec<Point>,
}

impl<'a> Map<'a> {
    pub(super) fn sync_passage(&mut self, index: usize) {
        let next = cell_passage(self.catalog, self.elevation, self.cells[index]);
        self.passages.sync(index, next);
        self.touch();
    }

    pub(super) fn rebuild_passages(&mut self) {
        self.passages = PassageCache::new(self.catalog, &self.cells, self.elevation);
        self.touch();
    }

    /// Apply the same door and terrain checks to short searches for
    /// supplies that we use when planning a walk through the whole map.
    pub(crate) fn can_walk_or_open(&self, at: Point) -> bool {
        self.index(at)
            .and_then(|i| self.passages.entries[i])
            .is_some()
    }

    /// One flood for all possible start squares, using the same doors and diagonals as A*.
    pub(crate) fn connected_to(&self, from: Point) -> impl Fn(Point) -> bool + '_ {
        self.connected_around(from, [])
    }

    /// [`Self::connected_to`] that walks around the given squares. The start
    /// may be one of them.
    pub(crate) fn connected_around(
        &self,
        from: Point,
        avoid: impl IntoIterator<Item = Point>,
    ) -> impl Fn(Point) -> bool + '_ {
        let mut seen = vec![false; self.cells.len()];
        let mut closed = vec![false; self.cells.len()];
        for index in avoid.into_iter().filter_map(|p| self.index(p)) {
            closed[index] = true;
        }
        let mut pending = Vec::new();
        if let Some(index) = self
            .index(from)
            .filter(|&i| self.walk_cost(self.cells[i]).is_some())
        {
            seen[index] = true;
            pending.push(from);
        }
        while let Some(point) = pending.pop() {
            for direction in Direction::ALL {
                let Some(next) = point.neighbor(direction) else {
                    continue;
                };
                let Some(i) = self.index(next) else { continue };
                if !seen[i] && !closed[i] && self.passages.entries[i].is_some() {
                    seen[i] = true;
                    pending.push(next);
                }
            }
        }
        move |p| self.index(p).is_some_and(|i| seen[i])
    }

    /// Plan a least-cost walk, allowing one ordinary door transition per visited square.
    /// The live map is unchanged. A second leg should be planned after playing the first.
    pub fn route(&self, from: Point, to: Point, distance: Distance) -> Option<Route> {
        self.route_with(
            from,
            to,
            distance,
            MOVES_PER_TURN,
            None,
            false,
            |base, _, _| base,
            (&BTreeMap::new(), &|_, _| false),
        )
    }

    /// Apply the same character modifiers to each edge and to the A* lower bound.
    /// Opening a door has a separate cost, independent of the ground beneath it.
    #[allow(clippy::too_many_arguments)] // Each caller has its own costs.
    pub(crate) fn route_with(
        &self,
        from: Point,
        to: Point,
        distance: Distance,
        open_cost: u32,
        avoid: impl IntoIterator<Item = Point>,
        latches: bool,
        adjust: impl Fn(u32, bool, bool) -> u32,
        decks_and_wall: (&BTreeMap<Point, Deck>, &dyn Fn(Point, Point) -> bool),
    ) -> Option<Route> {
        self.route_with_budget(
            from,
            to,
            distance,
            open_cost,
            avoid,
            latches,
            adjust,
            decks_and_wall,
            None,
            false,
        )
    }

    /// Like [`Self::route_with`], stopping deterministically after `max_expansions`
    /// expanded states (excluding the target itself) so unreachable queries remain
    /// bounded in CPU time. A walker already on an obstacle may leave it
    /// when the caller has verified the origin.
    #[allow(clippy::too_many_arguments)] // Each caller has its own costs.
    pub(crate) fn route_with_budget(
        &self,
        from: Point,
        to: Point,
        distance: Distance,
        open_cost: u32,
        avoid: impl IntoIterator<Item = Point>,
        latches: bool,
        adjust: impl Fn(u32, bool, bool) -> u32,
        decks_and_wall: (&BTreeMap<Point, Deck>, &dyn Fn(Point, Point) -> bool),
        max_expansions: Option<usize>,
        leave_obstacle: bool,
    ) -> Option<Route> {
        self.route_search(
            from,
            to,
            distance,
            open_cost,
            avoid,
            &|door, from| !latches || self.latch_yields(door, from),
            adjust,
            decks_and_wall,
            max_expansions,
            leave_obstacle,
            None,
        )
    }

    /// An overmap walk may stop at a visible approach when the goal cannot
    /// be reached in this view. The caller checks a latch from the actual
    /// approach square, even on a view assembled from several floors.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn route_search(
        &self,
        from: Point,
        to: Point,
        distance: Distance,
        open_cost: u32,
        avoid: impl IntoIterator<Item = Point>,
        latch_yields: &dyn Fn(Point, Point) -> bool,
        adjust: impl Fn(u32, bool, bool) -> u32,
        (decks, wall): (&BTreeMap<Point, Deck>, &dyn Fn(Point, Point) -> bool),
        max_expansions: Option<usize>,
        leave_obstacle: bool,
        approach: Option<&dyn Fn(Point) -> bool>,
    ) -> Option<Route> {
        let origin = self.index(from)?;
        let target = self.index(to)?;
        if !leave_obstacle && !decks.contains_key(&from) {
            self.walk_cost(self.cells[origin])?;
        }
        let base = &self.passages.entries;
        let width = usize::from(self.width);
        let len = self.cells.len();
        let has_decks = !decks.is_empty();
        ROUTE_SCRATCH.with(|cell| {
            let mut scratch = cell.borrow_mut();
            let (epoch, ov_epoch) = scratch.prepare(len);
            // A blocked square under the walker costs nothing to leave.
            let blocked_start = Some(Passage {
                cost: 0,
                opens: false,
            });
            if leave_obstacle {
                scratch.set_override(ov_epoch, origin, blocked_start);
            }
            // A vehicle square replaces the ground below it.
            for (&at, deck) in decks {
                let Some(index) = self.index(at) else {
                    continue;
                };
                let cost = deck.cost.filter(|_| !(deck.shut && index == origin));
                let value = match cost {
                    Some(cost) => Some(Passage { cost, opens: false }),
                    None if index == origin => blocked_start,
                    None => None,
                };
                scratch.set_override(ov_epoch, index, value);
            }
            // What the caller avoids stays shut, also on a vehicle square.
            for index in avoid
                .into_iter()
                .filter_map(|pos| self.index(pos))
                .filter(|i| *i != origin)
            {
                scratch.set_override(ov_epoch, index, None);
            }
            let RouteScratch {
                seen,
                costs,
                previous,
                opened,
                queue,
                override_seen,
                override_val,
                override_indices,
                ..
            } = &mut *scratch;
            let passable_at = |i: usize| {
                if override_seen[i] == ov_epoch {
                    override_val[i]
                } else {
                    base[i]
                }
            };
            if approach.is_none() {
                passable_at(target)?;
            }
            // Even the unobstructed route must pay the cheapest tile cost on every step.
            let min = self
                .passages
                .min_with_overrides(override_indices, override_val)?;
            // `adjust` also learns whether the step leaves a road. No step is
            // dearer on a road, so that the estimate stays a lower bound.
            let step_cost = |start, end, diagonal, road| {
                adjust(distance.cost(start, end, diagonal), diagonal, road)
            };
            let on_road = |index: usize| {
                let cell = self.cells[index];
                cell.terrain.has_flag("ROAD") || cell.furniture.is_some_and(|f| f.has_flag("ROAD"))
            };
            let diagonal = u64::from(step_cost(min, min, true, true));
            let straight = u64::from(step_cost(min, min, false, true));
            let estimate = |p: Point| {
                let (dx, dy) = (p.x.abs_diff(to.x), p.y.abs_diff(to.y));
                u64::from(dx.min(dy)) * diagonal + u64::from(dx.abs_diff(dy)) * straight
            };
            seen[origin] = epoch;
            costs[origin] = 0;
            previous[origin] = None;
            opened[origin] = false;
            queue.push(Reverse((estimate(from), 0, origin)));
            let mut expanded = 0usize;
            let mut nearest = None;
            let arrival = loop {
                let Some(Reverse((_, spent, current))) = queue.pop() else {
                    let (_, _, _, at) = nearest?;
                    break at;
                };
                if seen[current] != epoch || spent != costs[current] {
                    continue;
                }
                if current == target {
                    break current;
                }
                if let Some(limit) = max_expansions {
                    if expanded >= limit {
                        return None;
                    }
                    expanded += 1;
                }
                let pos = Point {
                    x: (current % width) as u16,
                    y: (current / width) as u16,
                };
                if let Some(allowed) = approach {
                    let dx = pos.x.abs_diff(to.x);
                    let dy = pos.y.abs_diff(to.y);
                    let rank = (dx.max(dy), u32::from(dx) + u32::from(dy), spent, current);
                    if current != origin && nearest.map_or(true, |best| rank < best) && allowed(pos)
                    {
                        nearest = Some(rank);
                    }
                }
                let start = passable_at(current)?;
                let road = on_road(current);
                for dir in Direction::ALL {
                    let Some(next) = pos.neighbor(dir) else {
                        continue;
                    };
                    let Some(index) = self.index(next) else {
                        continue;
                    };
                    let Some(end) = passable_at(index) else {
                        continue;
                    };
                    if end.opens && !latch_yields(next, pos) {
                        continue;
                    }
                    let diagonal = next.x != pos.x && next.y != pos.y;
                    if diagonal && wall(pos, next) {
                        continue;
                    }
                    let step = step_cost(start.cost, end.cost, diagonal, road);
                    let mut opens = false;
                    if has_decks {
                        if let Some(deck) = decks.get(&next) {
                            let parent = decks.get(&pos);
                            if !(opened[current]
                                && parent.is_some_and(|p| p.leaves.contains(&next)))
                            {
                                let outside = parent.map_or(true, |p| p.vehicle != deck.vehicle);
                                opens = deck.opens[usize::from(outside)];
                                if deck.shut && !opens {
                                    continue;
                                }
                            }
                        }
                    }
                    let door = if end.opens || opens { open_cost } else { 0 };
                    let new_cost = spent + u64::from(step) + u64::from(door);
                    let cur_cost = if seen[index] == epoch {
                        costs[index]
                    } else {
                        u64::MAX
                    };
                    if new_cost < cur_cost {
                        seen[index] = epoch;
                        costs[index] = new_cost;
                        previous[index] = Some((current, dir));
                        opened[index] = opens;
                        queue.push(Reverse((new_cost + estimate(next), new_cost, index)));
                    }
                }
            };
            let mut path = Vec::new();
            let mut at = arrival;
            while at != origin {
                let (parent, dir) = previous[at]?;
                path.push((at, dir));
                at = parent;
            }
            let (mut steps, mut squares) = (Vec::new(), Vec::new());
            let mut open: BTreeSet<u32> = BTreeSet::new();
            let (mut before, mut moves) = (from, 0);
            for (at, dir) in path.into_iter().rev() {
                let next = before.neighbor(dir)?;
                let next_index = self.index(next)?;
                let left = self.index(before)?;
                let start = passable_at(left)?;
                let end = passable_at(at)?;
                let diagonal = next.x != before.x && next.y != before.y;
                moves += u64::from(step_cost(start.cost, end.cost, diagonal, on_road(left)));
                let deck = if has_decks { decks.get(&next) } else { None };
                // An earlier step can have opened this door as well.
                let opens = end.opens || opened[at] && !open.contains(&(next_index as u32));
                if opens {
                    moves += u64::from(open_cost);
                    steps.push(dir);
                    squares.push(before);
                    for &leaf in deck.into_iter().flat_map(|d| &d.leaves) {
                        if let Some(li) = self.index(leaf) {
                            open.insert(li as u32);
                        }
                    }
                }
                steps.push(dir);
                squares.push(next);
                before = next;
            }
            Some(Route {
                steps,
                squares,
                moves,
            })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{catalog::checkout::data, MapSpec};
    use serde_json::json;

    fn naive_route_with(
        map: &Map<'_>,
        from: Point,
        to: Point,
        distance: Distance,
        open_cost: u32,
        avoid: &[Point],
        (decks, wall): (&BTreeMap<Point, Deck>, &dyn Fn(Point, Point) -> bool),
    ) -> Option<Route> {
        let origin = map.index(from)?;
        let target = map.index(to)?;
        if !decks.contains_key(&from) {
            map.walk_cost(map.cells[origin])?;
        }
        let mut passable: Vec<_> = map
            .cells
            .iter()
            .map(|&cell| cell_passage(map.catalog, map.elevation, cell))
            .collect();
        for (&at, deck) in decks {
            let Some(index) = map.index(at) else { continue };
            let cost = deck.cost.filter(|_| !(deck.shut && index == origin));
            passable[index] = match cost {
                Some(cost) => Some(Passage { cost, opens: false }),
                None if index == origin => Some(Passage {
                    cost: 0,
                    opens: false,
                }),
                None => None,
            };
        }
        for &pos in avoid {
            if let Some(index) = map.index(pos).filter(|i| *i != origin) {
                passable[index] = None;
            }
        }
        passable[target]?;
        let min = passable
            .iter()
            .flatten()
            .map(|p| p.cost)
            .filter(|&c| c > 0)
            .min()?;
        let diagonal = u64::from(distance.cost(min, min, true));
        let straight = u64::from(distance.cost(min, min, false));
        let estimate = |p: Point| {
            let (dx, dy) = (p.x.abs_diff(to.x), p.y.abs_diff(to.y));
            u64::from(dx.min(dy)) * diagonal + u64::from(dx.abs_diff(dy)) * straight
        };
        let width = usize::from(map.width);
        let mut costs = vec![u64::MAX; map.cells.len()];
        let mut previous = vec![None; map.cells.len()];
        let mut opened = vec![false; map.cells.len()];
        let mut queue = BinaryHeap::new();
        costs[origin] = 0;
        queue.push(Reverse((estimate(from), 0, origin)));
        while let Some(Reverse((_, spent, current))) = queue.pop() {
            if spent != costs[current] {
                continue;
            }
            if current == target {
                let mut path = Vec::new();
                let mut at = target;
                while at != origin {
                    let (parent, dir) = previous[at]?;
                    path.push((at, dir));
                    at = parent;
                }
                let (mut steps, mut squares) = (Vec::new(), Vec::new());
                let mut open: BTreeSet<u32> = BTreeSet::new();
                let (mut before, mut moves) = (from, 0);
                for (at, dir) in path.into_iter().rev() {
                    let next = before.neighbor(dir)?;
                    let start = passable[map.index(before)?]?;
                    let end = passable[at]?;
                    let diag = next.x != before.x && next.y != before.y;
                    moves += u64::from(distance.cost(start.cost, end.cost, diag));
                    let deck = decks.get(&next);
                    let opens =
                        end.opens || opened[at] && !open.contains(&(map.index(next)? as u32));
                    if opens {
                        moves += u64::from(open_cost);
                        steps.push(dir);
                        squares.push(before);
                        for &leaf in deck.into_iter().flat_map(|d| &d.leaves) {
                            if let Some(li) = map.index(leaf) {
                                open.insert(li as u32);
                            }
                        }
                    }
                    steps.push(dir);
                    squares.push(next);
                    before = next;
                }
                return Some(Route {
                    steps,
                    squares,
                    moves,
                });
            }
            let pos = Point {
                x: (current % width) as u16,
                y: (current / width) as u16,
            };
            let start = passable[current]?;
            for dir in Direction::ALL {
                let Some(next) = pos.neighbor(dir) else {
                    continue;
                };
                let Some(index) = map.index(next) else {
                    continue;
                };
                let Some(end) = passable[index] else { continue };
                let diag = next.x != pos.x && next.y != pos.y;
                if diag && wall(pos, next) {
                    continue;
                }
                let step = distance.cost(start.cost, end.cost, diag);
                let mut opens = false;
                if let Some(deck) = decks.get(&next) {
                    let parent = decks.get(&pos);
                    if !(opened[current] && parent.is_some_and(|p| p.leaves.contains(&next))) {
                        let outside = parent.map_or(true, |p| p.vehicle != deck.vehicle);
                        opens = deck.opens[usize::from(outside)];
                        if deck.shut && !opens {
                            continue;
                        }
                    }
                }
                let door = if end.opens || opens { open_cost } else { 0 };
                let new_cost = spent + u64::from(step) + u64::from(door);
                if new_cost < costs[index] {
                    costs[index] = new_cost;
                    previous[index] = Some((current, dir));
                    opened[index] = opens;
                    queue.push(Reverse((new_cost + estimate(next), new_cost, index)));
                }
            }
        }
        None
    }

    /// What: cached `PassageCache` + generation-stamped `ROUTE_SCRATCH` match a
    /// full-sweep reference A* across edits, doors, elevation flips, avoid sets,
    /// and vehicle decks. Why: `[SAFE-6]` must remain bit-identical.
    #[test]
    fn route_with_cache_matches_naive_across_edits_and_decks() {
        let spec: MapSpec = serde_json::from_value(json!({
            "rows": [
                "................",
                ".####.+..####...",
                ".#..#....#..#...",
                ".#..+..,.#..#...",
                ".####....####...",
                ".....,,,........",
                "...#####........",
                "...#...#..o.....",
                "...#.+.#........",
                "...#####........",
                "................",
                "................",
            ],
            "fill_ter": "t_floor",
            "terrain": {
                "#": "t_wall",
                "+": "t_door_c",
                ",": "t_dirtmound",
                "o": "t_open_air"
            }
        }))
        .unwrap();
        let mut map = spec.build(data()).unwrap();
        let mut decks = BTreeMap::new();
        decks.insert(
            Point { x: 11, y: 6 },
            Deck {
                cost: Some(1),
                vehicle: 1,
                shut: true,
                opens: [true, true],
                leaves: vec![Point { x: 12, y: 6 }],
            },
        );
        decks.insert(
            Point { x: 12, y: 6 },
            Deck {
                cost: Some(1),
                vehicle: 1,
                shut: false,
                opens: [false, false],
                leaves: Vec::new(),
            },
        );
        let wall = |_: Point, _: Point| false;
        let check = |map: &Map<'_>, decks: &BTreeMap<Point, Deck>, avoid: &[Point]| {
            let pts = [
                Point { x: 0, y: 0 },
                Point { x: 2, y: 2 },
                Point { x: 5, y: 7 },
                Point { x: 10, y: 7 },
                Point { x: 11, y: 6 },
                Point { x: 14, y: 10 },
                Point { x: 1, y: 1 },
            ];
            for &from in &pts {
                for &to in &pts {
                    for dist in [Distance::Circular, Distance::Square] {
                        let got = map.route_with(
                            from,
                            to,
                            dist,
                            MOVES_PER_TURN,
                            avoid.iter().copied(),
                            false,
                            |b, _, _| b,
                            (decks, &wall),
                        );
                        let want = naive_route_with(
                            map,
                            from,
                            to,
                            dist,
                            MOVES_PER_TURN,
                            avoid,
                            (decks, &wall),
                        );
                        assert_eq!(got, want, "{from:?} -> {to:?} {dist:?} z={}", map.elevation);
                    }
                }
            }
        };

        let empty = BTreeMap::new();
        check(&map, &empty, &[]);
        check(&map, &decks, &[Point { x: 6, y: 1 }]);
        assert!(map.change_door(Point { x: 6, y: 1 }, true));
        check(&map, &decks, &[]);
        map.set_elevation(1);
        check(&map, &empty, &[]);
        map.set_elevation(0);
        check(&map, &decks, &[Point { x: 12, y: 6 }]);
        let floor = Cell {
            terrain: data().terrain("t_floor").unwrap(),
            furniture: None,
        };
        map.rebuild_tile(Point { x: 1, y: 1 }, floor);
        check(&map, &decks, &[]);

        let region_spec: MapSpec = serde_json::from_value(json!({
            "rows": [
                "gggggggg",
                "gttttttg",
                "g.ssss.g",
                "g......g",
            ],
            "fill_ter": "t_floor",
            "terrain": {
                "g": "t_region_groundcover",
                "t": "t_region_tree",
                "s": "t_region_shrub"
            }
        }))
        .unwrap();
        let mut region_map = region_spec.build(data()).unwrap();
        let mut rng = crate::random::Random(7);
        region_map.resolve_region(&mut rng);
        for from in [Point { x: 0, y: 0 }, Point { x: 3, y: 3 }] {
            for to in [Point { x: 7, y: 3 }, Point { x: 1, y: 1 }] {
                for dist in [Distance::Circular, Distance::Square] {
                    let got = region_map.route_with(
                        from,
                        to,
                        dist,
                        MOVES_PER_TURN,
                        [],
                        false,
                        |b, _, _| b,
                        (&empty, &wall),
                    );
                    let want = naive_route_with(
                        &region_map,
                        from,
                        to,
                        dist,
                        MOVES_PER_TURN,
                        &[],
                        (&empty, &wall),
                    );
                    assert_eq!(got, want, "region {from:?} -> {to:?} {dist:?}");
                }
            }
        }
    }

    /// What: `route_with_budget` enforces deterministic node-expansion limits,
    /// matches `route_with` once the budget suffices, handles `from == to` at
    /// zero budget, and isolates `ROUTE_SCRATCH` override epochs across calls.
    /// Why: guards `[LPB-01]` bounded-search determinism and O(1) overrides.
    /// How: runs a corridor map across caps `0..=20`, then alternates distinct
    /// `avoid` sets to prove stale overrides never leak into later queries.
    #[test]
    fn route_with_budget_caps_expansions_deterministically() {
        let spec: MapSpec = serde_json::from_value(json!({
            "rows": [
                "............",
                ".##########.",
                "............",
            ],
            "fill_ter": "t_floor",
            "terrain": { "#": "t_wall" }
        }))
        .unwrap();
        let map = spec.build(data()).unwrap();
        let empty = BTreeMap::new();
        let wall = |_: Point, _: Point| false;
        let start = Point { x: 0, y: 0 };
        let goal = Point { x: 11, y: 2 };

        let exact = map
            .route_with(
                start,
                goal,
                Distance::Circular,
                MOVES_PER_TURN,
                [],
                false,
                |b, _, _| b,
                (&empty, &wall),
            )
            .expect("unbounded route");
        // Reaching start == goal needs zero expansions.
        let trivial = map
            .route_with_budget(
                start,
                start,
                Distance::Circular,
                MOVES_PER_TURN,
                [],
                false,
                |b, _, _| b,
                (&empty, &wall),
                Some(0),
                false,
            )
            .expect("zero-step route at zero budget");
        assert!(trivial.steps.is_empty());
        // Zero and tight budgets fail deterministically before reaching goal.
        for cap in [0usize, 1, 5] {
            assert_eq!(
                map.route_with_budget(
                    start,
                    goal,
                    Distance::Circular,
                    MOVES_PER_TURN,
                    [],
                    false,
                    |b, _, _| b,
                    (&empty, &wall),
                    Some(cap),
                    false,
                ),
                None,
                "cap {cap} should stop before reaching goal"
            );
        }
        // Sufficient budget returns the exact same route deterministically.
        let bounded = map
            .route_with_budget(
                start,
                goal,
                Distance::Circular,
                MOVES_PER_TURN,
                [],
                false,
                |b, _, _| b,
                (&empty, &wall),
                Some(64),
                false,
            )
            .expect("bounded route");
        assert_eq!(bounded, exact);

        // Alternating avoid sets must not leak stale override entries across calls.
        let block_east = [Point { x: 11, y: 1 }];
        let block_west = [Point { x: 0, y: 1 }];
        let via_west = map
            .route_with(
                start,
                goal,
                Distance::Circular,
                MOVES_PER_TURN,
                block_east,
                false,
                |b, _, _| b,
                (&empty, &wall),
            )
            .expect("west detour");
        let via_east = map
            .route_with(
                start,
                goal,
                Distance::Circular,
                MOVES_PER_TURN,
                block_west,
                false,
                |b, _, _| b,
                (&empty, &wall),
            )
            .expect("east detour");
        assert!(via_west.squares.contains(&Point { x: 0, y: 1 }));
        assert!(via_east.squares.contains(&Point { x: 11, y: 1 }));
        assert_eq!(
            map.route_with(
                start,
                goal,
                Distance::Circular,
                MOVES_PER_TURN,
                [Point { x: 0, y: 1 }, Point { x: 11, y: 1 }],
                false,
                |b, _, _| b,
                (&empty, &wall),
            ),
            None
        );
        // Subsequent unobstructed call sees neither prior avoid block.
        assert_eq!(
            map.route_with(
                start,
                goal,
                Distance::Circular,
                MOVES_PER_TURN,
                [],
                false,
                |b, _, _| b,
                (&empty, &wall),
            ),
            Some(exact)
        );
    }
}
