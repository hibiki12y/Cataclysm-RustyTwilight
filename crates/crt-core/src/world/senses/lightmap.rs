//! The light on every square around the survivor (`map::generate_lightmap` and
//! `map::build_sunlight_cache`), and how much of it reaches the eyes.
//!
//! [`Scene`] holds everything that the light depends on. [`LightCache`] keeps
//! the last maps and compares whole scenes, so a clone of a game never gets the
//! light of another one. When only a lamp moved, only its rays are cast again.

use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc, Mutex,
    },
};

use super::{
    cast::{beam, look, shine, side, Grid, ALL, LOW, OPEN_AIR},
    reach::AMBIENT_LIT,
};
use crate::{Definition, Distance, Map};

/// `g_visible_threshold`: what 84 squares of clear air leave. Through more air
/// than this, bright light only dazzles.
const HAZY: f32 = 0.039_81;
/// `LIGHT_SOURCE_LOCAL`: the square of a beam's own lamp.
const LOCAL: f32 = 0.1;
/// `lit_level::LIT`: headlights must be brighter in sum.
const BEAM: f32 = 3.;
/// `sunlight_passes`: daylight spreads this many squares into a building.
const SPREAD: usize = 16;
const SIDES: [[i32; 2]; 4] = [[0, -1], [-1, 0], [1, 0], [0, 1]];
/// The maps of the rules and of the view across a multi-story column (#445).
const KEPT: usize = 12;
/// An area with its neighbours, and the floor above.
const PLANS: usize = 12;
/// Where the survivor stood, stands and peeks.
const VIEWS: usize = 3;

/// What the light has to know about a square of the ground.
#[derive(Clone, Copy, Debug, Default)]
struct Tile {
    clear: bool,
    /// Nothing covers it.
    open: bool,
    /// BN `outside_cache`: rain falls here.
    outside: bool,
    /// Light falls through it to the floor below.
    airy: bool,
    /// A canopy keeps the light of the floor above away.
    canopy: bool,
}

/// The ground of one area. It changes only with the map.
#[derive(Debug)]
pub(in crate::world) struct Plan {
    /// See `Map::stamp`.
    id: u64,
    width: i32,
    tiles: Vec<Tile>,
    lamps: Vec<([i32; 2], u16)>,
}

impl Plan {
    pub(super) fn of(map: &Map<'_>) -> Self {
        // A map repeats few definitions, and asking for flags is slow.
        let mut known = BTreeMap::new();
        let mut kind = |d: &Definition| -> [bool; 2] {
            *known
                .entry(d as *const Definition as usize)
                .or_insert_with(|| {
                    let has = |flag| d.flags.contains(flag);
                    [
                        has("NO_FLOOR") || has("Z_TRANSPARENT"),
                        has("SUN_ROOF_ABOVE"),
                    ]
                })
        };
        let ground = map.elevation() >= 0;
        let mut lamps = Vec::new();
        let tiles = super::points(map)
            .map(|p| {
                let cell = map.at(p).expect("map square");
                let furniture = cell.furniture.map(&mut kind);
                let glow = cell.furniture.map_or(0, |f| f.light_emitted);
                let glow = glow.max(cell.terrain.light_emitted);
                if glow > 0 {
                    lamps.push(([p.x, p.y].map(i32::from), glow));
                }
                Tile {
                    clear: cell.transparent(),
                    open: ground && map.uncovered(p),
                    outside: ground && !map.inside(p),
                    airy: kind(cell.terrain)[0] || furniture.is_some_and(|f| f[0]),
                    canopy: furniture.is_some_and(|f| f[1]),
                }
            })
            .collect();
        Self {
            id: map.stamp(),
            width: i32::from(map.width()),
            tiles,
            lamps,
        }
    }

    fn height(&self) -> i32 {
        self.tiles.len() as i32 / self.width.max(1)
    }

    /// Whether light can fall from a square of `above` that is not under the
    /// open sky itself.
    pub(super) fn holes<'p>(&'p self, above: &'p Self) -> impl Iterator<Item = usize> + 'p {
        let pairs = self.tiles.iter().zip(&above.tiles).enumerate();
        pairs
            .filter(|(_, (here, above))| above.airy && above.clear && !here.canopy && !here.open)
            .map(|(i, _)| i)
    }
}

/// The light that falls through a hole in the floor above.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Shaft {
    pub(super) at: [i32; 2],
    pub(super) light: f32,
    /// Nothing covers the hole either (`has_direct_sunlight_at`).
    pub(super) sky: bool,
}

/// A light with a direction, or one that shines out of its own vehicle.
#[derive(Clone, Debug, PartialEq)]
pub(in crate::world) struct Beacon {
    pub(in crate::world) at: [i32; 2],
    pub(in crate::world) power: f32,
    /// The direction from the east toward the south and the width in degrees.
    pub(in crate::world) arc: Option<[u16; 2]>,
    /// The squares of the vehicle that carries a lamp on its roof. They let the
    /// light out and get none of it.
    pub(in crate::world) carrier: Arc<Vec<[i32; 2]>>,
}

/// Everything that the light of one floor depends on, in the squares of the
/// active map. A neighbouring area has negative ones or ones beyond its side.
#[derive(Clone, Debug)]
pub(super) struct Scene {
    pub(super) corner: [i32; 2],
    pub(super) size: [i32; 2],
    pub(super) shape: Distance,
    /// Areas that nobody has drawn yet stay dark and solid.
    pub(super) areas: Vec<([i32; 2], Arc<Plan>)>,
    /// `sight_penalty` of the weather.
    pub(super) weather: f32,
    /// How much denser smoke makes the air, or 0 for a wall of it. A panel of a
    /// vehicle is one too.
    pub(super) veils: Vec<([i32; 2], f32)>,
    /// `natural_light_level` of the ground.
    pub(super) sky: f32,
    pub(super) sun_up: bool,
    pub(super) shafts: Vec<Shaft>,
    /// The brightest lamp of each square.
    pub(super) lamps: BTreeMap<[i32; 2], f32>,
    pub(super) beacons: Vec<Beacon>,
    /// Fields that set the light of their square, such as `fd_shadow`.
    pub(super) shades: Vec<([i32; 2], f32)>,
}

impl Scene {
    /// Light a square, unless a brighter lamp stands there.
    pub(super) fn add_lamp(&mut self, at: [i32; 2], power: f32) {
        if self.slot(at).is_some() {
            let lamp = self.lamps.entry(at).or_insert(0.);
            *lamp = lamp.max(power);
        }
    }

    /// The lamps of vehicles. One inside is a lamp like any other.
    pub(super) fn add_beacons(&mut self, beacons: Vec<Beacon>) {
        for beacon in beacons {
            if beacon.arc.is_none() && beacon.carrier.is_empty() {
                self.add_lamp(beacon.at, beacon.power);
            } else {
                self.beacons.push(beacon);
            }
        }
    }

    /// The lamps that belong to the ground itself.
    pub(super) fn add_fixtures(&mut self) {
        for (area, plan) in self.areas.clone() {
            for &([x, y], power) in &plan.lamps {
                self.add_lamp([area[0] + x, area[1] + y], power.into());
            }
        }
    }

    fn same_air(&self, other: &Self) -> bool {
        self.corner == other.corner
            && self.size == other.size
            && self.shape == other.shape
            && self.weather == other.weather
            && self.veils == other.veils
            && self.pits().eq(other.pits())
            && self.areas.len() == other.areas.len()
            && (self.areas.iter().zip(&other.areas)).all(|(a, b)| a.0 == b.0 && a.1.id == b.1.id)
    }

    /// Squares below the ground that nothing covers.
    fn pits(&self) -> impl Iterator<Item = [i32; 2]> + '_ {
        self.shafts.iter().filter(|s| s.sky).map(|s| s.at)
    }

    fn same_sun(&self, other: &Self) -> bool {
        self.sky == other.sky && self.sun_up == other.sun_up && self.shafts == other.shafts
    }

    fn slot(&self, [x, y]: [i32; 2]) -> Option<usize> {
        let [x, y] = [x - self.corner[0], y - self.corner[1]];
        let [w, h] = self.size;
        ((0..w).contains(&x) && (0..h).contains(&y)).then_some((y * w + x) as usize)
    }

    fn local(&self, [x, y]: [i32; 2]) -> [i32; 2] {
        [x - self.corner[0], y - self.corner[1]]
    }

    /// Every drawn square with its slot.
    fn tiles(&self) -> impl Iterator<Item = (usize, Tile)> + '_ {
        self.areas.iter().flat_map(move |(at, plan)| {
            (0..plan.height()).flat_map(move |y| {
                // Whole rows, because most of them lie inside.
                let row = &plan.tiles[(y * plan.width) as usize..][..plan.width as usize];
                let first = (self.corner[0] - at[0]).clamp(0, plan.width);
                let last = (self.corner[0] + self.size[0] - at[0]).clamp(first, plan.width);
                let slot = self.slot([at[0] + first, at[1] + y]);
                let row = slot.map_or(&[][..], |_| &row[first as usize..last as usize]);
                let slot = slot.unwrap_or(0);
                row.iter().enumerate().map(move |(i, &t)| (slot + i, t))
            })
        })
    }

    fn air(&self) -> Grid {
        let mut air = Grid::new(self.size[0], self.size[1], 0.);
        for (i, tile) in self.tiles().filter(|(_, t)| t.clear) {
            air.squares[i] = if tile.outside {
                OPEN_AIR * self.weather
            } else {
                OPEN_AIR
            };
        }
        // Rain and snow fall into a pit and one square beside it.
        if self.weather != 1. {
            let wet: BTreeSet<_> = self
                .pits()
                .flat_map(|[x, y]| {
                    (-1..=1).flat_map(move |i| (-1..=1).map(move |j| [x + i, y + j]))
                })
                .filter_map(|p| self.slot(p))
                .collect();
            for i in wet {
                if air.squares[i] == OPEN_AIR {
                    air.squares[i] *= self.weather;
                }
            }
        }
        for &(at, veil) in &self.veils {
            if let Some(i) = self.slot(at) {
                air.squares[i] *= veil;
            }
        }
        air
    }

    /// `build_sunlight_cache` and the openings of `generate_lightmap_worker`.
    fn sunlight(&self, air: &Grid) -> Vec<f32> {
        let mut light = vec![LOW; air.squares.len()];
        let mut open = vec![false; light.len()];
        let width = self.size[0] as usize;
        for (i, _) in self.tiles().filter(|(_, t)| t.open) {
            (open[i], light[i]) = (true, self.sky);
        }
        let around = |i: usize| {
            let (x, y) = (i % width, i / width);
            SIDES.into_iter().filter_map(move |side| {
                let x = usize::try_from(x as i32 + side[0])
                    .ok()
                    .filter(|&x| x < width)?;
                let y = usize::try_from(y as i32 + side[1]).ok()?;
                (y * width + x < air.squares.len()).then_some((y * width + x, side))
            })
        };
        // The sky and a hole in the floor above light the squares beside them.
        let mut rim = Vec::new();
        for i in 0..open.len() {
            if !open[i] && around(i).any(|(n, _)| open[n]) {
                light[i] = light[i].max(self.sky);
                rim.push(i);
            }
        }
        for shaft in &self.shafts {
            let Some(i) = self.slot(shaft.at) else {
                continue;
            };
            for (n, _) in around(i).filter(|&(n, _)| !open[n]) {
                light[n] = light[n].max(shaft.light);
            }
        }
        for shaft in &self.shafts {
            if let Some(i) = self.slot(shaft.at) {
                light[i] = shaft.light;
            }
        }
        if self.sun_up {
            let keep = (-OPEN_AIR).exp();
            let mut edge: Vec<usize> = Vec::new();
            for &i in &rim {
                if air.squares[i] > 0. && around(i).any(|(n, _)| open[n] && air.squares[n] > 0.) {
                    edge.push(i);
                }
            }
            // Sixteen passes, and each loses less than the one before. The first
            // to touch a square brings the most light.
            let mut last = self.sky;
            let mut done = open.clone();
            for pass in 0..SPREAD {
                if last <= LOW {
                    break;
                }
                let share = (SPREAD - pass) as f32 / SPREAD as f32;
                let value = self.sky * keep.powi(pass as i32 + 1) * share;
                last = value;
                let mut next = Vec::new();
                for i in std::mem::take(&mut edge) {
                    if std::mem::replace(&mut done[i], true) {
                        continue;
                    }
                    light[i] = light[i].max(value);
                    next.extend(
                        around(i)
                            .map(|(n, _)| n)
                            .filter(|&n| !done[n] && air.squares[n] > 0.),
                    );
                }
                edge = next;
            }
        }
        // Below the ground a ramp or a pit does the same as a door, with the
        // little light that BN calls natural there.
        for i in self.pits().filter_map(|at| self.slot(at)) {
            open[i] = true;
            rim.extend(around(i).map(|(n, _)| n));
        }
        rim.sort_unstable();
        rim.dedup();
        rim.retain(|&i| !open[i]);
        for i in rim.into_iter().filter(|&i| air.squares[i] > 0.) {
            for (out, [dx, dy]) in around(i).filter(|&(n, _)| open[n]) {
                // A hole in the roof lights its rim only.
                if around(out).any(|(n, _)| n != i && open[n]) {
                    light[i] = light[i].max(self.sky);
                    let at = [(i % width) as i32, (i / width) as i32];
                    let haze = OPEN_AIR * self.weather;
                    let away = side([-dx, -dy]);
                    shine(air, at, self.sky, away, self.shape, haze, |n, value| {
                        light[n] = light[n].max(value);
                    });
                }
            }
        }
        light
    }

    /// The rays of a lamp. `lamps` tells which neighbours are as bright, because
    /// a big fire casts no rays toward its own middle.
    fn lamp(&self, air: &Grid, at: [i32; 2], power: f32, sides: u8) -> Layer {
        let local = self.local(at);
        let mut layer = Vec::new();
        // `lit_level::LOW`: the least light on the square of any lamp.
        layer.extend(air.slot(local).map(|i| (i as u32, power.max(1.))));
        if power > 1. {
            let power = if power <= 2. { 1.49 } else { power };
            let haze = OPEN_AIR * self.weather;
            shine(air, local, power, sides, self.shape, haze, |i, light| {
                layer.push((i as u32, light));
            });
        }
        layer.into()
    }

    fn beacon(&self, air: &Grid, beacon: &Beacon) -> Layer {
        let at = self.local(beacon.at);
        let mut own: Vec<_> = beacon
            .carrier
            .iter()
            .filter_map(|&p| self.slot(p))
            .collect();
        own.sort_unstable();
        let mut layer = Vec::new();
        let lit = |i: usize, light| {
            if own.binary_search(&i).is_err() {
                layer.push((i as u32, light));
            }
        };
        let without;
        let air = if own.is_empty() {
            air
        } else {
            let mut copy = air.clone();
            for &i in &own {
                copy.squares[i] = OPEN_AIR;
            }
            without = copy;
            &without
        };
        match beacon.arc {
            Some(arc) => {
                let mut lit = lit;
                if let Some(i) = air.slot(at) {
                    lit(i, LOCAL);
                }
                beam(air, at, arc.map(f64::from), beacon.power, self.shape, lit);
            }
            None => {
                let haze = OPEN_AIR * self.weather;
                shine(air, at, beacon.power, ALL, self.shape, haze, lit);
            }
        }
        layer.into()
    }

    /// The sides of a lamp without an equal neighbour.
    fn sides(&self, at: [i32; 2], power: f32) -> u8 {
        SIDES.into_iter().fold(0, |mask, to| {
            let next = [at[0] + to[0], at[1] + to[1]];
            let dimmer = self.lamps.get(&next).map_or(true, |&n| n < power);
            let drawn = self.slot(next).is_some();
            mask | if drawn && dimmer { side(to) } else { 0 }
        })
    }
}

/// The squares that one lamp lights.
type Layer = Arc<[(u32, f32)]>;
type LampKey = ([i32; 2], u32, u8);
/// What reaches the eyes from each place asked last. Monsters ask again and
/// again in a turn, and no lamp changes it.
type Views = Arc<Mutex<VecDeque<([i32; 2], Arc<Grid>)>>>;

#[derive(Debug)]
pub(in crate::world) struct LightMap {
    /// Two maps with the same number are the same map.
    pub(super) id: u64,
    corner: [i32; 2],
    air: Arc<Grid>,
    views: Views,
    light: Vec<f32>,
}

impl LightMap {
    fn slot(&self, [x, y]: [i32; 2]) -> Option<usize> {
        self.air.slot([x - self.corner[0], y - self.corner[1]])
    }

    pub(in crate::world) fn at(&self, p: [i32; 2]) -> f32 {
        self.slot(p).map_or(0., |i| self.light[i])
    }

    /// What of each square reaches the eyes.
    pub(super) fn seen_from(&self, [x, y]: [i32; 2]) -> Arc<Grid> {
        let eyes = [x - self.corner[0], y - self.corner[1]];
        let mut views = self.views.lock().unwrap_or_else(|e| e.into_inner());
        let known = views.iter().position(|(at, _)| *at == eyes);
        let view = known
            .and_then(|i| views.remove(i))
            .unwrap_or_else(|| (eyes, Arc::new(look(&self.air, eyes))));
        views.push_front(view.clone());
        views.truncate(VIEWS);
        view.1
    }

    /// `apparent_light_helper`: the brightness of a square for these eyes, or
    /// `None` behind a wall or in a glare too far away for details. Only the visible face of a wall
    /// can reflect light. `bend` is `visibility_scale_factor`.
    pub(super) fn apparent(
        &self,
        seen: &Grid,
        eyes: [i32; 2],
        p: [i32; 2],
        bend: f32,
    ) -> Option<f32> {
        let share = seen.squares[self.slot(p)?];
        if share <= 0. {
            return None;
        }
        let light = self.face(seen, eyes, p) * share.powf(bend);
        (share > HAZY || light <= AMBIENT_LIT).then_some(light)
    }

    /// The light on the side of a square that the eyes see. A wall has no light
    /// of its own, and what shines on its far side stays unknown.
    pub(super) fn face(&self, seen: &Grid, eyes: [i32; 2], p: [i32; 2]) -> f32 {
        match self.slot(p) {
            Some(i) if self.air.squares[i] > 0. => return self.light[i],
            Some(_) => {}
            None => return 0.,
        }
        let to = [eyes[0] - p[0], eyes[1] - p[1]];
        (-1..=1)
            .flat_map(|dy| (-1..=1).map(move |dx| [dx, dy]))
            .filter(|&[dx, dy]| [dx, dy] != [0, 0] && dx * to[0] + dy * to[1] >= 0)
            .filter_map(|[dx, dy]| self.slot([p[0] + dx, p[1] + dy]))
            .filter(|&n| self.air.squares[n] > 0. && seen.squares[n] > 0.)
            .map(|n| self.light[n])
            .fold(0., f32::max)
    }

    /// The light that falls through the holes of this floor to `below`.
    /// `sky` are the squares of this floor under the open sky, besides those
    /// that `plan` knows.
    pub(super) fn shafts(
        &self,
        plan: &Plan,
        below: &Plan,
        weather: f32,
        sky: &BTreeSet<[i32; 2]>,
    ) -> Vec<Shaft> {
        let fall = |i: usize| {
            let at = [i as i32 % below.width, i as i32 / below.width];
            let slot = self.slot(at)?;
            let sky = plan.tiles[i].open || sky.contains(&at);
            // The rain above does not count twice.
            let rain = if sky || below.tiles[i].outside {
                weather
            } else {
                1.
            };
            let air = self.air.squares[slot] / rain;
            let light = self.light[slot];
            let least = LOW.min(light);
            (air > 0.).then(|| Shaft {
                at,
                light: (light * OPEN_AIR / air).clamp(least, light),
                sky,
            })
        };
        below.holes(plan).filter_map(fall).collect()
    }
}

#[derive(Debug)]
struct Entry {
    scene: Scene,
    air: Arc<Grid>,
    sun: Arc<Vec<f32>>,
    lamps: BTreeMap<LampKey, Layer>,
    beacons: Vec<(Beacon, Layer)>,
    map: Arc<LightMap>,
}

impl Entry {
    /// Cast only what `last` does not know already.
    fn new(scene: Scene, last: Option<&Self>) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let last = last.filter(|e| e.scene.same_air(&scene));
        let air = last.map_or_else(|| Arc::new(scene.air()), |e| e.air.clone());
        let sun = last
            .filter(|e| e.scene.same_sun(&scene))
            .map_or_else(|| Arc::new(scene.sunlight(&air)), |e| e.sun.clone());
        let views = last.map_or_else(Views::default, |e| e.map.views.clone());
        let mut lamps = BTreeMap::new();
        for (&at, &power) in &scene.lamps {
            let key = (at, power.to_bits(), scene.sides(at, power));
            let known = last.and_then(|e| e.lamps.get(&key)).cloned();
            let layer = known.unwrap_or_else(|| scene.lamp(&air, at, power, key.2));
            lamps.insert(key, layer);
        }
        let beacons: Vec<_> = scene
            .beacons
            .iter()
            .filter(|b| b.power > if b.arc.is_some() { BEAM } else { 1. })
            .map(|b| {
                let known = last.and_then(|e| e.beacons.iter().find(|(old, _)| old == b));
                let layer = known.map_or_else(|| scene.beacon(&air, b), |(_, l)| l.clone());
                (b.clone(), layer)
            })
            .collect();
        let mut light = Vec::clone(&sun);
        for layer in lamps.values().chain(beacons.iter().map(|(_, l)| l)) {
            for &(i, value) in layer.iter() {
                let square = &mut light[i as usize];
                *square = square.max(value);
            }
        }
        for &(at, value) in &scene.shades {
            if let Some(i) = scene.slot(at) {
                light[i] = value;
            }
        }
        let map = Arc::new(LightMap {
            id: NEXT.fetch_add(1, Ordering::Relaxed),
            corner: scene.corner,
            air: air.clone(),
            views,
            light,
        });
        Self {
            scene,
            air,
            sun,
            lamps,
            beacons,
            map,
        }
    }

    fn shows(&self, scene: &Scene) -> bool {
        let old = &self.scene;
        old.same_air(scene)
            && old.same_sun(scene)
            && old.lamps == scene.lamps
            && old.beacons == scene.beacons
            && old.shades == scene.shades
    }
}

/// The last light maps of a game. All clones of it share them.
#[derive(Debug, Default)]
pub(in crate::world) struct LightCache {
    plans: Mutex<VecDeque<Arc<Plan>>>,
    entries: Mutex<VecDeque<Entry>>,
}

impl LightCache {
    pub(super) fn plan(&self, map: &Map<'_>) -> Arc<Plan> {
        let mut plans = self.plans.lock().unwrap_or_else(|e| e.into_inner());
        let known = plans.iter().position(|p| p.id == map.stamp());
        let plan = known
            .and_then(|i| plans.remove(i))
            .unwrap_or_else(|| Arc::new(Plan::of(map)));
        plans.push_front(plan.clone());
        plans.truncate(PLANS);
        plan
    }

    pub(super) fn light(&self, scene: Scene) -> Arc<LightMap> {
        let mut entries = self.entries.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(i) = entries.iter().position(|e| e.shows(&scene)) {
            let entry = entries.remove(i).expect("position in range");
            let map = entry.map.clone();
            entries.push_front(entry);
            return map;
        }
        let near = entries.iter().find(|e| e.scene.same_air(&scene));
        let entry = Entry::new(scene, near);
        let map = entry.map.clone();
        entries.push_front(entry);
        entries.truncate(KEPT);
        map
    }
}

#[cfg(test)]
mod tests;
