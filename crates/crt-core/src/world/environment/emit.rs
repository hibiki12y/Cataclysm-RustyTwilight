//! BN `map::emit_field` and `propagate_field`, and the furniture with the
//! `EMITTER` flag that puffs every ten seconds (`game::world_tick`).

use std::{
    cmp::Reverse,
    collections::{BTreeSet, BinaryHeap},
};

use super::{index, point, World, SECOND};
use crate::{
    random::Random,
    world::{gates, items::has_flag},
    Distance, Point,
};

/// BN's `10_seconds` between two puffs of a piece of furniture.
const PERIOD: u64 = 10;
/// The neighbors in BN's order.
const AROUND: [(i32, i32); 8] = [
    (-1, 0),
    (1, 0),
    (0, -1),
    (0, 1),
    (1, -1),
    (-1, 1),
    (-1, -1),
    (1, 1),
];

/// What a puff needs to know about the map.
trait Room {
    fn intensity(&self, p: Point) -> u8;
    fn raise(&mut self, p: Point, by: u8);
    /// Whether the puff may pass into this square.
    fn open(&self, p: Point) -> bool;
}

fn distance(shape: Distance, a: Point, b: Point) -> u32 {
    let dx = u32::from(a.x.abs_diff(b.x));
    let dy = u32::from(a.y.abs_diff(b.y));
    match shape {
        // BN's rl_dist rounds the euclidean length.
        Distance::Circular => f64::from(dx * dx + dy * dy).sqrt().round() as u32,
        Distance::Square => dx.max(dy),
    }
}

/// Spread `amount` intensity levels from `center`, the nearest squares first.
/// Squares that hold the same intensity share a round. A square at `max`
/// still costs one level, so a puff in a full room fades at its edge.
fn flood(
    room: &mut impl Room,
    center: Point,
    amount: u32,
    max: u8,
    shape: Distance,
    rng: &mut Random,
) {
    let mut left = amount;
    let mut order = 0u64;
    let mut open = BinaryHeap::from([Reverse((0, order, center.x, center.y))]);
    let mut closed = BTreeSet::new();
    while left > 0 {
        let Some(Reverse((_, _, x, y))) = open.pop() else {
            return;
        };
        let first = Point { x, y };
        if closed.contains(&(x, y)) {
            continue;
        }
        let level = room.intensity(first);
        let mut front = vec![first];
        while let Some(&Reverse((_, _, x, y))) = open.peek() {
            if room.intensity(Point { x, y }) != level {
                break;
            }
            open.pop();
            if !closed.contains(&(x, y)) {
                front.push(Point { x, y });
            }
        }
        let share = (left / front.len() as u32).max(1);
        while !front.is_empty() {
            let p = front.remove(rng.below(front.len() as u64) as usize);
            closed.insert((p.x, p.y));
            let here = room.intensity(p);
            if here < max {
                let bonus = u32::from(max - here).min(share).min(left);
                room.raise(p, bonus as u8);
                left -= bonus;
            } else {
                left -= 1;
            }
            if left == 0 {
                return;
            }
            for (dx, dy) in AROUND {
                let (Ok(x), Ok(y)) = (
                    u16::try_from(i32::from(p.x) + dx),
                    u16::try_from(i32::from(p.y) + dy),
                ) else {
                    continue;
                };
                let q = Point { x, y };
                if closed.contains(&(x, y)) {
                    continue;
                }
                if !room.open(q) {
                    closed.insert((x, y));
                    continue;
                }
                order += 1;
                open.push(Reverse((distance(shape, center, q), order, x, y)));
            }
        }
    }
}

/// One stream for each second, square and emission, so nothing is saved.
fn rolls(seed: u64, second: u64, tile: u32, id: &str) -> Random {
    let mut rng = Random(seed ^ 0x656d_6974_5f70_7566);
    let name = id
        .bytes()
        .fold(0u64, |n, b| n.wrapping_mul(0x0100_0000_01b3) ^ u64::from(b));
    for part in [second, u64::from(tile), name] {
        rng = Random(rng.next() ^ part);
    }
    rng
}

struct Air<'w, 'a> {
    world: &'w mut World<'a>,
    kind: crate::FieldKind,
    gas: bool,
}

impl Room for Air<'_, '_> {
    fn intensity(&self, p: Point) -> u8 {
        self.world.field_at(p, self.kind)
    }

    fn raise(&mut self, p: Point, by: u8) {
        let world = &mut *self.world;
        let e = world.environment.as_mut().expect("environment");
        e.here.pour(&world.map, p, self.kind, by);
    }

    fn open(&self, p: Point) -> bool {
        self.world.map.at(p).is_some_and(|cell| {
            cell.move_cost().is_some() && !self.world.vehicle_obstacle(p)
                || self.gas && has_flag(cell, "PERMEABLE")
        })
    }
}

impl World<'_> {
    /// One turn of the BN emission `id` at `p`. `mul` scales its chance, and a
    /// chance over 100 percent scales its quantity. Furniture, monsters and
    /// vehicle parts share this.
    pub fn emit_field(&mut self, p: Point, id: &str, mul: f32) {
        let second = self.elapsed_moves / SECOND;
        self.emit_field_at(p, id, mul, second);
    }

    /// As [`World::emit_field`], seeded with an explicit elapsed `second` so
    /// multi-second emitter ticks match 1-second steps.
    pub(in crate::world) fn emit_field_at(&mut self, p: Point, id: &str, mul: f32, second: u64) {
        if !self.in_wave(gates::W_EMIT) || self.map.at(p).is_none() {
            return;
        }
        let Some(emission) = self.map.catalog().emission(id) else {
            return;
        };
        let Some(e) = &self.environment else {
            return;
        };
        let mut rng = rolls(e.seed, second, index(&self.map, p), id);
        self.puff(p, emission, mul, &mut rng);
    }

    fn puff(&mut self, p: Point, emission: crate::catalog::Emission, mul: f32, rng: &mut Random) {
        let chance = emission.chance as f32 * mul;
        // True with probability `x`.
        let below = |rng: &mut Random, x: f32| (rng.below(1_000_000) as f32) < x * 1_000_000.;
        if !below(rng, chance / 100.) {
            return;
        }
        let amount = if chance > 100. {
            let scaled = emission.qty as f32 * chance / 100.;
            scaled as u32 + u32::from(below(rng, scaled.fract()))
        } else {
            emission.qty
        };
        let rules = &self.map.catalog().climate.fields[&emission.field];
        let (gas, shape) = (rules.nature.gas, self.distance);
        let mut air = Air {
            world: self,
            kind: emission.field,
            gas,
        };
        flood(&mut air, p, amount, emission.intensity, shape, rng);
        self.invalidate_visibility();
    }

    /// The furniture of the active floor that puffs between `start` and now.
    pub(super) fn vents(&mut self, start: u64) -> Vec<Point> {
        let Some(e) = &self.environment else {
            return Vec::new();
        };
        if !self.in_wave(gates::W_EMIT)
            || e.calendar
                .ticks_between(start / SECOND * SECOND, self.elapsed_moves, PERIOD)
                == 0
        {
            return Vec::new();
        }
        let epoch = self.map.topology_epoch();
        let active = self.active_zone();
        if let Some((_, _, cached)) = e
            .vents_cache
            .as_ref()
            .filter(|(ep, zone, _)| *ep == epoch && zone.as_str() == active)
        {
            return cached.clone();
        }
        let active = active.to_owned();
        let tiles = u32::from(self.map.width()) * u32::from(self.map.height());
        let found: Vec<Point> = (0..tiles)
            .map(|i| point(&self.map, i))
            .filter(|&p| {
                self.map
                    .at(p)
                    .and_then(|cell| cell.furniture)
                    .is_some_and(|f| !f.emissions.is_empty() && f.flags.contains("EMITTER"))
            })
            .collect();
        if let Some(e) = &mut self.environment {
            e.vents_cache = Some((epoch, active, found.clone()));
        }
        found
    }

    /// The seconds after `previous` to stop at: `tick`, or an earlier puff.
    pub(super) fn before_puff(&self, vents: &[Point], previous: u64, tick: u64) -> u64 {
        let Some(e) = self.environment.as_ref().filter(|_| !vents.is_empty()) else {
            return tick;
        };
        e.calendar
            .next_tick(previous * SECOND, PERIOD)
            .map_or(tick, |moves| {
                tick.min(moves.div_ceil(SECOND).max(previous + 1))
            })
    }

    /// Let the furniture puff if the second `tick` ends a period.
    pub(super) fn vent_furniture(&mut self, vents: &[Point], tick: u64) {
        let Some(e) = self.environment.as_ref().filter(|_| !vents.is_empty()) else {
            return;
        };
        if e.calendar
            .ticks_between((tick - 1) * SECOND, tick * SECOND, PERIOD)
            == 0
        {
            return;
        }
        let seed = e.seed;
        let data = self.map.catalog();
        for &p in vents {
            // A fire or a switch may have changed the square.
            let Some(furniture) = self.map.at(p).and_then(|cell| cell.furniture) else {
                continue;
            };
            if !furniture.flags.contains("EMITTER") {
                continue;
            }
            for id in &furniture.emissions {
                if let Some(emission) = data.emission(id) {
                    let mut rng = rolls(seed, tick, index(&self.map, p), id);
                    self.puff(p, emission, 1., &mut rng);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    /// A square room of `size` with walls outside it.
    struct Grid {
        size: u16,
        wall: Vec<(u16, u16)>,
        air: BTreeMap<(u16, u16), u8>,
    }

    impl Room for Grid {
        fn intensity(&self, p: Point) -> u8 {
            self.air.get(&(p.x, p.y)).copied().unwrap_or(0)
        }
        fn raise(&mut self, p: Point, by: u8) {
            *self.air.entry((p.x, p.y)).or_default() += by;
        }
        fn open(&self, p: Point) -> bool {
            p.x < self.size && p.y < self.size && !self.wall.contains(&(p.x, p.y))
        }
    }

    fn puff(wall: &[(u16, u16)], size: u16, amount: u32, max: u8) -> Grid {
        let mut grid = Grid {
            size,
            wall: wall.to_vec(),
            air: BTreeMap::new(),
        };
        let center = Point {
            x: size / 2,
            y: size / 2,
        };
        flood(
            &mut grid,
            center,
            amount,
            max,
            Distance::Circular,
            &mut Random(7),
        );
        grid
    }

    /// BN hands `max(1, amount / front)` to each square of a front, up to
    /// the limit. So 3 levels stay on the center, 6 also fill one of its
    /// neighbors, and every level is placed while there is room.
    #[test]
    fn a_puff_fills_the_nearest_squares_first() {
        assert_eq!(puff(&[], 9, 3, 3).air, BTreeMap::from([((4, 4), 3)]));
        let six = puff(&[], 9, 6, 3);
        assert_eq!(six.air[&(4, 4)], 3);
        assert_eq!(six.air.values().map(|&n| u32::from(n)).sum::<u32>(), 6);
        for &(x, y) in six.air.keys() {
            assert!(x.abs_diff(4) <= 1 && y.abs_diff(4) <= 1);
        }
        let many = puff(&[], 9, 50, 3);
        assert_eq!(many.air.values().map(|&n| u32::from(n)).sum::<u32>(), 50);
        assert!(many.air.values().all(|&n| n <= 3));
    }

    /// A wall stops the puff. In a sealed cell the levels that do not fit are
    /// lost, one for each visit of a full square.
    #[test]
    fn walls_hold_a_puff_in() {
        let ring: Vec<_> = AROUND
            .iter()
            .map(|&(dx, dy)| ((4 + dx) as u16, (4 + dy) as u16))
            .collect();
        assert_eq!(puff(&ring, 9, 75, 3).air, BTreeMap::from([((4, 4), 3)]));
    }

    /// BN's `rl_dist` rounds the euclidean length, or takes the longer side
    /// without the circular distance option.
    #[test]
    fn distances_follow_the_option() {
        let (a, b) = (Point { x: 0, y: 0 }, Point { x: 2, y: 2 });
        assert_eq!(distance(Distance::Circular, a, b), 3);
        assert_eq!(distance(Distance::Square, a, b), 2);
    }
}
