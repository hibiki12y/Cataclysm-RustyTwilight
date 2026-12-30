//! Looking down through open air: the floors below a ledge, a roof edge or a
//! hole (`map::build_seen_cache`). A parked floor shows in its last state and
//! no time passes on it. A floor that nobody has visited is only empty air,
//! because a look never generates one.

use super::{distance, field, index, square, SightPass, World, VIEW};
use crate::{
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

pub(super) fn open(map: &Map<'_>, beneath: Option<&Map<'_>>, p: Point) -> bool {
    map.at(p)
        .is_some_and(|c| has_flag(c, "NO_FLOOR") || has_flag(c, "Z_TRANSPARENT"))
        && !beneath
            .and_then(|m| m.at(p))
            .and_then(|c| c.furniture)
            .is_some_and(|f| f.flags.contains("SUN_ROOF_ABOVE"))
}

impl<'a> World<'a> {
    /// The active floor and the visited floors straight below it.
    fn floors_below(&self) -> Vec<String> {
        let mut floors = vec![self.active_zone().to_owned()];
        while floors.len() <= MAX_DEPTH {
            let Some(next) = self.floor_beside(&floors[floors.len() - 1], Vertical::Down) else {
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

    /// Which floors are nothing but clear air around `from`. A look passes
    /// them without a test.
    fn clear_floors(
        &self,
        floors: &[String],
        maps: &[&Map<'a>],
        from: Point,
        range: u16,
    ) -> Vec<bool> {
        let clear = |level: usize| {
            let map = maps[level];
            let mut last = None;
            self.environment
                .as_ref()
                .map_or(true, |e| e.bare_on(&floors[level], level == 0))
                && square(map, from, range).all(|p| {
                    map.at(p).is_some_and(|c| {
                        let same = last.is_some_and(|t| std::ptr::eq(t, c.terrain));
                        let air = c.furniture.is_none()
                            && (same || c.transparent() && has_flag(c, "NO_FLOOR"));
                        last = Some(c.terrain);
                        air
                    })
                })
        };
        (0..maps.len()).map(clear).collect()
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
        let mut lights: Vec<Option<Vec<field::Light>>> = vec![None; maps.len()];
        let clear = self.clear_floors(&floors, &maps, from, limit.min(VIEW));
        for p in square(&self.map, from, limit.min(VIEW)) {
            let mut depth = 0;
            while depth + 1 < maps.len()
                && (clear[depth] && clear[depth + 1]
                    || open(maps[depth], maps.get(depth + 1).copied(), p))
            {
                depth += 1;
            }
            // Down to the first floor. Air over an unvisited floor stays air.
            let floorless = depth + 1 == maps.len() && open(maps[depth], None, p);
            if depth == 0 || floorless || p == from || maps[depth].at(p).is_none() {
                continue;
            }
            if !self.clear_down(from, (&floors, &maps, &clear), p, depth) {
                continue;
            }
            let (id, map) = (floors[depth].as_str(), maps[depth]);
            let d = pass.shape.between(from, p);
            let light = self.senses.as_ref().map_or(100, |_| {
                let lit =
                    lights[depth].get_or_insert_with(|| field::lighting(map, self.optics()).0);
                let cell = lit[index(map, p) as usize];
                let sky = if self.level_of(id) < 0 { 0 } else { daylight };
                let mut light = cell.emitted.max(cell.sunlit(sky, pass.sun_up));
                light = light.max(self.optics().lamp(lamp, d, field::PORTABLE));
                self.environment.as_ref().map_or(light, |e| {
                    e.parked_light(id, map, p, sight.glow, self.optics(), |_| light)
                })
            });
            if self.senses.is_some()
                && d > pass.reach.near()
                && !pass.reach.covers(light, f32::from(d) * penalty)
            {
                continue;
            }
            let sight = Glance {
                near: distance(from, p) <= 1,
                distance: d,
                light,
                blind,
            };
            if self.zones.parked.contains_key(id) {
                see(id, map, p, depth as u8, sight);
            }
        }
    }

    /// Whether the straight line to the square `depth` floors down passes
    /// only through air and clear squares (`is_3d_clear`). Floors that
    /// are `clear` have nothing else.
    fn clear_down(
        &self,
        from: Point,
        (floors, maps, clear): (&[String], &[&Map<'a>], &[bool]),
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
            let p = point(2 * level + 1, 2 * k);
            let level = level as usize;
            if clear[level] && clear.get(level + 1) == Some(&true) {
                continue;
            }
            if !open(maps[level], maps.get(level + 1).copied(), p) {
                return false;
            }
        }
        let total = (dx.unsigned_abs().max(dy.unsigned_abs()) as f32).max(LEVEL_SCALE * k as f32);
        let steps = total as u32;
        (1..steps).all(|s| {
            let t = s as f32 / total;
            let level = ((k as f32 * t - 0.5).ceil().max(0.) as usize).min(depth);
            if clear[level] {
                return true;
            }
            let p = Point {
                x: (f32::from(from.x) + dx as f32 * t).round() as u16,
                y: (f32::from(from.y) + dy as f32 * t).round() as u16,
            };
            p == to
                || maps[level].at(p).is_some_and(Cell::transparent)
                    && self.environment.as_ref().map_or(true, |e| {
                        e.clear_on(&floors[level], level == 0, maps[level], p)
                    })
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
        let mut news: Vec<(u8, u32, char, Cell<'a>)> = Vec::new();
        self.glance_down(None, |id, map, p, depth, _| {
            let Some(cell) = map.at(p) else {
                return;
            };
            let symbol = cell
                .furniture
                .map(|f| f.symbol)
                .or_else(|| map.terrain_symbol(p));
            let i = index(map, p);
            let senses = self.senses.as_ref();
            let trace = senses.and_then(|s| s.parked.get(id));
            if let (Some(symbol), Some(s), Some(trace)) = (symbol, senses, trace) {
                if trace.memory.get(&i) != Some(&symbol) || !s.same_kind(trace.kinds.at(i), cell) {
                    news.push((depth, i, symbol, cell));
                }
            }
        });
        if news.is_empty() {
            return;
        }
        let floors = self.floors_below();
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
