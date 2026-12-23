//! Opaque panels and active lamps are derived from working mounts. Cache
//! them per zone so the map renderer only scans the small set of lights.

use std::collections::HashSet;

use super::World;
use crate::{Map, Point};

#[derive(Clone, Debug)]
struct Lamp {
    at: Point,
    dx: i32,
    dy: i32,
    circle: bool,
}

#[derive(Clone, Debug, Default)]
pub(in crate::world) struct VehicleSight {
    opaque: HashSet<Point>,
    lamps: Vec<Lamp>,
}

impl VehicleSight {
    pub(in crate::world) fn clear(&self, from: Point, to: Point) -> bool {
        self.opaque.is_empty()
            || from
                .line_to(to)
                .all(|p| p == to || !self.opaque.contains(&p))
    }

    pub(in crate::world) fn illuminates(&self, map: &Map, p: Point) -> bool {
        self.lamps.iter().any(|lamp| {
            let dx = i32::from(p.x) - i32::from(lamp.at.x);
            let dy = i32::from(p.y) - i32::from(lamp.at.y);
            dx.abs().max(dy.abs()) <= 12
                && (lamp.circle
                    || dx * lamp.dx + dy * lamp.dy >= (dy * lamp.dx - dx * lamp.dy).abs())
                && map.sees(lamp.at, p)
                && self.clear(lamp.at, p)
        })
    }
}

impl World<'_> {
    pub(in crate::world) fn refresh_vehicle_sight(&mut self) {
        let Some(fleet) = &self.fleet else { return };
        let mut sight = VehicleSight::default();
        for v in self.vehicles().filter(|v| v.zone == self.active_zone()) {
            let lit = v.lights_on && fleet.state.supplied(v);
            let heading = Point { x: 1, y: 1 }.neighbor(v.facing).expect("neighbor");
            sight.opaque.extend(
                (0..v.parts.len())
                    .filter(|&i| v.hides(&fleet.data, i))
                    .filter_map(|i| v.position(v.parts[i].offset)),
            );
            for (part, def) in v.working(&fleet.data) {
                let Some(at) = v.position(part.offset) else {
                    continue;
                };
                if lit && def.epower < 0 && def.flags.iter().any(|f| f.ends_with("_LIGHT")) {
                    sight.lamps.push(Lamp {
                        at,
                        dx: i32::from(heading.x) - 1,
                        dy: i32::from(heading.y) - 1,
                        circle: def.flags.contains("CIRCLE_LIGHT"),
                    });
                }
            }
        }
        self.fleet.as_mut().expect("enabled").sight = sight;
        self.invalidate_visibility();
    }

    pub fn vehicle_opaque(&self, p: Point) -> bool {
        self.fleet
            .as_ref()
            .is_some_and(|f| f.sight.opaque.contains(&p))
    }

    pub fn sees(&self, from: Point, to: Point) -> bool {
        self.map.sees(from, to)
            && self
                .fleet
                .as_ref()
                .map_or(true, |f| f.sight.clear(from, to))
    }

    pub fn vehicle_illuminates(&self, p: Point) -> bool {
        self.fleet
            .as_ref()
            .is_some_and(|f| f.sight.illuminates(&self.map, p))
    }
}

impl World<'_> {
    /// In a vehicle and under cover on all sides.
    pub(in crate::world) fn inside_vehicle(&self) -> bool {
        self.in_vehicle()
            && self
                .boarded_vehicle()
                .or_else(|| self.vehicle_at(self.player))
                .is_some_and(|v| self.vehicle_cover(v, self.player))
    }

    /// Out of the weather. BN asks no boardable part for that, only cover.
    pub(in crate::world) fn under_vehicle_cover(&self) -> bool {
        self.inside_vehicle()
            || self.in_wave(crate::world::gates::VEH_ACCESS_DOORS)
                && self
                    .vehicle_at(self.player)
                    .is_some_and(|v| self.vehicle_cover(v, self.player))
    }
}
