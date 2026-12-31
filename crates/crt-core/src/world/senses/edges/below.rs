//! Looking down across the border of an area. Whoever flies sees the ground
//! of the next area through its open air, as `map::build_seen_cache` does
//! without borders. Nothing here registers a visit, draws population or
//! enters the memory.
use std::sync::Arc;

use super::{super::openings, EdgeArea, EdgeSquare, SightPass, World, LAMP, PORTABLE};
use crate::{catalog::flags::TileFlags, world::gates, Cell, Map, MapLibrary, Opening, Point};

const OPEN_MASK: u64 = TileFlags::NO_FLOOR | TileFlags::Z_TRANSPARENT;

#[inline]
fn airy(cell: Cell<'_>) -> bool {
    cell.terrain.flag_bits.has(OPEN_MASK)
        || cell.furniture.is_some_and(|f| f.flag_bits.has(OPEN_MASK))
}

/// A square of a lower floor outside the active area. `at` counts from the
/// corner of the active area, and `opening.at` from its own.
pub struct EdgeOpening<'a> {
    pub at: [i16; 2],
    pub opening: Opening<'a>,
}

/// One floor of one area.
enum Level<'w, 'a> {
    Visited {
        id: &'w str,
        map: &'w Map<'a>,
        lights: Arc<Vec<super::Light>>,
        opaque: Vec<u32>,
    },
    Preview {
        area: Arc<EdgeArea>,
        palette: Vec<Cell<'a>>,
    },
    /// Nothing but open air, which needs no drawing.
    Air(Cell<'a>),
    Unknown,
}

impl<'a> Level<'_, 'a> {
    fn cell(&self, p: Point) -> Option<Cell<'a>> {
        match self {
            Self::Visited { map, .. } => map.at(p),
            Self::Preview { area, palette } => {
                let i = usize::from(p.y) * usize::from(area.width) + usize::from(p.x);
                area.cells
                    .get(i)
                    .and_then(|&c| palette.get(usize::from(c)))
                    .copied()
            }
            Self::Air(cell) => Some(*cell),
            Self::Unknown => None,
        }
    }

    fn light(&self, p: Point) -> Option<super::Light> {
        match self {
            Self::Visited { map, lights, .. } => lights.get(super::index(map, p) as usize).copied(),
            Self::Preview { area, .. } => {
                let i = usize::from(p.y) * usize::from(area.width) + usize::from(p.x);
                area.lights.get(i).copied()
            }
            // Nobody looks at the air itself.
            Self::Air(_) | Self::Unknown => None,
        }
    }
}

/// The floors of the active area and of its eight neighbors, from the eyes
/// down to the ground.
struct Shaft<'w, 'a> {
    world: &'w World<'a>,
    size: [i16; 2],
    /// By area, row by row, and then by depth. `None` until a ray needs it.
    columns: [Option<Vec<Level<'w, 'a>>>; 9],
}

impl<'w, 'a> Shaft<'w, 'a> {
    /// The area of a square and the place in it.
    fn place(&self, [x, y]: [i16; 2]) -> Option<(usize, Point)> {
        let [w, h] = self.size;
        let area = [x.div_euclid(w) + 1, y.div_euclid(h) + 1];
        if area.iter().any(|a| !(0..3).contains(a)) {
            return None;
        }
        let p = Point {
            x: x.rem_euclid(w) as u16,
            y: y.rem_euclid(h) as u16,
        };
        Some((area[1] as usize * 3 + area[0] as usize, p))
    }

    fn dig(&mut self, area: usize, maps: &MapLibrary) {
        if self.columns[area].is_some() {
            return;
        }
        let world = self.world;
        let origin = world.map().native.as_ref().map(|n| n.origin);
        let levels = origin.map_or_else(Vec::new, |[x, y, z]| {
            let dx = (area % 3) as i32 - 1;
            let dy = (area / 3) as i32 - 1;
            let [x, y] = [
                x + dx * i32::from(self.size[0]),
                y + dy * i32::from(self.size[1]),
            ];
            (0..=z)
                .rev()
                .map(|z| Self::level(world, [x, y, z], maps))
                .collect()
        });
        self.columns[area] = Some(levels);
    }

    fn level(world: &'w World<'a>, origin: [i32; 3], maps: &MapLibrary) -> Level<'w, 'a> {
        let at_origin = |map: &Map<'_>| map.native.as_ref().is_some_and(|n| n.origin == origin);
        let active = at_origin(&world.map).then(|| (world.active_zone(), &world.map));
        let visited = active.or_else(|| {
            let mut parked = world.zones.parked.iter();
            parked
                .find(|(_, area)| at_origin(&area.map))
                .map(|(id, area)| (id.as_str(), &area.map))
        });
        if let (Some((id, map)), Some(source)) = (visited, &world.unsaved) {
            let optics = world.optics();
            // Nobody asks how bright the air around the eyes is.
            let lights = if origin[2] == i32::from(world.elevation()) {
                Arc::default()
            } else {
                source
                    .previews
                    .parked_lights(origin, map, optics, world.elevation())
            };
            let opaque = world.environment.as_ref().map_or_else(Vec::new, |env| {
                env.opaque_cells(id, id == world.active_zone(), map)
            });
            return Level::Visited {
                id,
                map,
                lights,
                opaque,
            };
        }
        let data = world.map.catalog();
        if let Some(terrain) = data.terrain("t_open_air").filter(|_| world.all_air(origin)) {
            return Level::Air(Cell {
                terrain,
                furniture: None,
            });
        }
        world
            .scenario_preview(maps, origin)
            .map_or(Level::Unknown, |area| {
                let palette = area
                    .palette
                    .iter()
                    .filter_map(|(t, f)| {
                        Some(Cell {
                            terrain: data.terrain(t)?,
                            furniture: f.as_deref().and_then(|id| data.furniture(id)),
                        })
                    })
                    .collect();
                Level::Preview { area, palette }
            })
    }

    fn at(&self, at: [i16; 2], depth: usize) -> Option<(&Level<'w, 'a>, Point)> {
        let (area, p) = self.place(at)?;
        Some((self.columns[area].as_ref()?.get(depth)?, p))
    }

    fn open(&self, at: [i16; 2], depth: usize) -> bool {
        let cell = |depth| self.at(at, depth).and_then(|(level, p)| level.cell(p));
        cell(depth).is_some_and(airy)
            && !cell(depth + 1)
                .and_then(|c| c.furniture)
                .is_some_and(|f| f.flag_bits.has(TileFlags::SUN_ROOF_ABOVE))
    }

    fn clear(&self, at: [i16; 2], depth: usize) -> bool {
        self.at(at, depth).is_some_and(|(level, p)| {
            level.cell(p).is_some_and(Cell::transparent)
                && match level {
                    Level::Visited { map, opaque, .. } if !opaque.is_empty() => {
                        opaque.binary_search(&super::index(map, p)).is_err()
                    }
                    _ => true,
                }
        })
    }

    /// `openings::clear_down` in coordinates that can be negative.
    fn sees(&self, from: [i16; 2], to: [i16; 2], depth: usize) -> bool {
        let [dx, dy] = [0, 1].map(|i| f32::from(to[i]) - f32::from(from[i]));
        let point = |t: f32| {
            [
                (f32::from(from[0]) + dx * t).round() as i16,
                (f32::from(from[1]) + dy * t).round() as i16,
            ]
        };
        let floors = depth as f32;
        let holes = (0..depth).all(|level| {
            let t = (level as f32 + 0.5) / floors;
            self.open(point(t), level)
        });
        let total = dx.abs().max(dy.abs()).max(openings::LEVEL_SCALE * floors);
        holes
            && (1..total as u32).all(|step| {
                let t = step as f32 / total;
                let level = ((floors * t - 0.5).ceil().max(0.) as usize).min(depth);
                let at = point(t);
                at == to || self.clear(at, level)
            })
    }
}

impl<'a> World<'a> {
    pub(in crate::world) fn edge_openings_at(
        &self,
        pass: &SightPass,
        maps: &MapLibrary,
        edges: &[EdgeSquare<'a>],
    ) -> Vec<EdgeOpening<'a>> {
        if self.elevation() <= 0
            || !self.in_wave(gates::V_FLIGHT)
            || !self.in_wave(gates::W_OPEN_VIEW)
            || self.peeked_edge().is_some()
        {
            return Vec::new();
        }
        let ground = usize::from(self.elevation().unsigned_abs());
        let mut shaft = Shaft {
            world: self,
            size: [self.map.width() as i16, self.map.height() as i16],
            columns: Default::default(),
        };
        let eyes = [pass.player.x as i16, pass.player.y as i16];
        let blind = pass.sight.blinded || pass.blindfold;
        let own = pass.sight.own;
        let lamp = if self.light_on() { own.max(LAMP) } else { own };
        let weather = self.weather().map_or(1., |w| w.sight_penalty);
        let mut found = Vec::new();
        for square in edges {
            let EdgeSquare::Shown { at, cell, .. } = *square else {
                continue;
            };
            let Some((area, p)) = shaft.place(at).filter(|_| airy(cell)) else {
                continue;
            };
            // A line leaves the active area and crosses at most one more.
            for x in [eyes[0], at[0]] {
                for y in [eyes[1], at[1]] {
                    if let Some((area, _)) = shaft.place([x, y]) {
                        shaft.dig(area, maps);
                    }
                }
            }
            let depth = (0..ground).find(|&d| !shaft.open(at, d)).unwrap_or(ground);
            if depth == 0 || shaft.open(at, depth) || !shaft.sees(eyes, at, depth) {
                continue;
            }
            let Some(level) = shaft.columns[area].as_ref().and_then(|c| c.get(depth)) else {
                continue;
            };
            let (Some(cell), Some(lit)) = (level.cell(p), level.light(p)) else {
                continue;
            };
            let gap = [0, 1].map(|i| at[i].abs_diff(eyes[i]));
            let distance = pass.shape.length(gap[0], gap[1]);
            let optics = self.optics();
            let light = lit
                .emitted
                .max(lit.sunlit(self.daylight(), pass.sun_up))
                .max(optics.lamp(lamp, distance, PORTABLE));
            let light = match (level, &self.environment) {
                (Level::Visited { id, map, .. }, Some(env)) => {
                    env.parked_light(id, map, p, pass.sight.glow, optics, |_| light)
                }
                _ => light,
            };
            if distance > pass.reach.near()
                && !pass.reach.covers(light, f32::from(distance) * weather)
            {
                continue;
            }
            let opening = match level {
                Level::Visited { id, map, .. } => self.look_down(
                    id,
                    map,
                    p,
                    depth as u8,
                    openings::Glance {
                        near: gap.iter().all(|&g| g <= 1),
                        distance,
                        light,
                        blind,
                    },
                ),
                _ => Some(Opening {
                    at: p,
                    depth: depth as u8,
                    cell,
                    items: Vec::new(),
                    monster: None,
                    resident: None,
                    corpses: Vec::new(),
                    vehicle: None,
                }),
            };
            found.extend(opening.map(|opening| EdgeOpening { at, opening }));
        }
        found
    }
}
