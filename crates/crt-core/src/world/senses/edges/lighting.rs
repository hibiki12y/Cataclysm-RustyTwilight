//! Light crossing a horizontal map boundary. Use the original source and
//! distance for every ray, never a second source at the crossing itself.

use super::{
    slot, Cell, Map, Optics, Patch, Point, SightPass, Window, World, FIXED, PORTABLE, VIEW, WIDTH,
};
use crate::world::{gates, vehicles::Lamp};
use std::{collections::BTreeMap, sync::Arc};

#[derive(Clone, Copy)]
pub(super) enum Source {
    Fixed(u16),
    Portable(u16),
    Vehicle(Lamp),
}

impl Source {
    fn radius(self, optics: Optics) -> i16 {
        (match self {
            Self::Fixed(power) => optics.span(power, FIXED),
            Self::Portable(power) => optics.span(power, PORTABLE),
            Self::Vehicle(lamp) => lamp.reach(),
        }) as i16
    }

    fn fixed(cell: Cell<'_>) -> Option<Self> {
        let power = cell
            .terrain
            .light_emitted
            .max(cell.furniture.map_or(0, |f| f.light_emitted));
        (power != 0).then_some(Self::Fixed(power))
    }

    /// Clip the source's native range to the destination. The source itself
    /// may have negative coordinates when it belongs to a neighboring area.
    fn cast(
        self,
        [sx, sy]: [i16; 2],
        [width, height]: [u16; 2],
        optics: Optics,
        mut visit: impl FnMut([u16; 2], u8),
    ) {
        let r = self.radius(optics);
        for y in (sy - r).max(0)..=(sy + r).min(height as i16 - 1) {
            for x in (sx - r).max(0)..=(sx + r).min(width as i16 - 1) {
                let d = optics.shape.length(x.abs_diff(sx), y.abs_diff(sy));
                let value = match self {
                    Self::Vehicle(lamp) => lamp.light([i32::from(x - sx), i32::from(y - sy)]),
                    Self::Fixed(power) => optics.lamp(power, d, FIXED),
                    Self::Portable(power) => optics.lamp(power, d, PORTABLE),
                };
                if value > 0 {
                    visit([x as u16, y as u16], value);
                }
            }
        }
    }
}

impl World<'_> {
    /// The moving sources that belong to a parked area. Its clock has not
    /// advanced by looking at it, so use the same timers and wave gates as
    /// the local light pass.
    fn parked_sources(&self, id: &str, mut emit: impl FnMut(Point, Source)) {
        self.parked_glows(id, |p, power| emit(p, Source::Portable(power)));
        for lamp in self.vehicle_lamps(id) {
            emit(lamp.at, Source::Vehicle(lamp));
        }
    }

    /// The same without vehicles.
    pub(in crate::world::senses) fn parked_glows(
        &self,
        id: &str,
        mut emit: impl FnMut(Point, u16),
    ) {
        let (Some(area), Some(senses)) = (self.zones.parked.get(id), &self.senses) else {
            return;
        };
        if self.in_wave(gates::COMBAT_STEALTH_AND_GLOW) {
            for m in area.monsters.iter().filter(|m| m.hp > 0) {
                let mut power = self.monster_def(m).map_or(0, |d| d.traits.glow);
                if m.burning_until() > self.elapsed_moves() {
                    power = power.max(super::super::creatures::BURNING_GLOW);
                }
                if power > 0 {
                    emit(m.position, power);
                }
            }
        }
        for n in self.npcs().filter(|n| n.zone == id && n.alive()) {
            if self
                .resident_conditions(n.id)
                .contains_key(&crate::CombatCondition::Glowing)
            {
                emit(n.position, crate::world::tactics::GOO_GLOW);
            }
        }
        let fixed = self
            .active_tools_enabled()
            .then_some(&senses.fixed_tool_lights);
        let passive = senses.passive.as_ref().map(|lights| &lights.kinds);
        if fixed.is_some() || passive.is_some() {
            for (p, items) in area.ground.piles() {
                if let Some(power) = items
                    .iter()
                    .filter_map(|(kind, _)| {
                        passive
                            .and_then(|k| k.get(kind))
                            .or_else(|| fixed.and_then(|k| k.get(kind)))
                    })
                    .max()
                {
                    emit(p, *power);
                }
            }
        }
    }
}

impl Window<'_> {
    /// Record the sources with their window positions. Wait until the last
    /// patch has supplied its walls, smoke and vehicle panels before casting.
    pub(super) fn collect_sources(
        &mut self,
        world: &World<'_>,
        pass: &SightPass,
        patch: &Patch,
        id: &str,
        fields: &[(Point, u8)],
    ) {
        let mut add = |p, source| {
            if let Some(at) = patch.project(p) {
                self.sources.push((at, source));
            }
        };
        for &(p, power) in fields {
            add(p, Source::Fixed(u16::from(power)));
        }
        if id == world.active_zone() {
            for &(p, power) in &pass.sight.passive.ground {
                add(p, Source::Portable(power));
            }
            if let Some(senses) = &world.senses {
                for &(p, power) in &senses.spill {
                    add(p, Source::Portable(u16::from(power)));
                }
            }
            for lamp in world.vehicle_lamps(id) {
                add(lamp.at, Source::Vehicle(lamp));
            }
        } else {
            world.parked_sources(id, add);
        }
    }

    pub(super) fn cast_sources(&mut self) {
        for (i, square) in self.squares.iter().enumerate() {
            if let Some(source) = square.cell.and_then(Source::fixed) {
                self.sources
                    .push(([i as u16 % WIDTH, i as u16 / WIDTH], source));
            }
        }
        for &(from, source) in &self.sources {
            source.cast(
                from.map(|n| n as i16),
                [WIDTH; 2],
                self.optics,
                |to, value| {
                    let target = &mut self.squares[slot(to)];
                    if target.cell.is_some()
                        && value > target.light
                        && crt_kernel::los_ray(&self.opaque, from, to)
                    {
                        target.light = value;
                    }
                },
            );
        }
    }
}

/// Adjacent areas are always the same size as the active native map.
type Neighbors<'w, 'a> = BTreeMap<[i16; 2], (&'w str, &'w Map<'a>)>;

impl World<'_> {
    /// Only generate the incoming light grid for a populated neighboring
    /// area that actually has a source within range. This is called once at
    /// observation, never by a per-square visibility or light query.
    pub(in crate::world::senses) fn update_edge_light(&mut self) {
        if self.scenario_origin().is_none() || self.senses.is_none() || self.casts_light() {
            return;
        }
        let next = self.incoming_edge_light();
        let s = self.senses.as_mut().expect("senses enabled");
        if *s.edge_light != next {
            s.edge_light = Arc::new(next);
            s.observed = None;
            self.bump_sight_epoch();
        }
    }

    fn incoming_edge_light(&self) -> Vec<u8> {
        let Some(floor) = &self.map.native else {
            return Vec::new();
        };
        let [x, y, z] = floor.origin;
        let w = self.map.width() as i16;
        let h = self.map.height() as i16;
        let mut areas = Neighbors::new();
        let mut emitters = Vec::new();
        let optics = self.optics();
        // Older worlds lit sixteen squares at most.
        let reach = if optics.indoors { VIEW } else { FIXED };
        let margin = reach as i16;
        for (id, area) in &self.zones.parked {
            let Some(neighbor) = &area.map.native else {
                continue;
            };
            let [qx, qy, qz] = neighbor.origin;
            if z != qz || x.abs_diff(qx) > w as u32 || y.abs_diff(qy) > h as u32 {
                continue;
            }
            let dx = (qx - x) as i16;
            let dy = (qy - y) as i16;
            areas.insert([dx, dy], (id.as_str(), &area.map));
            let mut add = |p: Point, source: Source| {
                let (sx, sy) = (dx + p.x as i16, dy + p.y as i16);
                let r = source.radius(optics);
                if (-r..w + r).contains(&sx) && (-r..h + r).contains(&sy) {
                    emitters.push(([sx, sy], source));
                }
            };
            // Fixed lamps outside this strip cannot illuminate the active area.
            for j in (-margin - dy).max(0)..(h + margin - dy).min(h) {
                for i in (-margin - dx).max(0)..(w + margin - dx).min(w) {
                    let p = Point {
                        x: i as u16,
                        y: j as u16,
                    };
                    if let Some(source) = area.map.at(p).and_then(Source::fixed) {
                        add(p, source);
                    }
                }
            }
            if let Some(env) = &self.environment {
                for (p, power) in env.parked_glowing_fields(id, &area.map, self.field_glow()) {
                    add(p, Source::Fixed(u16::from(power)));
                }
            }
            self.parked_sources(id, add);
        }
        if emitters.is_empty() {
            return Vec::new();
        }
        areas.insert([0, 0], (self.active_zone(), &self.map));
        let dims = [self.map.width(), self.map.height()];
        let width = usize::from(dims[0] + 2 * reach);
        let mut flags = vec![0u8; width * usize::from(dims[1] + 2 * reach)];
        let index = |p: Point| usize::from(p.y) * width + usize::from(p.x);
        let shifted = |x: i16, y: i16| Point {
            x: (x + margin) as u16,
            y: (y + margin) as u16,
        };
        for (&[dx, dy], &(id, _)) in &areas {
            if id != self.active_zone() {
                for p in self.parked_vehicle_occluders(id) {
                    let at = shifted(dx + p.x as i16, dy + p.y as i16);
                    if at.x < dims[0] + 2 * reach && at.y < dims[1] + 2 * reach {
                        flags[index(at)] = 2;
                    }
                }
            }
        }
        // Resolve only the ray interiors that a source actually touches.
        // Missing areas are opaque, including the two sides of a corner.
        let mut clear = |p: Point| {
            let flag = &mut flags[index(p)];
            if *flag == 0 {
                let (sx, sy) = (p.x as i16 - margin, p.y as i16 - margin);
                let (i, j) = (sx.rem_euclid(w), sy.rem_euclid(h));
                let offset = [sx - i, sy - j];
                let active = offset == [0, 0];
                let at = Point {
                    x: i as u16,
                    y: j as u16,
                };
                let open = areas.get(&offset).is_some_and(|&(id, map)| {
                    map.at(at).is_some_and(Cell::transparent)
                        && (!active || !self.vehicle_opaque(at))
                        && self
                            .environment
                            .as_ref()
                            .map_or(true, |e| e.clear_on(id, active, map, at))
                });
                *flag = if open { 1 } else { 2 };
            }
            *flag == 1
        };
        let mut lights = vec![0u8; usize::from(dims[0]) * usize::from(dims[1])];
        for (at @ [sx, sy], source) in emitters {
            let from = shifted(sx, sy);
            source.cast(at, dims, optics, |[x, y], value| {
                let tile = &mut lights[usize::from(y) * usize::from(dims[0]) + usize::from(x)];
                let to = Point {
                    x: x + reach,
                    y: y + reach,
                };
                if value > *tile && from.line_to(to).all(|p| p == to || clear(p)) {
                    *tile = value;
                }
            });
        }
        lights
    }
}
