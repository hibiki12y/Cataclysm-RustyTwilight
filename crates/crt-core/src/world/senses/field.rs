//! Local propagation. Sound can cross a closed door with attenuation.
//! A scent needs a path and cannot pass a sealed diagonal corner.

use super::{
    daylight::{self, Optics},
    distance, index, points, square,
};
use crate::{world::items::has_flag, Distance, Map, Point};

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

/// Per-tile extra sound attenuation (e.g. closed vehicle bulkheads and doors)
/// stored over the tight bounding box of tiles with non-zero loss.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(super) struct SoundOverlay {
    x0: u16,
    y0: u16,
    width: u16,
    height: u16,
    loss: Vec<u8>,
}

impl SoundOverlay {
    pub(super) fn from_tiles(tiles: impl IntoIterator<Item = (Point, u8)>) -> Option<Self> {
        let mut min_x = u16::MAX;
        let mut min_y = u16::MAX;
        let mut max_x = 0u16;
        let mut max_y = 0u16;
        let mut items = Vec::new();
        for (p, v) in tiles {
            if v == 0 {
                continue;
            }
            min_x = min_x.min(p.x);
            min_y = min_y.min(p.y);
            max_x = max_x.max(p.x);
            max_y = max_y.max(p.y);
            items.push((p, v));
        }
        if items.is_empty() {
            return None;
        }
        let width = max_x - min_x + 1;
        let height = max_y - min_y + 1;
        let mut loss = vec![0u8; usize::from(width) * usize::from(height)];
        for (p, v) in items {
            let idx = usize::from(p.y - min_y) * usize::from(width) + usize::from(p.x - min_x);
            loss[idx] = loss[idx].max(v);
        }
        Some(Self {
            x0: min_x,
            y0: min_y,
            width,
            height,
            loss,
        })
    }

    #[inline]
    pub(super) fn get(&self, p: Point) -> u8 {
        if p.x < self.x0 || p.y < self.y0 {
            return 0;
        }
        let lx = p.x - self.x0;
        let ly = p.y - self.y0;
        if lx >= self.width || ly >= self.height {
            return 0;
        }
        self.loss[usize::from(ly) * usize::from(self.width) + usize::from(lx)]
    }
}

/// Loss of a sound entering a square, including a step across a map edge.
pub(super) fn sound_obstacle(cell: crate::Cell<'_>) -> u8 {
    if cell.move_cost().is_some() {
        0
    } else if cell.terrain.open.is_some() || cell.transparent() {
        10
    } else {
        24
    }
}

impl Signal {
    fn min_loss(self) -> u16 {
        match self {
            Self::Sound => 3,
            Self::Scent => 26,
        }
    }

    #[cfg(test)]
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
        self.spread_with_loss(map, sources, None)
    }

    /// Like [`Self::spread`], adding an optional per-tile obstacle overlay
    /// (used for closed vehicle bulkheads and doors from `MONSTER_SHIPBOARD`).
    pub(super) fn spread_with_loss(
        self,
        map: &Map<'_>,
        sources: impl IntoIterator<Item = (Point, u8)>,
        overlay: Option<&SoundOverlay>,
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
        if matches!(self, Self::Scent) && width <= 30 && height <= 30 {
            let w = usize::from(width);
            let h = usize::from(height);
            let mut box32 = crt_kernel::ScentBox32 {
                active_rows: h as u8,
                ..Default::default()
            };
            for ly in 0..h {
                let y = y0 + ly as u16;
                for lx in 0..w {
                    let x = x0 + lx as u16;
                    if let Some(cell) = map.at(Point { x, y }).filter(|c| c.move_cost().is_some()) {
                        box32.pass[ly + 1][lx + 1] = 0xFF;
                        box32.loss[ly + 1][lx + 1] = if has_flag(cell, "REDUCE_SCENT") {
                            52
                        } else {
                            26
                        };
                    }
                }
            }
            for (p, strength) in seeds {
                let lx = usize::from(p.x - x0) + 1;
                let ly = usize::from(p.y - y0) + 1;
                box32.state[ly][lx] = box32.state[ly][lx].max(strength);
            }
            crt_kernel::spread_scent_box32(&mut box32);
            for ly in 0..h {
                let row = ly * w;
                field.values[row..row + w].copy_from_slice(&box32.state[ly + 1][1..=w]);
            }
            return field;
        }
        let w = usize::from(width);
        let h = usize::from(height);
        let mut costs = crt_kernel::SignalCostSoA::new(w, h);
        let mut state = crt_kernel::SignalStateSoA::new(w, h);
        let seal_diagonals = matches!(self, Self::Scent);
        for ly in 0..h {
            let y = y0 + ly as u16;
            let row = ly * w;
            for lx in 0..w {
                let x = x0 + lx as u16;
                let idx = row + lx;
                let Some(cell) = map.at(Point { x, y }) else {
                    continue;
                };
                match self {
                    Self::Sound => {
                        let terrain = sound_obstacle(cell);
                        let obstacle = match overlay {
                            Some(extra) => terrain.max(extra.get(Point { x, y })),
                            None => terrain,
                        };
                        costs.card_loss[idx] = obstacle + 3;
                        costs.diag_loss[idx] = obstacle + 4;
                        costs.pass[idx] = 0xFF;
                    }
                    Self::Scent => {
                        if cell.move_cost().is_some() {
                            let loss = if has_flag(cell, "REDUCE_SCENT") {
                                52
                            } else {
                                26
                            };
                            costs.card_loss[idx] = loss;
                            costs.diag_loss[idx] = loss;
                            costs.pass[idx] = 0xFF;
                        }
                    }
                }
            }
        }
        for (p, strength) in seeds {
            let idx = usize::from(p.y - y0) * w + usize::from(p.x - x0);
            state.values[idx] = state.values[idx].max(strength);
        }
        let bbox = crt_kernel::BBox {
            x0: 0,
            y0: 0,
            x1: width,
            y1: height,
        };
        while crt_kernel::spread_signal(&costs, &mut state, bbox, u8::MAX, seal_diagonals)
            == u32::from(u8::MAX)
        {}
        field.values = state.values;
        field
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(super) struct Light {
    /// Percent of incident daylight reaching this tile.
    pub(super) sky: u8,
    /// The same while the sun is up, which also shines around corners.
    pub(super) spread: u8,
    pub(super) emitted: u8,
    pub(super) transparent: bool,
    /// The open sky is above.
    pub(super) exposed: bool,
}

impl Light {
    /// The light of the sky that arrives here.
    pub(super) fn sunlit(self, sky: u8, sun_up: bool) -> u8 {
        let share = if sun_up {
            self.sky.max(self.spread)
        } else {
            self.sky
        };
        (u16::from(sky) * u16::from(share) / 100) as u8
    }
}

/// Scan the map once when entering. Daylight pushes outward only from
/// exposed transparent tiles (zero work underground). Fixed sources and
/// sunlight both need line of sight.
pub(super) fn lighting(map: &Map<'_>, optics: Optics) -> (Vec<Light>, Vec<(Point, u16)>) {
    let shape = optics.shape;
    let exposed: Vec<_> = points(map).map(|p| optics.exposed(map, p)).collect();
    let mut output = vec![Light::default(); exposed.len()];
    let mut emitters = Vec::new();
    for p in points(map) {
        let cell = map.at(p).expect("map tile");
        let i = index(map, p) as usize;
        output[i].transparent = cell.transparent();
        output[i].exposed = exposed[i];
        if exposed[i] && !optics.indoors {
            output[i].sky = 100;
            if output[i].transparent {
                for q in square(map, p, 4) {
                    let qi = index(map, q) as usize;
                    if exposed[qi] {
                        continue;
                    }
                    let value = daylight(shape.between(p, q));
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
        for q in square(map, p, optics.span(power, FIXED)) {
            let value = optics.lamp(power, shape.between(p, q), FIXED);
            let tile = &mut output[index(map, q) as usize];
            if value > tile.emitted && map.sees(p, q) {
                tile.emitted = value;
            }
        }
    }
    if optics.indoors {
        daylight::fill(&mut output, map, shape);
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
    optics: Optics,
) {
    let shape = optics.shape;
    let Some(cell) = map.at(door) else { return };
    let light = &mut lights[index(map, door) as usize];
    light.transparent = cell.transparent();
    light.exposed = optics.exposed(map, door);
    if optics.indoors {
        daylight::update(lights, map, shape, door);
    } else {
        update_older_sky(lights, map, door, shape);
    }

    let strongest = emitters.iter().map(|&(_, power)| power).max().unwrap_or(0);
    let far = optics.span(strongest, FIXED);
    let em_x0 = door.x.saturating_sub(far);
    let em_y0 = door.y.saturating_sub(far);
    let em_x1 = door.x.saturating_add(far).min(map.width() - 1);
    let em_y1 = door.y.saturating_add(far).min(map.height() - 1);
    let in_em = |q: Point| q.x >= em_x0 && q.x <= em_x1 && q.y >= em_y0 && q.y <= em_y1;

    for q in square(map, door, far) {
        lights[index(map, q) as usize].emitted = 0;
    }
    for &(src, power) in emitters {
        if distance(src, door) > 2 * far {
            continue;
        }
        for q in square(map, src, optics.span(power, FIXED)) {
            if !in_em(q) {
                continue;
            }
            let value = optics.lamp(power, shape.between(src, q), FIXED);
            let tile = &mut lights[index(map, q) as usize];
            if value > tile.emitted && map.sees(src, q) {
                tile.emitted = value;
            }
        }
    }
}

/// Worlds before `B_DARK_SIGHT`: the sky shines four squares far.
fn update_older_sky(lights: &mut [Light], map: &Map<'_>, door: Point, shape: Distance) {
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
                let value = daylight(shape.between(p, q));
                if value > lights[qi].sky && map.sees(p, q) {
                    lights[qi].sky = value;
                }
            }
        }
    }
}

/// Percent of the daylight that is left this far from an opening.
fn daylight(range: u16) -> u8 {
    100u16.saturating_sub(range * 20) as u8
}

/// Terrain, furniture and fires of older worlds shine sixteen squares far,
/// also toward the corners.
pub(in crate::world) const FIXED: u16 = 16;
/// A light of older worlds that moves shines twelve squares far.
pub(in crate::world) const PORTABLE: u16 = 12;

/// Bound the local radius and attenuate point sources by distance squared.
pub(super) fn falloff(power: u16, range: u16) -> u8 {
    (u32::from(power) * 4 / (4 + u32::from(range).pow(2))).min(255) as u8
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{catalog::checkout::data, Direction, MapSpec};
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

    fn naive_lighting(map: &Map<'_>, optics: Optics) -> Vec<Light> {
        let shape = optics.shape;
        let exposed: Vec<_> = points(map).map(|p| optics.exposed(map, p)).collect();
        let mut output = vec![Light::default(); exposed.len()];
        for p in points(map) {
            let cell = map.at(p).expect("map tile");
            let i = index(map, p) as usize;
            output[i].transparent = cell.transparent();
            output[i].exposed = exposed[i];
            if optics.indoors {
                (output[i].sky, output[i].spread) = daylight::naive(map, shape, p);
            } else if exposed[i] {
                output[i].sky = 100;
            } else {
                for q in square(map, p, 4) {
                    let value = daylight(shape.between(p, q));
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
            for q in points(map) {
                let value = optics.lamp(power, shape.between(p, q), FIXED);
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
        let map = spec.build(data()).unwrap();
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

        let door = Point { x: 6, y: 3 };
        for (outdoors, shape, indoors) in [
            (true, Distance::Square, false),
            (true, Distance::Circular, false),
            (true, Distance::Square, true),
            (true, Distance::Circular, true),
            (false, Distance::Square, false),
            (false, Distance::Circular, true),
        ] {
            let optics = Optics { shape, indoors };
            let mut map = map.clone();
            if !outdoors {
                map.bury();
            }
            let (mut lights, emitters) = lighting(&map, optics);
            assert_eq!(lights, naive_lighting(&map, optics));
            for open in [true, false] {
                assert!(map.change_door(door, open));
                update_door_lighting(&mut lights, &emitters, &map, door, optics);
                assert_eq!(lights, naive_lighting(&map, optics));
            }
        }

        // Also cover the >30x30 Signal::Scent path (`crt_kernel::spread_signal` with seal_diagonals=true).
        let mut grid: Vec<String> = vec![".".repeat(40); 40];
        grid[20].replace_range(18..22, "####");
        grid[19].replace_range(18..19, "#");
        let big_map: MapSpec = serde_json::from_value(json!({
            "rows": grid,
            "fill_ter": "t_floor",
            "terrain": {"#": "t_wall"}
        }))
        .unwrap();
        let big_map = big_map.build(data()).unwrap();
        let big_seeds = [
            (Point { x: 2, y: 20 }, 255u8),
            (Point { x: 37, y: 20 }, 255u8),
        ];
        let big_fast = Signal::Scent.spread(&big_map, big_seeds);
        let big_want = naive_spread(Signal::Scent, &big_map, big_seeds);
        for p in points(&big_map) {
            assert_eq!(
                big_fast.get(&p).copied().unwrap_or(0),
                big_want[index(&big_map, p) as usize],
                "big scent {p:?}"
            );
        }
    }
}
