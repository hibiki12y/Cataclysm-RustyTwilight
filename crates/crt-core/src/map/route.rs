//! A* for the single-level movement rules supported by World::apply.

use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap, HashSet};

use super::{Distance, Map};
use crate::{Direction, Point, MOVES_PER_TURN};

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Route {
    /// Each direction is one Step action. Closed doors require a bump and a second step.
    pub steps: Vec<Direction>,
    /// The square after each step. A step that opens a door does not move.
    pub squares: Vec<Point>,
    pub moves: u64,
}

#[derive(Clone, Copy)]
struct Passage {
    cost: u16,
    opens: bool,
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
    /// Apply the same door and terrain checks to short searches for
    /// supplies that we use when planning a walk through the whole map.
    pub(crate) fn can_walk_or_open(&self, at: Point) -> bool {
        self.at(at).and_then(|cell| self.passage(cell)).is_some()
    }

    fn passage(&self, cell: crate::Cell<'a>) -> Option<Passage> {
        if let Some(cost) = self.walk_cost(cell) {
            Some(Passage { cost, opens: false })
        } else if cell.can_bump_open() {
            let cost = self.walk_cost(self.door_transition(cell, true)?)?;
            Some(Passage { cost, opens: true })
        } else {
            None
        }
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
                if !seen[i] && !closed[i] && self.passage(self.cells[i]).is_some() {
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
            |base, _| base,
            (&HashMap::new(), &|_, _| false),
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
        adjust: impl Fn(u32, bool) -> u32,
        (decks, wall): (&HashMap<Point, Deck>, &dyn Fn(Point, Point) -> bool),
    ) -> Option<Route> {
        let origin = self.index(from)?;
        let target = self.index(to)?;
        if !decks.contains_key(&from) {
            self.walk_cost(self.cells[origin])?;
        }
        let mut passable: Vec<_> = self.cells.iter().map(|&cell| self.passage(cell)).collect();
        // A vehicle square replaces the ground below it. A blocked one under
        // the walker costs nothing to leave.
        for (&at, deck) in decks {
            let Some(index) = self.index(at) else {
                continue;
            };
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
        // What the caller avoids stays shut, also on a vehicle square.
        for index in avoid
            .into_iter()
            .filter_map(|pos| self.index(pos))
            .filter(|i| *i != origin)
        {
            passable[index] = None;
        }
        passable[target]?;
        // Even the unobstructed route must pay the cheapest tile cost on every step.
        let min = passable
            .iter()
            .flatten()
            .map(|p| p.cost)
            .filter(|&cost| cost > 0)
            .min()?;
        let step_cost =
            |start, end, diagonal| adjust(distance.cost(start, end, diagonal), diagonal);
        let diagonal = u64::from(step_cost(min, min, true));
        let straight = u64::from(step_cost(min, min, false));
        let estimate = |p: Point| {
            let (dx, dy) = (p.x.abs_diff(to.x), p.y.abs_diff(to.y));
            u64::from(dx.min(dy)) * diagonal + u64::from(dx.abs_diff(dy)) * straight
        };
        let width = usize::from(self.width);
        let mut costs = vec![u64::MAX; self.cells.len()];
        let mut previous = vec![None; self.cells.len()];
        // Whether the step into a square opens a vehicle door there.
        let mut opened = vec![false; self.cells.len()];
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
                let mut open: HashSet<Point> = HashSet::new();
                let (mut before, mut moves) = (from, 0);
                for (at, dir) in path.into_iter().rev() {
                    let next = before.neighbor(dir)?;
                    let start = passable[self.index(before)?]?;
                    let end = passable[at]?;
                    let diagonal = next.x != before.x && next.y != before.y;
                    moves += u64::from(step_cost(start.cost, end.cost, diagonal));
                    let deck = decks.get(&next);
                    // An earlier step can have opened this door as well.
                    let opens = end.opens || opened[at] && !open.contains(&next);
                    if opens {
                        moves += u64::from(open_cost);
                        steps.push(dir);
                        squares.push(before);
                        open.extend(deck.into_iter().flat_map(|d| &d.leaves));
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
                let Some(index) = self.index(next) else {
                    continue;
                };
                let Some(end) = passable[index] else { continue };
                if latches && end.opens && !self.latch_yields(next, pos) {
                    continue;
                }
                let diagonal = next.x != pos.x && next.y != pos.y;
                if diagonal && wall(pos, next) {
                    continue;
                }
                let step = step_cost(start.cost, end.cost, diagonal);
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
}
