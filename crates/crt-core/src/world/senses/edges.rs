//! The same floor continues beyond a native area's 120-square boundary.
//! Geometry comes from the parked map when available and otherwise from a
//! deterministic preview. Looking never registers a visit or creates actors.

mod below;
mod creatures;
mod lighting;

pub use below::EdgeOpening;
pub use creatures::{EdgeCreature, EdgeSubject};

use std::{
    collections::{BTreeMap, VecDeque},
    ops::Range,
    sync::{Arc, Mutex},
};

use crt_kernel::BitGrid256;

use super::{
    cast::Grid,
    daylight::Optics,
    field, index,
    lightmap::{LightMap, Plan},
    radiance::whole,
    Light, SightPass, Trace, World, FIXED, LAMP, PORTABLE, VIEW,
};
use crate::{
    world::items::has_flag, Catalog, Cell, Distance, FieldKind, Item, Map, MapLibrary, Point, Trap,
    ZombieKind,
};

/// Only the visible parts of a parked square. A remembered square never
/// carries these, and previewing a new area never rolls its population.
#[derive(Clone, Copy, Debug, Default)]
pub struct EdgeObjects<'a> {
    pub monster: Option<ZombieKind<'a>>,
    /// Disambiguate overlapping creatures without exposing the key to clients.
    pub(in crate::world) monster_slot: Option<usize>,
    /// Deterministic per-actor visual seed matching `Monster::visual_seed`.
    pub monster_seed: u32,
    pub burning: bool,
    /// The resident's appearance seed and hostility.
    pub resident: Option<(u32, bool)>,
    pub item: Option<Item>,
    pub more_items: bool,
    pub field: Option<(FieldKind, u8)>,
    /// Only the displayed fire can supply a fuel estimate. A negative age
    /// represents remaining fuel and must survive a map boundary.
    pub fire_age: Option<i64>,
    /// Only detected or obvious traps on a visible, unoccupied square.
    pub trap: Option<&'a Trap>,
    /// Monster ID and whether this corpse can rise.
    pub body: Option<(&'a str, bool)>,
    /// Vehicle ID and square in that vehicle's local area.
    pub vehicle: Option<(u32, Point)>,
}

/// A square outside the active map. Coordinates use that map's axes, so
/// the immediate neighbors to the west and north are at -1.
#[derive(Clone, Copy, Debug)]
pub enum EdgeSquare<'a> {
    Shown {
        at: [i16; 2],
        cell: Cell<'a>,
        objects: EdgeObjects<'a>,
        /// Too dark for colors, see `World::dim_with`.
        dim: bool,
    },
    Memory {
        at: [i16; 2],
        glyph: char,
        /// See `World::remembered_kinds`.
        kind: u16,
    },
}

/// The view can reach at most three neighbors at once. Keep one spare
/// when walking around a corner. Visited maps cache static light separately.
const CACHE_LIMIT: usize = 4;

/// From above, each neighbor shows all its floors down to the ground.
fn cache_room(elevation: i8) -> usize {
    CACHE_LIMIT * (1 + usize::from(elevation.max(0).unsigned_abs()))
}

#[derive(Debug)]
pub(in crate::world) struct EdgeArea {
    origin: [i32; 3],
    optics: Optics,
    width: u16,
    pub(in crate::world) palette: Vec<(String, Option<String>)>,
    cells: Vec<u16>,
    lights: Vec<Light>,
    plan: Arc<Plan>,
}

#[derive(Debug, Default)]
pub(in crate::world) struct EdgeCache {
    entries: Mutex<VecDeque<Arc<EdgeArea>>>,
    parked: Mutex<VecDeque<ParkedLight>>,
}

/// Exactly the inputs to `field::lighting`. A topology counter alone could
/// collide after two clones of a game each change a different door.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct LightInput {
    sky: bool,
    clear: bool,
    emitted: u16,
}

impl LightInput {
    fn at(map: &Map<'_>, p: Point) -> Self {
        let cell = map.at(p).expect("map square");
        Self {
            sky: map.admits_daylight(p),
            clear: cell.transparent(),
            emitted: cell
                .terrain
                .light_emitted
                .max(cell.furniture.map_or(0, |f| f.light_emitted)),
        }
    }
}

#[derive(Debug)]
struct ParkedLight {
    origin: [i32; 3],
    optics: Optics,
    inputs: Vec<LightInput>,
    lights: Arc<Vec<Light>>,
}

impl EdgeCache {
    /// Static light depends on exposure, opacity and light sources only.
    /// Smoke, fire, personal light and vehicles are superimposed per view.
    fn parked_lights(
        &self,
        origin: [i32; 3],
        map: &Map<'_>,
        optics: Optics,
        elevation: i8,
    ) -> Arc<Vec<Light>> {
        let mut parked = self.parked.lock().unwrap_or_else(|e| e.into_inner());
        let inputs = || super::points(map).map(|p| LightInput::at(map, p));
        if let Some(i) = parked.iter().position(|entry| entry.origin == origin) {
            let entry = parked.remove(i).expect("matching area");
            if entry.optics == optics && inputs().eq(entry.inputs.iter().copied()) {
                let lights = entry.lights.clone();
                parked.push_front(entry);
                return lights;
            }
        }
        let lights = Arc::new(field::lighting(map, optics).0);
        parked.push_front(ParkedLight {
            origin,
            optics,
            inputs: inputs().collect(),
            lights: lights.clone(),
        });
        parked.truncate(cache_room(elevation));
        lights
    }

    pub(in crate::world) fn area<'a>(
        &self,
        origin: [i32; 3],
        optics: Optics,
        elevation: i8,
        draw: impl FnOnce() -> Option<Map<'a>>,
    ) -> Option<Arc<EdgeArea>> {
        let mut entries = self.entries.lock().unwrap_or_else(|e| e.into_inner());
        let hit = entries
            .iter()
            .position(|area| area.origin == origin && area.optics == optics);
        let area = if let Some(index) = hit {
            entries.remove(index)?
        } else {
            let map = draw()?;
            // Keep a palette of owned IDs. Storing map references under a mutex
            // would tie every world borrowing a catalog to its exact lifetime.
            let lights = field::lighting(&map, optics).0;
            let mut palette = Vec::new();
            let mut tiles = BTreeMap::new();
            let mut cells = Vec::with_capacity(lights.len());
            for p in super::points(&map) {
                let cell = map.at(p)?;
                let key = (
                    cell.terrain.id.as_str(),
                    cell.furniture.map(|f| f.id.as_str()),
                );
                let next = palette.len() as u16;
                let tile = *tiles.entry(key).or_insert_with(|| {
                    palette.push((key.0.to_owned(), key.1.map(str::to_owned)));
                    next
                });
                cells.push(tile);
            }
            Arc::new(EdgeArea {
                origin,
                optics,
                width: map.width(),
                palette,
                cells,
                lights,
                plan: Arc::new(Plan::of(&map)),
            })
        };
        entries.push_front(area.clone());
        entries.truncate(cache_room(elevation));
        Some(area)
    }
}

const WIDTH: u16 = 2 * VIEW + 1;
const EYES: [u16; 2] = [VIEW, VIEW];

#[derive(Clone, Copy, Default)]
struct Square<'a> {
    cell: Option<Cell<'a>>,
    light: u8,
}

/// A temporary view centered on the eyes. Every line uses one uninterrupted
/// Bresenham ray, including diagonals touching two or three different areas.
struct Window<'a> {
    origin: [i16; 2],
    range: u16,
    shape: Distance,
    optics: Optics,
    lamp: u16,
    reach: super::reach::Reach,
    weather: f32,
    clairvoyance: bool,
    squares: Vec<Square<'a>>,
    objects: BTreeMap<usize, EdgeObjects<'a>>,
    sources: Vec<([u16; 2], lighting::Source)>,
    opaque: BitGrid256,
    /// In games whose light follows BN: the light of all areas and how much of
    /// it reaches the eyes.
    cast: Option<Cast>,
}

struct Cast {
    light: Arc<LightMap>,
    seen: Arc<Grid>,
}

fn slot([x, y]: [u16; 2]) -> usize {
    usize::from(y) * usize::from(WIDTH) + usize::from(x)
}

/// The rectangle of one area inside the window.
struct Patch {
    x: Range<u16>,
    y: Range<u16>,
    offset: [i16; 2],
}

impl Patch {
    fn new([x, y]: [i16; 2], [w, h]: [i16; 2]) -> Option<Self> {
        let span = |a: i16, n: i16| {
            let clip = |v: i16| v.clamp(0, WIDTH as i16) as u16;
            let span = clip(a)..clip(a + n);
            (!span.is_empty()).then_some(span)
        };
        Some(Self {
            x: span(x, w)?,
            y: span(y, h)?,
            offset: [x, y],
        })
    }

    fn positions(&self) -> impl Iterator<Item = ([u16; 2], Point)> + '_ {
        self.y.clone().flat_map(move |y| {
            self.x.clone().map(move |x| {
                let p = Point {
                    x: (x as i16 - self.offset[0]) as u16,
                    y: (y as i16 - self.offset[1]) as u16,
                };
                ([x, y], p)
            })
        })
    }

    fn project(&self, p: Point) -> Option<[u16; 2]> {
        let x = p.x.checked_add_signed(self.offset[0])?;
        let y = p.y.checked_add_signed(self.offset[1])?;
        (self.x.contains(&x) && self.y.contains(&y)).then_some([x, y])
    }
}

impl<'a> Window<'a> {
    fn new(world: &World<'a>, pass: &SightPass, eyes: Option<[i16; 2]>) -> Self {
        let eyes = eyes.unwrap_or([pass.player.x as i16, pass.player.y as i16]);
        Self {
            origin: [eyes[0] - VIEW as i16, eyes[1] - VIEW as i16],
            range: pass.max_range().min(VIEW),
            shape: pass.shape,
            optics: world.optics(),
            lamp: if world.light_on() {
                pass.sight.own.max(LAMP)
            } else {
                pass.sight.own
            },
            reach: pass.reach,
            weather: world.weather().map_or(1., |w| w.sight_penalty),
            clairvoyance: world.debug_clairvoyance(),
            squares: vec![Square::default(); usize::from(WIDTH).pow(2)],
            objects: BTreeMap::new(),
            sources: Vec::new(),
            opaque: BitGrid256::new(WIDTH, WIDTH),
            cast: None,
        }
    }

    /// The distance of a square from the eyes.
    fn gap(&self, [x, y]: [u16; 2]) -> u16 {
        self.shape.length(x.abs_diff(VIEW), y.abs_diff(VIEW))
    }

    fn clear(&self, target: [u16; 2]) -> bool {
        crt_kernel::los_ray(&self.opaque, EYES, target)
    }

    fn available(&self, area: &Patch) -> bool {
        area.positions()
            .any(|(at, _)| self.gap(at) <= self.range && self.clear(at))
    }

    fn blocked(&mut self, area: &Patch) {
        for ([x, y], _) in area.positions() {
            self.opaque.set(x, y, true);
        }
    }

    fn fill(
        &mut self,
        world: &World<'a>,
        pass: &SightPass,
        area: &Patch,
        map: &Map<'a>,
        lights: &[Light],
        zone: Option<&str>,
    ) {
        if world.casts_light() {
            return self.fill_ground(world, area, map, zone);
        }
        let active = zone == Some(world.active_zone());
        let fields = zone
            .filter(|_| !active)
            .zip(world.environment.as_ref())
            .map_or_else(Vec::new, |(id, env)| {
                env.parked_glowing_fields(id, map, pass.sight.glow)
            });
        if let Some(id) = zone {
            self.collect_sources(
                world,
                pass,
                area,
                id,
                if active {
                    &pass.glowing_fields
                } else {
                    &fields
                },
            );
        }
        let parked_light = zone.filter(|_| !active).and_then(|id| {
            world
                .environment
                .as_ref()
                .map(|env| env.parked_light_pass(id, map, &fields, self.optics))
        });
        for (at @ [x, y], p) in area.positions() {
            let light = lights[index(map, p) as usize];
            let square = &mut self.squares[slot(at)];
            square.cell = map.at(p);
            square.light = light.emitted.max(light.sunlit(pass.sky, pass.sun_up));
            let mut opaque = !light.transparent;
            if let Some(id) = zone {
                if let Some(env) = world.environment.as_ref() {
                    opaque |= !env.clear_on(id, active, map, p);
                }
                if let Some(glow) = &parked_light {
                    square.light = square.light.max(glow(p));
                }
                if active {
                    opaque |= world.vehicle_opaque(p);
                }
            }
            self.opaque.set(x, y, opaque);
        }
        if let Some(id) = zone.filter(|id| *id != world.active_zone()) {
            for p in world.parked_vehicle_occluders(id) {
                if let Some([x, y]) = area.project(p) {
                    self.opaque.set(x, y, true);
                }
            }
        }
    }

    /// The squares without their light, which is cast over all areas at once.
    fn fill_ground(&mut self, world: &World<'a>, area: &Patch, map: &Map<'a>, zone: Option<&str>) {
        for (at @ [x, y], p) in area.positions() {
            let cell = map.at(p);
            self.squares[slot(at)].cell = cell;
            self.opaque.set(x, y, !cell.is_some_and(Cell::transparent));
        }
        let Some(id) = zone else { return };
        let mut hide = |p| {
            if let Some([x, y]) = area.project(p) {
                self.opaque.set(x, y, true);
            }
        };
        if let Some(env) = &world.environment {
            let fields = env.airs(id, id == world.active_zone(), map);
            fields
                .filter(|(_, air)| air.veil <= 0.)
                .for_each(|(p, _)| hide(p));
        }
        world.panels(id).into_iter().for_each(hide);
    }

    /// Cast the light over the finished ground.
    fn cast(
        &mut self,
        world: &World<'a>,
        pass: &SightPass,
        eyes: [i32; 2],
        previews: &[([i32; 2], Arc<Plan>)],
    ) {
        self.cast = world.radiance(&pass.sight, eyes, previews).map(|light| {
            let seen = light.seen_from(eyes);
            Cast { light, seen }
        });
    }

    /// How bright a square looks, see `LightMap::apparent`.
    fn apparent(&self, cast: &Cast, at: [u16; 2]) -> Option<f32> {
        let (eyes, p) = (self.place(EYES), self.place(at));
        cast.light.apparent(&cast.seen, eyes, p, self.reach.bend())
    }

    /// A square of the window on the active map.
    fn place(&self, [x, y]: [u16; 2]) -> [i32; 2] {
        [
            i32::from(self.origin[0]) + i32::from(x),
            i32::from(self.origin[1]) + i32::from(y),
        ]
    }

    /// Index the occupied squares only. A diagonal sight line can still be
    /// blocked by another area, so `edges` tests visibility after every fill.
    fn parked_objects(&mut self, world: &World<'a>, patch: &Patch, id: &str) {
        let Some(area) = world.zones.parked.get(id) else {
            return;
        };
        for m in area.monsters.iter().filter(|m| m.hp > 0) {
            let Some(at) = patch.project(m.position) else {
                continue;
            };
            if !world.hidden_at_distance(self.gap(at), m, self.light_for(at)) {
                let entry = self.objects.entry(slot(at)).or_default();
                entry.monster = Some(m.kind);
                entry.monster_slot = Some(m.spawn_index());
                entry.monster_seed = m.visual_seed();
                entry.burning = m.burning_until() > world.elapsed_moves();
            }
        }
        for n in world.npcs().filter(|n| n.zone == id && n.alive()) {
            if let Some(at) = patch.project(n.position) {
                self.objects.entry(slot(at)).or_default().resident = Some((n.id, n.hostile));
            }
        }
        let shape = self.shape;
        let near = |[x, y]: [u16; 2]| shape.length(x.abs_diff(VIEW), y.abs_diff(VIEW)) <= 1;
        let exposed = |p| {
            let at = patch.project(p)?;
            let cell = area.map.at(p)?;
            (!has_flag(cell, "CONTAINER") || !has_flag(cell, "SEALED") && near(at))
                .then_some(slot(at))
        };
        for (p, stack) in area.ground.piles() {
            if let (Some(i), Some(&(item, _))) = (exposed(p), stack.first()) {
                let entry = self.objects.entry(i).or_default();
                entry.item = Some(item);
                entry.more_items = stack.len() > 1;
            }
        }
        for c in world.corpses_of(id) {
            if let Some(i) = exposed(c.position) {
                if let Some(def) = area.map.catalog().monster_definition(&c.monster) {
                    self.objects
                        .entry(i)
                        .or_default()
                        .body
                        .get_or_insert((def.id.as_str(), c.revive_at.is_some() && !c.pulped));
                }
            }
        }
        if let Some(env) = &world.environment {
            for (p, field, age) in env.parked_shown_fields(id, &area.map) {
                if let Some(at) = patch.project(p) {
                    let entry = self.objects.entry(slot(at)).or_default();
                    entry.field = Some(field);
                    entry.fire_age = (field.0 == FieldKind::Fire).then_some(age);
                }
            }
        }
        if let Some(known) = world.parked_trap_pass(id, &area.map) {
            for (at, p) in patch.positions() {
                if let Some(trap) = known(p) {
                    self.objects.entry(slot(at)).or_default().trap = Some(trap);
                }
            }
        }
        for v in world.vehicles().filter(|v| v.zone == id) {
            for p in v.parts.iter().filter_map(|part| v.position(part.offset)) {
                let Some(at) = patch.project(p) else {
                    continue;
                };
                let entry = self.objects.entry(slot(at)).or_default();
                if entry.vehicle.is_none() {
                    if world.roofed_at(v, p) {
                        *entry = EdgeObjects::default();
                    }
                    entry.trap = None;
                    entry.vehicle = Some((v.id, p));
                }
            }
        }
    }

    fn preview(&mut self, pass: &SightPass, patch: &Patch, data: &'a Catalog, preview: &EdgeArea) {
        let palette: Vec<_> = preview
            .palette
            .iter()
            .map(|(t, f)| Cell {
                terrain: data.terrain(t).expect("preview terrain from this catalog"),
                furniture: f.as_deref().map(|id| {
                    data.furniture(id)
                        .expect("preview furniture from this catalog")
                }),
            })
            .collect();
        for (at @ [x, y], p) in patch.positions() {
            let i = usize::from(p.y) * usize::from(preview.width) + usize::from(p.x);
            let light = preview.lights[i];
            let square = &mut self.squares[slot(at)];
            square.cell = Some(palette[usize::from(preview.cells[i])]);
            square.light = light.emitted.max(light.sunlit(pass.sky, pass.sun_up));
            self.opaque.set(x, y, !light.transparent);
        }
    }

    fn light_for(&self, at: [u16; 2]) -> u8 {
        if let Some(cast) = &self.cast {
            return whole(cast.light.at(self.place(at)));
        }
        let light = self.squares[slot(at)].light;
        let lamp = self.optics.lamp(self.lamp, self.gap(at), PORTABLE);
        light.max(lamp)
    }

    fn lit(&self, at: [u16; 2], distance: u16) -> bool {
        let gap = f32::from(distance) * self.weather;
        self.reach.covers(self.light_for(at), gap)
    }

    fn visible(&self, at: [u16; 2], cell: Cell<'_>) -> bool {
        let d = self.gap(at);
        if let Some(cast) = self.cast.as_ref().filter(|_| d <= self.range) {
            let shown = |a| d <= 1 || self.reach.makes_out(a);
            return self.apparent(cast, at).is_some_and(shown);
        }
        if d > self.range || !self.clear(at) {
            return false;
        }
        if d <= self.reach.near() {
            return true;
        }
        if cell.transparent()
            || cell.terrain.light_emitted > 0
            || cell.furniture.is_some_and(|f| f.light_emitted > 0)
        {
            return self.lit(at, d);
        }
        self.faces(at, |q| self.lit(q, d) && self.clear(q))
    }

    /// The same limit as on the active map: BN's `lit_level::LOW`.
    fn dim(&self, at: [u16; 2], cell: Cell<'_>) -> bool {
        if self.clairvoyance {
            return false;
        }
        if let Some(cast) = &self.cast {
            let apparent = self.apparent(cast, at);
            return !apparent.is_some_and(|a| a > super::reach::AMBIENT_LIT);
        }
        let gap = f32::from(self.gap(at)) * self.weather;
        let lit = |q| self.reach.colors(self.light_for(q), gap);
        if cell.transparent() {
            !lit(at)
        } else {
            !self.faces(at, lit)
        }
    }

    /// A wall reflects light only on the face toward the eyes.
    fn faces(&self, [x, y]: [u16; 2], reflects: impl Fn([u16; 2]) -> bool) -> bool {
        let dx = i32::from(VIEW) - i32::from(x);
        let dy = i32::from(VIEW) - i32::from(y);
        (y.saturating_sub(1)..=(y + 1).min(WIDTH - 1)).any(|qy| {
            (x.saturating_sub(1)..=(x + 1).min(WIDTH - 1)).any(|qx| {
                let q = [qx, qy];
                (i32::from(qx) - i32::from(x)) * dx + (i32::from(qy) - i32::from(y)) * dy >= 0
                    && self.squares[slot(q)].cell.is_some_and(Cell::transparent)
                    && reflects(q)
            })
        })
    }

    fn edges(&self, [width, height]: [i16; 2]) -> Vec<EdgeSquare<'a>> {
        let mut result = Vec::new();
        for y in 0..WIDTH {
            for x in 0..WIDTH {
                let at = [self.origin[0] + x as i16, self.origin[1] + y as i16];
                // Looking from a curtain can move the outermost ray one
                // square beyond the fixed scene and terrain-memory margin.
                let pad = VIEW as i16;
                if !(-pad..width + pad).contains(&at[0]) || !(-pad..height + pad).contains(&at[1]) {
                    continue;
                }
                if (0..width).contains(&at[0]) && (0..height).contains(&at[1]) {
                    continue;
                }
                let p = [x, y];
                let square = self.squares[slot(p)];
                if let Some(cell) = square.cell.filter(|&cell| self.visible(p, cell)) {
                    let objects = self.objects.get(&slot(p)).copied().unwrap_or_default();
                    result.push(EdgeSquare::Shown {
                        at,
                        cell,
                        objects,
                        dim: self.dim(p, cell),
                    });
                }
            }
        }
        result
    }
}

impl<'a> World<'a> {
    /// Terrain memory fills the entire fixed scene margin, including the
    /// parts that are outside the current eye-centered sight window.
    pub(in crate::world) fn scenario_edges_at(
        &self,
        pass: &SightPass,
        maps: &MapLibrary,
    ) -> Vec<EdgeSquare<'a>> {
        if self.senses.is_none() || self.map.native.is_none() || self.scenario_origin().is_none() {
            return Vec::new();
        }
        let mut edges = self.visible_scenario_edges_at(pass, maps);
        let (width, height) = (self.map.width(), self.map.height());
        let mut present = BitGrid256::new(width + 2 * VIEW, height + 2 * VIEW);
        for square in &edges {
            if let EdgeSquare::Shown { at: [x, y], .. } = *square {
                present.set(
                    VIEW.checked_add_signed(x).unwrap(),
                    VIEW.checked_add_signed(y).unwrap(),
                    true,
                );
            }
        }
        let mut remember = |at @ [x, y]: [i16; 2], glyph, kind| {
            let (Some(px), Some(py)) = (VIEW.checked_add_signed(x), VIEW.checked_add_signed(y))
            else {
                return;
            };
            if px < present.width
                && py < present.height
                && !((VIEW..width + VIEW).contains(&px) && (VIEW..height + VIEW).contains(&py))
                && !present.get(px, py)
            {
                present.set(px, py, true);
                edges.push(EdgeSquare::Memory { at, glyph, kind });
            }
        };
        self.remembered_plane(self.elevation(), &mut remember);
        edges
    }

    /// Only an already observed glyph can appear on a different floor of a
    /// scenario. Clip the parked traces and unvisited margins in absolute map
    /// coordinates, just as on the active floor. This never generates a map.
    /// The number is a place in `World::remembered_kinds`.
    pub fn remembered_plane(&self, z: i8, mut remember: impl FnMut([i16; 2], char, u16)) {
        let (Some(senses), Some(floor), Some(_)) =
            (&self.senses, &self.map.native, self.scenario_origin())
        else {
            return;
        };
        let [x, y, _] = floor.origin;
        let origin = [x, y, i32::from(z)];
        let size = [self.map.width(), self.map.height()];
        for (id, zone) in &self.zones.parked {
            if let (Some(trace), Some(neighbor)) = (senses.parked.get(id), &zone.map.native) {
                if size == [zone.map.width(), zone.map.height()] {
                    trace.edge_memories(origin, neighbor.origin, size, &mut remember);
                }
            }
        }
        for (&at, trace) in &senses.scouted {
            trace.edge_memories(origin, at, size, &mut remember);
        }
    }

    /// Current observations only, for both the displayed view and memory updates.
    pub(in crate::world) fn visible_scenario_edges_at(
        &self,
        pass: &SightPass,
        maps: &MapLibrary,
    ) -> Vec<EdgeSquare<'a>> {
        self.edge_window(pass, Some(maps), self.peeked_edge())
            .map_or_else(Vec::new, |window| {
                window.edges([self.map.width() as i16, self.map.height() as i16])
            })
    }

    /// The same rays and light as the view, limited to populated maps.
    /// A blast can reveal damage on this floor, but never generates a map
    /// or records the terrain around its reserved return square.
    pub(in crate::world) fn combat_edge_sight(&self, id: &str) -> Option<Arc<BitGrid256>> {
        let window = self.edge_window(&self.sight_pass(), None, None)?;
        let target = &self.zones.parked.get(id)?.map;
        self.window_sight(&window, target).map(Arc::new)
    }

    /// Use the same cross-border rays on both sides of the window, without
    /// moving the survivor into a wall or changing the active map.
    pub(in crate::world) fn neighbor_peek_sight(
        &self,
        pass: &SightPass,
        eyes: [i16; 2],
    ) -> Option<BitGrid256> {
        let window = self.edge_window(pass, None, Some(eyes))?;
        self.window_sight(&window, &self.map)
    }

    fn window_sight(&self, window: &Window<'a>, target: &Map<'a>) -> Option<BitGrid256> {
        let [sx, sy, _] = self.map.native.as_ref()?.origin;
        let [x, y, _] = target.native.as_ref()?.origin;
        let offset = [
            (x - sx) as i16 - window.origin[0],
            (y - sy) as i16 - window.origin[1],
        ];
        let patch = Patch::new(offset, [target.width() as i16, target.height() as i16])?;
        let mut shown = BitGrid256::new(target.width(), target.height());
        for (at, p) in patch.positions() {
            if window.squares[slot(at)]
                .cell
                .is_some_and(|cell| window.visible(at, cell))
            {
                shown.set(p.x, p.y, true);
            }
        }
        Some(shown)
    }

    fn edge_window(
        &self,
        pass: &SightPass,
        maps: Option<&MapLibrary>,
        eyes: Option<[i16; 2]>,
    ) -> Option<Window<'a>> {
        let (Some(senses), Some(floor), Some(source), Some(_)) = (
            &self.senses,
            &self.map.native,
            &self.unsaved,
            self.scenario_origin(),
        ) else {
            return None;
        };
        let dims @ [width, height] = [self.map.width() as i16, self.map.height() as i16];
        let reach = pass.max_range().min(VIEW);
        if reach <= pass.player.x
            && reach <= pass.player.y
            && pass.player.x + reach < self.map.width()
            && pass.player.y + reach < self.map.height()
        {
            return None;
        }
        let mut window = Window::new(self, pass, eyes);
        let [x, y] = window.origin;
        let active = Patch::new([-x, -y], dims).expect("eyes in active area");
        window.fill(
            self,
            pass,
            &active,
            &self.map,
            &senses.lights,
            Some(self.active_zone()),
        );
        let [sx, sy, z] = floor.origin;
        let mut neighbors = Vec::new();
        let mut previews = Vec::new();
        for dy in [-height, 0, height] {
            for dx in [-width, 0, width] {
                if dx == 0 && dy == 0 {
                    continue;
                }
                let Some(patch) = Patch::new([dx - x, dy - y], dims) else {
                    continue;
                };
                let origin = [sx + i32::from(dx), sy + i32::from(dy), z];
                let parked =
                    self.zones.parked.iter().find(|(_, area)| {
                        area.map.native.as_ref().is_some_and(|n| n.origin == origin)
                    });
                if !window.available(&patch) {
                    window.blocked(&patch);
                } else if let Some((id, area)) = parked {
                    let lights = if self.casts_light() {
                        Arc::default()
                    } else {
                        source.previews.parked_lights(
                            origin,
                            &area.map,
                            self.optics(),
                            self.elevation(),
                        )
                    };
                    window.fill(self, pass, &patch, &area.map, &lights, Some(id));
                    neighbors.push((id, patch));
                } else if let Some(preview) =
                    maps.and_then(|maps| self.scenario_preview(maps, origin))
                {
                    window.preview(pass, &patch, self.map.catalog(), &preview);
                    previews.push(([dx, dy].map(i32::from), preview.plan.clone()));
                } else {
                    window.blocked(&patch);
                }
            }
        }
        if self.casts_light() {
            window.cast(self, pass, window.place(EYES), &previews);
        } else {
            window.cast_sources();
        }
        if maps.is_some() && !pass.sight.blinded && !pass.blindfold {
            for (id, patch) in neighbors {
                window.parked_objects(self, &patch, id);
            }
        }
        Some(window)
    }
}

impl Trace {
    /// Only read remembered columns of the neighboring area that overlap the
    /// web scene. Terrain never carries a creature, vehicle or item with it.
    fn edge_memories(
        &self,
        [x, y, z]: [i32; 3],
        [qx, qy, qz]: [i32; 3],
        [width, height]: [u16; 2],
        mut remember: impl FnMut([i16; 2], char, u16),
    ) {
        if self.memory.is_empty() || qz != z {
            return;
        }
        let dx = i64::from(qx) - i64::from(x);
        let dy = i64::from(qy) - i64::from(y);
        let overlap = |offset: i64, n: u16| {
            let side = i64::from(n);
            let clip = |end: i64| (end - offset).clamp(0, side) as u32;
            clip(-i64::from(VIEW))..clip(side + i64::from(VIEW))
        };
        let xs = overlap(dx, width);
        if xs.is_empty() {
            return;
        }
        for row in overlap(dy, height) {
            let first = row * u32::from(width);
            for (&i, &glyph) in self.memory.range(first + xs.start..first + xs.end) {
                let at = [
                    (dx + i64::from(i - first)) as i16,
                    (dy + i64::from(row)) as i16,
                ];
                remember(at, glyph, self.kinds.at(i));
            }
        }
    }
}

#[cfg(test)]
mod tests;
