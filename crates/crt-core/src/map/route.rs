//! A* for the single-level movement rules supported by World::apply.

use std::cmp::Reverse;
use std::collections::BinaryHeap;

use super::{Distance, Map};
use crate::{Direction, Point, MOVES_PER_TURN};

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Route {
    /// Each direction is one Step action. Closed doors require a bump and a second step.
    pub steps: Vec<Direction>,
    pub moves: u64,
}

#[derive(Clone, Copy)]
struct Passage {
    cost: u16,
    opens: bool,
}

impl Map<'_> {
    /// Plan a least-cost walk, allowing one ordinary door transition per visited square.
    /// The live map is unchanged. A second leg should be planned after playing the first.
    pub fn route(&self, from: Point, to: Point, distance: Distance) -> Option<Route> {
        self.route_with(from, to, distance, MOVES_PER_TURN, None, |base, _| base)
    }

    /// Apply the same character modifiers to each edge and to the A* lower bound.
    /// Opening a door has a separate cost, independent of the ground beneath it.
    pub(crate) fn route_with(
        &self,
        from: Point,
        to: Point,
        distance: Distance,
        open_cost: u32,
        avoid: Option<Point>,
        adjust: impl Fn(u32, bool) -> u32,
    ) -> Option<Route> {
        let origin = self.index(from)?;
        let target = self.index(to)?;
        self.cells[origin].move_cost()?;
        let mut passable: Vec<_> = self
            .cells
            .iter()
            .map(|&cell| {
                if let Some(cost) = cell.move_cost() {
                    Some(Passage { cost, opens: false })
                } else if cell.can_bump_open() {
                    let cost = self.door_transition(cell, true)?.move_cost()?;
                    Some(Passage { cost, opens: true })
                } else {
                    None
                }
            })
            .collect();
        if let Some(index) = avoid
            .and_then(|pos| self.index(pos))
            .filter(|i| *i != origin)
        {
            passable[index] = None;
        }
        passable[target]?;
        // Even the unobstructed route must pay the cheapest tile cost on every step.
        let min = passable.iter().flatten().map(|p| p.cost).min()?;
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
        let mut queue = BinaryHeap::new();
        costs[origin] = 0;
        queue.push(Reverse((estimate(from), 0, origin)));
        while let Some(Reverse((_, spent, current))) = queue.pop() {
            if spent != costs[current] {
                continue;
            }
            if current == target {
                let mut steps = Vec::new();
                let mut at = target;
                while at != origin {
                    let (parent, dir) = previous[at]?;
                    steps.push(dir);
                    if passable[at]?.opens {
                        steps.push(dir);
                    }
                    at = parent;
                }
                steps.reverse();
                return Some(Route {
                    steps,
                    moves: spent,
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
                let diagonal = next.x != pos.x && next.y != pos.y;
                let step = step_cost(start.cost, end.cost, diagonal);
                let door = if end.opens { open_cost } else { 0 };
                let new_cost = spent + u64::from(step) + u64::from(door);
                if new_cost < costs[index] {
                    costs[index] = new_cost;
                    previous[index] = Some((current, dir));
                    queue.push(Reverse((new_cost + estimate(next), new_cost, index)));
                }
            }
        }
        None
    }
}
