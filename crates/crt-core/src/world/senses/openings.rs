//! Looking down through open air: the floors below a ledge, a roof edge or a
//! hole (`map::build_seen_cache`). A parked floor shows in its last state and
//! no time passes on it. A floor that nobody has visited is only empty air,
//! because a look never generates one.

use super::{distance, field, index, square, SightPass, World, VIEW};
use crate::{
    catalog::flags::TileFlags,
    overmap::Vertical,
    world::{gates, items::has_flag},
    Cell, Item, Map, Monster, Point,
};

/// How far a level counts against a step on one level (`Z_LEVEL_SCALE`).
pub(super) const LEVEL_SCALE: f32 = 1.8;
/// BN `OVERMAP_DEPTH`.
const MAX_DEPTH: usize = 10;

/// One square of a floor below, at the same position as the air above it.
pub struct Opening<'a> {
    pub at: Point,
    /// Floors down from the eyes, from 1.
    pub depth: u8,
    pub cell: Cell<'a>,
    /// The pile that can be seen, the top item first.
    pub items: Vec<(Item, u32)>,
    pub monster: Option<Monster<'a>>,
    pub resident: Option<OpeningResident>,
    /// The monster id of each corpse, and whether it can rise again.
    pub corpses: Vec<(String, bool)>,
    pub vehicle: Option<u32>,
}

pub struct OpeningResident {
    pub id: u32,
    pub name: String,
    pub hostile: bool,
}

/// How the eyes meet a square of a lower floor.
#[derive(Clone, Copy)]
pub(super) struct Glance {
    /// Next to the eyes, without the height.
    pub near: bool,
    pub distance: u16,
    pub light: u8,
    pub blind: bool,
}

fn toward(from: u16, delta: i32, part: u32, whole: u32) -> u16 {
    // Round half away from the eyes, so that every direction is alike.
    let steps = (delta.unsigned_abs() * part * 2 + whole) / (whole * 2);
    (i32::from(from) + delta.signum() * steps as i32) as u16
}

const OPEN_MASK: u64 = TileFlags::NO_FLOOR | TileFlags::Z_TRANSPARENT;

/// Opaque field cells on one floor with their bounding box for fast ray culling.
struct Haze {
    min_x: u16,
    max_x: u16,
    min_y: u16,
    max_y: u16,
    /// Sorted tile indices `y * width + x` of opaque fields on this floor.
    cells: Vec<u32>,
}

impl Haze {
    fn new(map: &Map<'_>, cells: Vec<u32>) -> Option<Self> {
        if cells.is_empty() {
            return None;
        }
        let w = u32::from(map.width());
        let mut min_x = u16::MAX;
        let mut max_x = 0;
        let mut min_y = u16::MAX;
        let mut max_y = 0;
        for &i in &cells {
            let x = (i % w) as u16;
            let y = (i / w) as u16;
            min_x = min_x.min(x);
            max_x = max_x.max(x);
            min_y = min_y.min(y);
            max_y = max_y.max(y);
        }
        Some(Self {
            min_x,
            max_x,
            min_y,
            max_y,
            cells,
        })
    }

    #[inline]
    fn overlaps(&self, from: Point, to: Point) -> bool {
        let lo_x = from.x.min(to.x);
        let hi_x = from.x.max(to.x);
        let lo_y = from.y.min(to.y);
        let hi_y = from.y.max(to.y);
        lo_x <= self.max_x && hi_x >= self.min_x && lo_y <= self.max_y && hi_y >= self.min_y
    }

    #[inline]
    fn blocks(&self, i: u32) -> bool {
        self.cells.binary_search(&i).is_ok()
    }
}

/// Per-floor air openness and opaque field summary within the view square.
struct FloorAir {
    /// Every square in view on this floor is transparent open air with no furniture.
    all_air: bool,
    /// No square in view on this floor has furniture with `SUN_ROOF_ABOVE`.
    no_sun_roof: bool,
    /// Opaque fields on this floor, if any.
    haze: Option<Haze>,
}

pub(super) fn open(map: &Map<'_>, beneath: Option<&Map<'_>>, p: Point) -> bool {
    map.at(p).is_some_and(|c| {
        c.terrain.flag_bits.has(OPEN_MASK)
            || c.furniture.is_some_and(|f| f.flag_bits.has(OPEN_MASK))
    }) && !beneath
        .and_then(|m| m.at(p))
        .and_then(|c| c.furniture)
        .is_some_and(|f| f.flag_bits.has(TileFlags::SUN_ROOF_ABOVE))
}

impl<'a> World<'a> {
    /// The active floor and the visited floors straight below it.
    fn floors_below(&self) -> Vec<String> {
        let mut floors = vec![self.active_zone().to_owned()];
        while floors.len() <= MAX_DEPTH {
            let zone = &floors[floors.len() - 1];
            // The street under a deck can be one with buildings.
            let next = if self.in_wave(gates::VEH_DECKS) {
                self.floor_past_ledge(zone, Vertical::Down)
            } else {
                self.floor_beside(zone, Vertical::Down)
            };
            let Some(next) = next else {
                break;
            };
            floors.push(next);
        }
        floors
    }

    /// Every square of a lower floor that is in view, row by row. Empty on a
    /// map with one floor, at the cost of one lookup.
    pub fn openings(&self) -> Vec<Opening<'a>> {
        self.openings_with(None)
    }

    /// Same check as [`Self::openings`], reusing a precomputed [`SightPass`].
    pub(in crate::world) fn openings_at(&self, pass: &SightPass) -> Vec<Opening<'a>> {
        self.openings_with(Some(pass))
    }

    fn openings_with(&self, pass: Option<&SightPass>) -> Vec<Opening<'a>> {
        let mut found = Vec::new();
        self.glance_down(pass, |id, map, p, depth, glance| {
            found.extend(self.look_down(id, map, p, depth, glance));
        });
        found
    }

    /// Whether a vehicle on `zone` hides the floor beneath `p`: upper decks
    /// require a `BOARDABLE` floor tile, while ordinary vehicles count any
    /// occupied tile (matching BN `map::supports_above` `veh_at(p).has_value()`).
    fn vehicle_hides_below(&self, zone: &str, p: Point) -> bool {
        self.deck_floor_at(zone, p)
            || self.in_wave(gates::W_VEHICLE_OPENINGS)
                && self.vehicle_in_zone(zone, p).is_some_and(|v| {
                    !self.in_wave(gates::W_DECK_OPENING_BROKEN_FLOOR) || !v.is_upper_deck()
                })
    }

    /// Per-floor openness and opaque fields around `from`. Terrain openness
    /// is kept separate from smoke so exhaust on the active floor never hides
    /// clear air on the same floor or below it.
    fn floor_air(
        &self,
        floors: &[String],
        maps: &[&Map<'a>],
        from: Point,
        range: u16,
    ) -> Vec<FloorAir> {
        let mut info: Vec<FloorAir> = Vec::with_capacity(maps.len());
        let top = maps[0];
        let veh_open = self.in_wave(gates::W_VEHICLE_OPENINGS);
        for (level, &map) in maps.iter().enumerate() {
            let has_veh = self.zone_has_upper_deck(&floors[level])
                || veh_open && self.zone_has_vehicle(&floors[level]);
            let mut last = None;
            let all_air = !has_veh
                && square(top, from, range).all(|p| {
                    map.at(p).is_some_and(|c| {
                        let same = last.is_some_and(|t| std::ptr::eq(t, c.terrain));
                        let air = c.furniture.is_none()
                            && (same
                                || c.terrain.flag_bits.has(TileFlags::TRANSPARENT)
                                    && c.terrain.flag_bits.has(TileFlags::NO_FLOOR));
                        last = Some(c.terrain);
                        air
                    })
                });
            // Only needed when the floor right above is all air, to skip `open()`.
            let no_sun_roof = all_air
                || level == 0
                || !info[level - 1].all_air
                || square(top, from, range).all(|p| {
                    !map.at(p)
                        .and_then(|c| c.furniture)
                        .is_some_and(|f| f.flag_bits.has(TileFlags::SUN_ROOF_ABOVE))
                });
            let mut blocked = self
                .environment
                .as_ref()
                .map(|e| e.opaque_cells(&floors[level], level == 0, map))
                .unwrap_or_default();
            if has_veh && veh_open {
                let panels = self.panels(&floors[level]);
                if !panels.is_empty() {
                    blocked.extend(
                        panels
                            .into_iter()
                            .filter(|&p| map.at(p).is_some())
                            .map(|p| index(map, p)),
                    );
                    blocked.sort_unstable();
                    blocked.dedup();
                }
            }
            let haze = Haze::new(map, blocked);
            info.push(FloorAir {
                all_air,
                no_sun_roof,
                haze,
            });
        }
        info
    }

    /// Call `see` for every square of a lower floor that is in view.
    fn glance_down(
        &self,
        pass: Option<&SightPass>,
        mut see: impl FnMut(&str, &Map<'a>, Point, u8, Glance),
    ) {
        if !self.in_wave(gates::W_OPEN_VIEW) || self.zones.parked.is_empty() {
            return;
        }
        let floors = self.floors_below();
        let maps: Vec<&Map<'a>> = floors.iter().filter_map(|id| self.zone_map(id)).collect();
        if maps.len() < 2 {
            return;
        }
        let built;
        let pass = match pass {
            Some(p) => p,
            None => {
                built = self.sight_pass();
                &built
            }
        };
        let from = pass.player;
        let sight = &pass.sight;
        let blind = sight.blinded || pass.blindfold;
        let limit = pass.max_range();
        let penalty = self.weather().map_or(1., |w| w.sight_penalty);
        let lamp = if self.light_on() {
            sight.own.max(super::LAMP)
        } else {
            sight.own
        };
        let daylight = self.daylight();
        let optics = self.optics();
        let skies: Vec<u8> = floors
            .iter()
            .map(|id| if self.level_of(id) < 0 { 0 } else { daylight })
            .collect();
        let parked: Vec<bool> = floors
            .iter()
            .map(|id| self.zones.parked.contains_key(id))
            .collect();
        let use_float = self.casts_light() && self.in_wave(gates::W_OPENINGS_LIGHT);
        let mut lightmaps: Vec<Option<std::sync::Arc<super::lightmap::LightMap>>> =
            vec![None; maps.len()];
        let mut lights: Vec<Option<Vec<field::Light>>> = vec![None; maps.len()];
        let mut glows: Vec<Option<Vec<(Point, u8)>>> = vec![None; maps.len()];
        let air = self.floor_air(&floors, &maps, from, limit.min(VIEW));
        for p in square(&self.map, from, limit.min(VIEW)) {
            let mut depth = 0;
            while depth + 1 < maps.len()
                && (air[depth].all_air && air[depth + 1].no_sun_roof
                    || open(maps[depth], maps.get(depth + 1).copied(), p)
                        && !self.vehicle_hides_below(&floors[depth], p))
            {
                depth += 1;
            }
            // Down to the first floor. Air over an unvisited floor stays air.
            let floorless =
                depth + 1 == maps.len() && (air[depth].all_air || open(maps[depth], None, p));
            if depth == 0 || floorless || p == from || maps[depth].at(p).is_none() {
                continue;
            }
            if !self.clear_down(from, &floors, &maps, &air, p, depth) {
                continue;
            }
            let (id, map) = (floors[depth].as_str(), maps[depth]);
            let d = pass.shape.between(from, p);
            let (light, shown) = if let Some(senses) = self.senses.as_ref() {
                if use_float {
                    let lm = lightmaps[depth].get_or_insert_with(|| {
                        let mut scene = self
                            .ground(id, &[([0, 0], id, map)], &[])
                            .expect("senses checked");
                        scene.add_fixtures();
                        self.light_sources(id, map, [0, 0], sight, &mut scene);
                        senses.light_cache.light(scene)
                    });
                    let mut float_light = lm.at([i32::from(p.x), i32::from(p.y)]);
                    if lamp > 0 && d <= VIEW {
                        float_light = float_light.max(super::daylight::shine(lamp, d));
                    }
                    let shown = d <= pass.reach.near()
                        || pass.reach.covers_float(float_light, f32::from(d) * penalty);
                    (super::radiance::whole(float_light), shown)
                } else {
                    let lit = lights[depth].get_or_insert_with(|| field::lighting(map, optics).0);
                    let cell = lit[index(map, p) as usize];
                    let mut light = cell.emitted.max(cell.sunlit(skies[depth], pass.sun_up));
                    light = light.max(optics.lamp(lamp, d, field::PORTABLE));
                    if let Some(e) = self.environment.as_ref() {
                        let sources = glows[depth]
                            .get_or_insert_with(|| e.parked_glowing_fields(id, map, sight.glow));
                        if !sources.is_empty() {
                            let pass = e.parked_light_pass(id, map, sources, optics);
                            light = light.max(pass(p));
                        }
                    }
                    let shown =
                        d <= pass.reach.near() || pass.reach.covers(light, f32::from(d) * penalty);
                    (light, shown)
                }
            } else {
                (100, true)
            };
            if !shown {
                continue;
            }
            let sight = Glance {
                near: distance(from, p) <= 1,
                distance: d,
                light,
                blind,
            };
            if parked[depth] {
                see(id, map, p, depth as u8, sight);
            }
        }
    }

    /// Whether the straight line to the square `depth` floors down passes
    /// only through air and clear squares (`is_3d_clear`). Floors whose air
    /// and opaque fields do not intersect the ray are skipped per level.
    fn clear_down(
        &self,
        from: Point,
        floors: &[String],
        maps: &[&Map<'a>],
        air: &[FloorAir],
        to: Point,
        depth: usize,
    ) -> bool {
        let dx = i32::from(to.x) - i32::from(from.x);
        let dy = i32::from(to.y) - i32::from(from.y);
        let k = depth as u32;
        let point = |part: u32, whole: u32| Point {
            x: toward(from.x, dx, part, whole),
            y: toward(from.y, dy, part, whole),
        };
        // Each floor that the line crosses must have a hole there.
        for level in 0..k {
            let level_idx = level as usize;
            if air[level_idx].all_air && air.get(level_idx + 1).map_or(true, |b| b.no_sun_roof) {
                continue;
            }
            let p = point(2 * level + 1, 2 * k);
            if !open(maps[level_idx], maps.get(level_idx + 1).copied(), p)
                || self.vehicle_hides_below(&floors[level_idx], p)
            {
                return false;
            }
        }
        let mut hazy = [false; MAX_DEPTH + 1];
        let mut skip = [false; MAX_DEPTH + 1];
        for level in 0..=depth {
            hazy[level] = air[level]
                .haze
                .as_ref()
                .is_some_and(|h| h.overlaps(from, to));
            skip[level] = air[level].all_air && !hazy[level];
        }
        let Some(first) = (0..=depth).find(|&level| !skip[level]) else {
            return true;
        };
        let total = (dx.unsigned_abs().max(dy.unsigned_abs()) as f32).max(LEVEL_SCALE * k as f32);
        let steps = total as u32;
        let start = if first == 0 {
            1
        } else {
            ((((first as f32 - 0.5) * total / k as f32).floor() as u32).saturating_sub(1)).max(1)
        };
        (start..steps).all(|s| {
            let t = s as f32 / total;
            let level = ((k as f32 * t - 0.5).ceil().max(0.) as usize).min(depth);
            if skip[level] {
                return true;
            }
            let p = Point {
                x: (f32::from(from.x) + dx as f32 * t).round() as u16,
                y: (f32::from(from.y) + dy as f32 * t).round() as u16,
            };
            p == to
                || (air[level].all_air || maps[level].at(p).is_some_and(Cell::transparent))
                    && (!hazy[level]
                        || !air[level]
                            .haze
                            .as_ref()
                            .expect("hazy implies haze")
                            .blocks(index(maps[level], p)))
        })
    }

    pub(super) fn look_down(
        &self,
        id: &str,
        map: &Map<'a>,
        p: Point,
        depth: u8,
        Glance {
            near,
            distance,
            light,
            blind,
        }: Glance,
    ) -> Option<Opening<'a>> {
        let zone = self.zones.parked.get(id)?;
        let cell = map.at(p)?;
        let items_show =
            !blind && (!has_flag(cell, "CONTAINER") || !has_flag(cell, "SEALED") && near);
        let vehicle = self.vehicle_in_zone(id, p);
        // A roof hides what is under it.
        let roofed = vehicle.is_some_and(|v| self.roofed_at(v, p));
        let shown = !blind && !roofed;
        Some(Opening {
            at: p,
            depth,
            cell,
            items: zone
                .ground
                .stack(p)
                .filter(|_| items_show && !roofed)
                .cloned()
                .unwrap_or_default(),
            monster: zone
                .monsters
                .iter()
                .find(|m| m.position == p && m.hp > 0)
                .filter(|m| shown && !self.hidden_at_distance(distance, m, light))
                .cloned(),
            resident: self
                .npc_in_zone(id, p)
                .filter(|_| shown)
                .map(|n| OpeningResident {
                    id: n.id,
                    name: n.name.clone(),
                    hostile: n.hostile,
                }),
            corpses: self
                .corpses_of(id)
                .filter(|c| c.position == p && items_show && !roofed)
                .map(|c| (c.monster.clone(), c.revive_at.is_some() && !c.pulped))
                .collect(),
            vehicle: vehicle.map(|v| v.id),
        })
    }

    /// Keep what was seen below in the memory of its floor, for the day the
    /// survivor walks there.
    pub(super) fn remember_openings(&mut self) {
        let Some(senses) = self.senses.as_ref() else {
            return;
        };
        let floors = self.floors_below();
        let mut news: Vec<(u8, u32, char, Cell<'a>)> = Vec::new();
        {
            let traces: Vec<Option<&super::Trace>> = floors
                .iter()
                .map(|id| senses.parked.get(id).map(std::sync::Arc::as_ref))
                .collect();
            self.glance_down(None, |_, map, p, depth, _| {
                let Some(trace) = traces.get(usize::from(depth)).copied().flatten() else {
                    return;
                };
                let Some(cell) = map.at(p) else {
                    return;
                };
                let Some(symbol) = cell
                    .furniture
                    .map(|f| f.symbol)
                    .or_else(|| map.terrain_symbol(p))
                else {
                    return;
                };
                let i = index(map, p);
                if trace.memory.get(&i) != Some(&symbol)
                    || !senses.same_kind(trace.kinds.at(i), cell)
                {
                    news.push((depth, i, symbol, cell));
                }
            });
        }
        if news.is_empty() {
            return;
        }
        let s = self.senses.as_mut().expect("checked");
        let mut near = 0;
        for (depth, i, symbol, cell) in news {
            let kind = s.kind(cell, near);
            near = kind;
            let trace = s
                .parked
                .get_mut(&floors[usize::from(depth)])
                .expect("checked");
            if trace.memory.get(&i) != Some(&symbol) || trace.kinds.at(i) != kind {
                std::sync::Arc::make_mut(trace).learn(i, symbol, kind);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        catalog::checkout::checkout, world::settlement::construction::aloft::FloorSource, Calendar,
        FieldKind, Survivor, Wave,
    };
    use anyhow::{Context, Result};
    use std::collections::BTreeSet;

    /// Brute-force unoptimized `clear_down` with no floor shortcuts or bbox culling.
    fn brute_force_openings(world: &World<'_>) -> BTreeSet<(Point, u8)> {
        let floors = world.floors_below();
        let maps: Vec<&Map<'_>> = floors.iter().filter_map(|id| world.zone_map(id)).collect();
        let pass = world.sight_pass();
        let from = pass.player;
        let limit = pass.max_range().min(VIEW);
        let penalty = world.weather().map_or(1., |w| w.sight_penalty);
        let lamp = if world.light_on() {
            pass.sight.own.max(super::super::LAMP)
        } else {
            pass.sight.own
        };
        let daylight = world.daylight();
        let mut lights: Vec<Option<Vec<field::Light>>> = vec![None; maps.len()];
        let mut found = BTreeSet::new();
        for p in square(&world.map, from, limit) {
            let mut depth = 0;
            while depth + 1 < maps.len() && open(maps[depth], maps.get(depth + 1).copied(), p) {
                depth += 1;
            }
            let floorless = depth + 1 == maps.len() && open(maps[depth], None, p);
            if depth == 0 || floorless || p == from || maps[depth].at(p).is_none() {
                continue;
            }
            let dx = i32::from(p.x) - i32::from(from.x);
            let dy = i32::from(p.y) - i32::from(from.y);
            let k = depth as u32;
            let holes = (0..k).all(|level| {
                let q = Point {
                    x: toward(from.x, dx, 2 * level + 1, 2 * k),
                    y: toward(from.y, dy, 2 * level + 1, 2 * k),
                };
                open(
                    maps[level as usize],
                    maps.get(level as usize + 1).copied(),
                    q,
                )
            });
            let total =
                (dx.unsigned_abs().max(dy.unsigned_abs()) as f32).max(LEVEL_SCALE * k as f32);
            let clear = holes
                && (1..total as u32).all(|s| {
                    let t = s as f32 / total;
                    let level = ((k as f32 * t - 0.5).ceil().max(0.) as usize).min(depth);
                    let q = Point {
                        x: (f32::from(from.x) + dx as f32 * t).round() as u16,
                        y: (f32::from(from.y) + dy as f32 * t).round() as u16,
                    };
                    q == p
                        || maps[level].at(q).is_some_and(Cell::transparent)
                            && world.environment.as_ref().map_or(true, |e| {
                                e.clear_on(&floors[level], level == 0, maps[level], q)
                            })
                });
            if !clear {
                continue;
            }
            let (id, map) = (floors[depth].as_str(), maps[depth]);
            let d = pass.shape.between(from, p);
            let light = world.senses.as_ref().map_or(100, |_| {
                let lit =
                    lights[depth].get_or_insert_with(|| field::lighting(map, world.optics()).0);
                let cell = lit[index(map, p) as usize];
                let sky = if world.level_of(id) < 0 { 0 } else { daylight };
                let mut light = cell.emitted.max(cell.sunlit(sky, pass.sun_up));
                light = light.max(world.optics().lamp(lamp, d, field::PORTABLE));
                world.environment.as_ref().map_or(light, |e| {
                    e.parked_light(id, map, p, pass.sight.glow, world.optics(), |_| light)
                })
            });
            if world.senses.is_some()
                && d > pass.reach.near()
                && !pass.reach.covers(light, f32::from(d) * penalty)
            {
                continue;
            }
            if world.zones.parked.contains_key(id) {
                found.insert((p, depth as u8));
            }
        }
        found
    }

    /// What: per-floor openness and opaque-field evaluation matches brute-force
    /// `clear_down` with thin smoke, thick smoke on active/middle/ground floors,
    /// and `SUN_ROOF_ABOVE` furniture below clear air. Why: ensures exhaust smoke
    /// shortcuts never drift from the exact 3D line-of-sight rules. How: climb to
    /// z=3 over ground with a tent canvas tile, add thin then thick smoke across
    /// all three floor positions, and assert set equality against the naive scan.
    #[test]
    fn per_floor_smoke_and_sun_roof_match_brute_force_clear_down() -> Result<()> {
        let data = &checkout().0;
        let pavement = Cell {
            terrain: data.terrain("t_pavement").context("pavement")?,
            furniture: None,
        };
        let canvas = Cell {
            terrain: data.terrain("t_pavement").context("pavement")?,
            furniture: Some(data.furniture("f_canvas_floor").context("canvas floor")?),
        };
        let roof_at = Point { x: 24, y: 20 };
        let cells = (0..40)
            .flat_map(|y| (0..40).map(move |x| Point { x, y }))
            .map(|p| if p == roof_at { canvas } else { pavement })
            .collect();
        let center = Point { x: 20, y: 20 };
        let mut world = World::new(Map::from_cells(data, 40, 40, cells), center)?;
        world.set_survivor(Survivor::new(data))?;
        world.enable_wave(Wave::CURRENT)?;
        world.enable_environment(Calendar::default(), 42)?;
        world.enable_senses(Calendar::default())?;
        world.enable_settlement(Calendar::default())?;

        // Climb three bare air floors above the ground.
        let ground = world.active_zone().to_owned();
        let mut top = ground.clone();
        for _ in 0..3 {
            top = world.ensure_floor(&top, Vertical::Up, FloorSource::Bare)?;
        }
        let mid = world.floor_id(&top, Vertical::Down).context("z=2")?;
        world.enter_zone(&top, None)?;

        let seen = |w: &World<'_>| -> BTreeSet<(Point, u8)> {
            w.gaze()
                .openings()
                .into_iter()
                .map(|o| (o.at, o.depth))
                .collect()
        };

        // Baseline: clear air, with SUN_ROOF_ABOVE hiding `roof_at` and the
        // ray crossing it to `(25, 20)`, while adjacent `(24, 21)` stays visible.
        let clear = seen(&world);
        assert_eq!(clear, brute_force_openings(&world));
        assert!(!clear.contains(&(roof_at, 3)));
        assert!(!clear.contains(&(Point { x: 25, y: 20 }, 3)));
        assert!(clear.contains(&(Point { x: 24, y: 21 }, 3)));

        // Thin smoke (intensity 1, transparent) on the active floor hides nothing.
        for p in [center, Point { x: 18, y: 20 }, Point { x: 22, y: 21 }] {
            world.thicken_field(p, FieldKind::Smoke, 1)?;
        }
        assert_eq!(seen(&world), clear);
        assert_eq!(seen(&world), brute_force_openings(&world));

        // Thick smoke on active floor (level 0), middle floor (level 1), and ground (level 3).
        world.thicken_field(Point { x: 17, y: 20 }, FieldKind::Smoke, 3)?;
        world
            .with_parked_area(&mid, |w| {
                w.thicken_field(Point { x: 20, y: 16 }, FieldKind::Smoke, 3)
            })
            .context("mid floor")??;
        world
            .with_parked_area(&ground, |w| {
                w.thicken_field(Point { x: 27, y: 20 }, FieldKind::Smoke, 3)
            })
            .context("ground floor")??;
        let hazy = seen(&world);
        assert!(hazy.len() < clear.len());
        assert_eq!(hazy, brute_force_openings(&world));
        Ok(())
    }

    /// What: a non-deck vehicle on an open-air floor hides the lower floor
    /// directly beneath every square it occupies and keeps empty air open.
    /// Why: BN `map::supports_above` treats `veh_at(p).has_value()` as solid
    /// support so flying aircraft hulls never show ground grass through them.
    /// How: place a wooden cart on `z=1` over pavement on `z=0`, check the
    /// occupied square is omitted from `openings()`, and an adjacent empty
    /// square remains visible below.
    #[test]
    fn non_deck_vehicle_hides_lower_floor_through_hull() -> Result<()> {
        let (data, _) = checkout();
        let pavement = Cell {
            terrain: data.terrain("t_pavement").context("pavement")?,
            furniture: None,
        };
        let cells = vec![pavement; 20 * 20];
        let origin = Point { x: 10, y: 10 };
        let hull = Point { x: 12, y: 10 };
        let beside = Point { x: 12, y: 11 };
        let mut world = World::new(Map::from_cells(data, 20, 20, cells), origin)?;
        world.set_survivor(Survivor::new(data))?;
        world.enable_wave(Wave::CURRENT)?;
        world.enable_environment(Calendar::default(), 42)?;
        world.enable_senses(Calendar::default())?;
        world.enable_settlement(Calendar::default())?;
        world.enable_vehicles(data.vehicle_catalog()?, Calendar::default())?;

        let ground = world.active_zone().to_owned();
        let air = world.ensure_floor(&ground, Vertical::Up, FloorSource::Bare)?;
        let id = world.spawn_vehicle("shopping_cart", hull, crate::Direction::East, 0)?;
        world.enter_zone(&air, None)?;

        let before: BTreeSet<(Point, u8)> = world
            .gaze()
            .openings()
            .into_iter()
            .map(|o| (o.at, o.depth))
            .collect();
        assert!(before.contains(&(hull, 1)));
        assert!(before.contains(&(beside, 1)));

        assert!(world.set_vehicle_zone_for_test(id, air));
        let after: BTreeSet<(Point, u8)> = world
            .gaze()
            .openings()
            .into_iter()
            .map(|o| (o.at, o.depth))
            .collect();
        assert!(!after.contains(&(hull, 1)));
        assert!(after.contains(&(beside, 1)));
        Ok(())
    }

    /// What: a vehicle headlight on a dark lower floor illuminates squares
    /// viewed through an opening above when `W_OPENINGS_LIGHT` is active,
    /// while older waves keep the legacy integer `field::lighting` path
    /// that ignores vehicle beams. Why: `#206` tracks `openings.rs` still
    /// using `field::lighting` instead of `LightMap`. How: park a powered
    /// car facing east at midnight on `z=0`, stand at `(2, 10)` on `z=1`
    /// bare air, and check a beam-lit square far east of dark-vision range.
    #[test]
    fn lower_floor_headlight_lights_opening_on_float_lightmap() -> Result<()> {
        let (data, _) = checkout();
        let pavement = Cell {
            terrain: data.terrain("t_pavement").context("pavement")?,
            furniture: None,
        };
        let target = Point { x: 18, y: 10 };
        let run = |wave: Wave| -> Result<bool> {
            let cells = vec![pavement; 30 * 20];
            let origin = Point { x: 2, y: 10 };
            let mut world = World::new(Map::from_cells(data, 30, 20, cells), origin)?;
            world.set_survivor(Survivor::new(data))?;
            world.enable_wave(wave)?;
            let night = Calendar::new(60, 0, 30).unwrap();
            world.enable_environment(night, 42)?;
            world.enable_senses(night)?;
            world.enable_settlement(night)?;
            world.enable_vehicles(data.vehicle_catalog()?, night)?;
            let id =
                world.spawn_vehicle("car", Point { x: 6, y: 10 }, crate::Direction::East, 100)?;
            world.vehicle_mut(id).lights_on = true;
            world.refresh_vehicle_sight();
            let ground = world.active_zone().to_owned();
            let air = world.ensure_floor(&ground, Vertical::Up, FloorSource::Bare)?;
            world.enter_zone(&air, None)?;
            Ok(world
                .gaze()
                .openings()
                .into_iter()
                .any(|o| o.at == target && o.depth == 1))
        };

        assert!(run(Wave::CURRENT)?);
        assert!(!run(Wave::of_release("0.233.0").unwrap())?);
        Ok(())
    }
}
