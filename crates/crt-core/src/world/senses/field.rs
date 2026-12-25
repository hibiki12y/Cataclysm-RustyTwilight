//! Local propagation. Sound can cross a closed door with attenuation.
//! A scent needs a path and cannot pass a sealed diagonal corner.

use super::{distance, index, points, square};
use crate::{world::items::has_flag, Direction, Map, Point};

#[derive(Clone, Copy)]
pub(super) enum Signal {
    Sound,
    Scent,
}

/// A signal has a byte-sized intensity. Store only the clamped bounding box
/// that can carry non-zero values in the active area. Parked areas keep just
/// the sources and their ages.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(super) struct Field {
    x0: u16,
    y0: u16,
    width: u16,
    height: u16,
    values: Vec<u8>,
}

impl Field {
    pub(super) fn get(&self, p: &Point) -> Option<&u8> {
        if p.x < self.x0 || p.y < self.y0 {
            return None;
        }
        let lx = p.x - self.x0;
        let ly = p.y - self.y0;
        if lx >= self.width || ly >= self.height {
            return None;
        }
        let pos = usize::from(ly) * usize::from(self.width) + usize::from(lx);
        self.values.get(pos).filter(|&&v| v != 0)
    }
}

impl Signal {
    fn min_loss(self) -> u16 {
        match self {
            Self::Sound => 3,
            Self::Scent => 26,
        }
    }

    fn loss(self, map: &Map<'_>, from: Point, p: Point) -> Option<u8> {
        let cell = map.at(p)?;
        match self {
            Self::Sound => {
                let obstacle = if cell.move_cost().is_none() {
                    if cell.terrain.open.is_some() || cell.transparent() {
                        10
                    } else {
                        24
                    }
                } else {
                    0
                };
                Some(obstacle + if from.x != p.x && from.y != p.y { 4 } else { 3 })
            }
            Self::Scent => {
                cell.move_cost()?;
                if from.x != p.x && from.y != p.y {
                    let across =
                        |x, y| map.at(Point { x, y }).and_then(|c| c.move_cost()).is_some();
                    if !across(p.x, from.y) && !across(from.x, p.y) {
                        return None;
                    }
                }
                Some(if has_flag(cell, "REDUCE_SCENT") {
                    52
                } else {
                    26
                })
            }
        }
    }

    /// Keep the strongest path to each square. Strictly positive losses
    /// bound the flood inside a tight bounding box around the sources.
    pub(super) fn spread(
        self,
        map: &Map<'_>,
        sources: impl IntoIterator<Item = (Point, u8)>,
    ) -> Field {
        let map_w = map.width();
        let map_h = map.height();
        if map_w == 0 || map_h == 0 {
            return Field::default();
        }
        let mut seeds = Vec::new();
        let mut min_x = u16::MAX;
        let mut min_y = u16::MAX;
        let mut max_x = 0u16;
        let mut max_y = 0u16;
        let mut strongest = 0u8;
        for (p, strength) in sources {
            if strength == 0 || p.x >= map_w || p.y >= map_h {
                continue;
            }
            min_x = min_x.min(p.x);
            min_y = min_y.min(p.y);
            max_x = max_x.max(p.x);
            max_y = max_y.max(p.y);
            strongest = strongest.max(strength);
            seeds.push((p, strength));
        }
        if strongest == 0 {
            return Field::default();
        }
        let radius = u16::from(strongest.saturating_sub(1)) / self.min_loss();
        let x0 = min_x.saturating_sub(radius);
        let y0 = min_y.saturating_sub(radius);
        let x1 = max_x.saturating_add(radius).min(map_w - 1);
        let y1 = max_y.saturating_add(radius).min(map_h - 1);
        let width = x1 - x0 + 1;
        let height = y1 - y0 + 1;
        let mut field = Field {
            x0,
            y0,
            width,
            height,
            values: vec![0; usize::from(width) * usize::from(height)],
        };
        let slot = |p: Point| usize::from(p.y - y0) * usize::from(width) + usize::from(p.x - x0);
        // Process equal strengths together, from strongest to weakest.
        // Every edge costs at least three, so no later path can improve
        // the square being expanded and a stale entry can be discarded.
        let mut pending: [Vec<Point>; 256] = std::array::from_fn(|_| Vec::new());
        for (p, strength) in seeds {
            let level = &mut field.values[slot(p)];
            if strength > *level {
                *level = strength;
                pending[usize::from(strength)].push(p);
            }
        }
        for value in (1..=strongest).rev() {
            while let Some(p) = pending[usize::from(value)].pop() {
                if field.values[slot(p)] != value {
                    continue;
                }
                for dir in Direction::ALL {
                    let Some(next) = p.neighbor(dir) else {
                        continue;
                    };
                    if next.x < x0 || next.x > x1 || next.y < y0 || next.y > y1 {
                        continue;
                    }
                    let best = &mut field.values[slot(next)];
                    if *best >= value {
                        continue;
                    }
                    let Some(loss) = self.loss(map, p, next) else {
                        continue;
                    };
                    let next_value = value.saturating_sub(loss);
                    if next_value > *best {
                        *best = next_value;
                        pending[usize::from(next_value)].push(next);
                    }
                }
            }
        }
        field
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(super) struct Light {
    /// Percent of incident daylight reaching this tile.
    pub(super) sky: u8,
    pub(super) emitted: u8,
    pub(super) transparent: bool,
}

/// Scan the map once when entering. Daylight pushes outward only from
/// exposed transparent tiles (zero work underground). Fixed sources and
/// sunlight both need line of sight.
pub(super) fn lighting(map: &Map<'_>) -> (Vec<Light>, Vec<(Point, u16)>) {
    let exposed: Vec<_> = points(map).map(|p| map.admits_daylight(p)).collect();
    let mut output = vec![Light::default(); exposed.len()];
    let mut emitters = Vec::new();
    for p in points(map) {
        let cell = map.at(p).expect("map tile");
        let i = index(map, p) as usize;
        output[i].transparent = cell.transparent();
        if exposed[i] {
            output[i].sky = 100;
            if output[i].transparent {
                for q in square(map, p, 4) {
                    let qi = index(map, q) as usize;
                    if exposed[qi] {
                        continue;
                    }
                    let value = 100 - distance(p, q) as u8 * 20;
                    if value > output[qi].sky && map.sees(p, q) {
                        output[qi].sky = value;
                    }
                }
            }
        }
        let power = cell
            .terrain
            .light_emitted
            .max(cell.furniture.map_or(0, |f| f.light_emitted));
        if power == 0 {
            continue;
        }
        emitters.push((p, power));
        for q in square(map, p, 16) {
            let value = falloff(power, distance(p, q));
            let tile = &mut output[index(map, q) as usize];
            if value > tile.emitted && map.sees(p, q) {
                tile.emitted = value;
            }
        }
    }
    (output, emitters)
}

/// Incrementally update `lights` after a door at `door` toggles transparency
/// or daylight exposure, preserving bit-identical output with [`lighting`].
pub(super) fn update_door_lighting(
    lights: &mut [Light],
    emitters: &[(Point, u16)],
    map: &Map<'_>,
    door: Point,
) {
    let Some(cell) = map.at(door) else { return };
    lights[index(map, door) as usize].transparent = cell.transparent();

    let sky_x0 = door.x.saturating_sub(4);
    let sky_y0 = door.y.saturating_sub(4);
    let sky_x1 = door.x.saturating_add(4).min(map.width() - 1);
    let sky_y1 = door.y.saturating_add(4).min(map.height() - 1);
    let in_sky = |q: Point| q.x >= sky_x0 && q.x <= sky_x1 && q.y >= sky_y0 && q.y <= sky_y1;

    for q in square(map, door, 4) {
        let qi = index(map, q) as usize;
        lights[qi].sky = if map.admits_daylight(q) { 100 } else { 0 };
    }
    for p in square(map, door, 8) {
        let pi = index(map, p) as usize;
        if lights[pi].sky == 100 && lights[pi].transparent {
            for q in square(map, p, 4) {
                if !in_sky(q) {
                    continue;
                }
                let qi = index(map, q) as usize;
                let value = 100 - distance(p, q) as u8 * 20;
                if value > lights[qi].sky && map.sees(p, q) {
                    lights[qi].sky = value;
                }
            }
        }
    }

    let em_x0 = door.x.saturating_sub(16);
    let em_y0 = door.y.saturating_sub(16);
    let em_x1 = door.x.saturating_add(16).min(map.width() - 1);
    let em_y1 = door.y.saturating_add(16).min(map.height() - 1);
    let in_em = |q: Point| q.x >= em_x0 && q.x <= em_x1 && q.y >= em_y0 && q.y <= em_y1;

    for q in square(map, door, 16) {
        lights[index(map, q) as usize].emitted = 0;
    }
    for &(src, power) in emitters {
        if distance(src, door) > 32 {
            continue;
        }
        for q in square(map, src, 16) {
            if !in_em(q) {
                continue;
            }
            let value = falloff(power, distance(src, q));
            let tile = &mut lights[index(map, q) as usize];
            if value > tile.emitted && map.sees(src, q) {
                tile.emitted = value;
            }
        }
    }
}

/// Bound the local radius and attenuate point sources by distance squared.
pub(super) fn falloff(power: u16, range: u16) -> u8 {
    (u32::from(power) * 4 / (4 + u32::from(range).pow(2))).min(255) as u8
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{catalog::checkout::data, MapSpec};
    use serde_json::json;

    fn naive_spread(
        signal: Signal,
        map: &Map<'_>,
        sources: impl IntoIterator<Item = (Point, u8)>,
    ) -> Vec<u8> {
        let mut values = vec![0u8; usize::from(map.width()) * usize::from(map.height())];
        let mut pending: [Vec<Point>; 256] = std::array::from_fn(|_| Vec::new());
        let mut strongest = 0;
        for (p, strength) in sources {
            let level = &mut values[index(map, p) as usize];
            if strength > *level {
                *level = strength;
                pending[usize::from(strength)].push(p);
                strongest = strongest.max(strength);
            }
        }
        for value in (1..=strongest).rev() {
            while let Some(p) = pending[usize::from(value)].pop() {
                if values[index(map, p) as usize] != value {
                    continue;
                }
                for dir in Direction::ALL {
                    let Some(next) = p.neighbor(dir) else {
                        continue;
                    };
                    if next.x >= map.width() || next.y >= map.height() {
                        continue;
                    }
                    let best = &mut values[index(map, next) as usize];
                    if *best >= value {
                        continue;
                    }
                    let Some(loss) = signal.loss(map, p, next) else {
                        continue;
                    };
                    let next_value = value.saturating_sub(loss);
                    if next_value > *best {
                        *best = next_value;
                        pending[usize::from(next_value)].push(next);
                    }
                }
            }
        }
        values
    }

    fn naive_lighting(map: &Map<'_>) -> Vec<Light> {
        let exposed: Vec<_> = points(map).map(|p| map.admits_daylight(p)).collect();
        let mut output = vec![Light::default(); exposed.len()];
        for p in points(map) {
            let cell = map.at(p).expect("map tile");
            let i = index(map, p) as usize;
            output[i].transparent = cell.transparent();
            if exposed[i] {
                output[i].sky = 100;
            } else {
                for q in square(map, p, 4) {
                    let value = 100 - distance(p, q) as u8 * 20;
                    if value > output[i].sky
                        && exposed[index(map, q) as usize]
                        && map.at(q).is_some_and(|c| c.transparent())
                        && map.sees(q, p)
                    {
                        output[i].sky = value;
                    }
                }
            }
            let power = cell
                .terrain
                .light_emitted
                .max(cell.furniture.map_or(0, |f| f.light_emitted));
            if power == 0 {
                continue;
            }
            for q in square(map, p, 16) {
                let value = falloff(power, distance(p, q));
                let tile = &mut output[index(map, q) as usize];
                if value > tile.emitted && map.sees(p, q) {
                    tile.emitted = value;
                }
            }
        }
        output
    }

    /// What: bounded `Signal::spread`, inverted `lighting`, and incremental
    /// `update_door_lighting` match full-map naive computation on every tile.
    /// Why: `[SAFE-8]` must preserve exact scent, sound, and light values.
    #[test]
    fn bounded_spread_and_door_lighting_match_naive() {
        let spec: MapSpec = serde_json::from_value(json!({
            "rows": [
                "oooooooooooooooooooo",
                "o.#####........#####",
                "o.#...#..L.....#...#",
                "o.#...+........+...#",
                "o.#...#........#...#",
                "o.#####........#####",
                "o...................",
                "o...................",
            ],
            "fill_ter": "t_floor",
            "terrain": {
                "o": "t_pavement",
                "#": "t_wall",
                "+": "t_door_c",
                "L": "t_lava"
            }
        }))
        .unwrap();
        let mut map = spec.build(data()).unwrap();
        let seeds = [
            (Point { x: 2, y: 3 }, 255u8),
            (Point { x: 10, y: 4 }, 180),
            (Point { x: 19, y: 7 }, 0),
        ];
        for signal in [Signal::Scent, Signal::Sound] {
            let fast = signal.spread(&map, seeds);
            let want = naive_spread(signal, &map, seeds);
            for p in points(&map) {
                let got = fast.get(&p).copied().unwrap_or(0);
                assert_eq!(got, want[index(&map, p) as usize], "{p:?}");
            }
        }
        let empty = Signal::Scent.spread(&map, []);
        assert_eq!(empty.get(&Point { x: 0, y: 0 }), None);

        let (mut lights, emitters) = lighting(&map);
        assert_eq!(lights, naive_lighting(&map));
        let door = Point { x: 6, y: 3 };
        assert!(map.change_door(door, true));
        update_door_lighting(&mut lights, &emitters, &map, door);
        assert_eq!(lights, naive_lighting(&map));
        assert!(map.change_door(door, false));
        update_door_lighting(&mut lights, &emitters, &map, door);
        assert_eq!(lights, naive_lighting(&map));

        map.bury();
        let (mut under, under_emitters) = lighting(&map);
        assert_eq!(under, naive_lighting(&map));
        assert!(map.change_door(door, true));
        update_door_lighting(&mut under, &under_emitters, &map, door);
        assert_eq!(under, naive_lighting(&map));
    }
}
