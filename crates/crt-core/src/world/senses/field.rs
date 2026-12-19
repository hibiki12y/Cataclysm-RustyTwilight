//! Local propagation. Sound can cross a closed door with attenuation.
//! A scent needs a path and cannot pass a sealed diagonal corner.

use super::{distance, index, points, square};
use crate::{world::items::has_flag, Direction, Map, Point};

#[derive(Clone, Copy)]
pub(super) enum Signal {
    Sound,
    Scent,
}

/// A signal has a byte-sized intensity. Store a dense field for the
/// active area only. Parked areas keep just the sources and their ages.
#[derive(Clone, Debug, Default)]
pub(super) struct Field {
    width: u16,
    values: Vec<u8>,
}

impl Field {
    pub(super) fn get(&self, p: &Point) -> Option<&u8> {
        if p.x >= self.width {
            return None;
        }
        let pos = usize::from(p.y) * usize::from(self.width) + usize::from(p.x);
        self.values.get(pos).filter(|&&v| v != 0)
    }
}

impl Signal {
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
    /// bound the flood even in a very large open area.
    pub(super) fn spread(
        self,
        map: &Map<'_>,
        sources: impl IntoIterator<Item = (Point, u8)>,
    ) -> Field {
        let mut field = Field {
            width: map.width(),
            values: vec![0; usize::from(map.width()) * usize::from(map.height())],
        };
        // Process equal strengths together, from strongest to weakest.
        // Every edge costs at least three, so no later path can improve
        // the square being expanded and a stale entry can be discarded.
        let mut pending: [Vec<Point>; 256] = std::array::from_fn(|_| Vec::new());
        let mut strongest = 0;
        for (p, strength) in sources {
            let level = &mut field.values[index(map, p) as usize];
            if strength > *level {
                *level = strength;
                pending[usize::from(strength)].push(p);
                strongest = strongest.max(strength);
            }
        }
        for value in (1..=strongest).rev() {
            while let Some(p) = pending[usize::from(value)].pop() {
                if field.values[index(map, p) as usize] != value {
                    continue;
                }
                for dir in Direction::ALL {
                    let Some(next) = p.neighbor(dir) else {
                        continue;
                    };
                    if next.x >= map.width() || next.y >= map.height() {
                        continue;
                    }
                    let best = &mut field.values[index(map, next) as usize];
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

#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Light {
    /// Percent of incident daylight reaching this tile.
    pub(super) sky: u8,
    pub(super) emitted: u8,
    pub(super) transparent: bool,
}

/// Scan the map once when entering or changing a door. Daylight can travel
/// four squares under a roof. Fixed sources and sunlight both need line of sight.
pub(super) fn lighting(map: &Map<'_>) -> Vec<Light> {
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

/// Bound the local radius and attenuate point sources by distance squared.
pub(super) fn falloff(power: u16, range: u16) -> u8 {
    (u32::from(power) * 4 / (4 + u32::from(range).pow(2))).min(255) as u8
}
