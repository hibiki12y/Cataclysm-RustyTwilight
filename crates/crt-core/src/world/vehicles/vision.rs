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
            for (part, def) in v.working(&fleet.data) {
                let Some(at) = v.position(part.offset) else {
                    continue;
                };
                if def.flags.contains("OPAQUE") {
                    sight.opaque.insert(at);
                }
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
    pub(in crate::world) fn inside_vehicle(&self) -> bool {
        self.boarded_vehicle().is_some() && self.inside_at(self.player)
    }

    /// vehicle::refresh_insides checks the four neighboring mounts in
    /// vehicle coordinates. A broken roof or side leaves the tile exposed.
    pub(in crate::world) fn inside_at(&self, p: Point) -> bool {
        let Some(v) = self.vehicle_at(p) else {
            return false;
        };
        let data = &self.fleet.as_ref().expect("a vehicle").data;
        let Some([x, y]) = v.working(data).find_map(|(part, d)| {
            (d.flags.contains("ROOF") && v.position(part.offset) == Some(p)).then_some(part.offset)
        }) else {
            return false;
        };
        [[1, 0], [-1, 0], [0, 1], [0, -1]]
            .into_iter()
            .all(|[dx, dy]| {
                v.working(data).any(|(part, d)| {
                    i32::from(part.offset[0]) == i32::from(x) + dx
                        && i32::from(part.offset[1]) == i32::from(y) + dy
                        && (d.flags.contains("ROOF") || d.flags.contains("OBSTACLE"))
                })
            })
    }

    /// The tile of the part that holds the stowed item `id` on this floor, and
    /// whether that part is `COVERED`.
    pub(in crate::world) fn cargo_tile(&self, id: u64) -> Option<(Point, bool)> {
        let v = self
            .vehicles()
            .find(|v| v.zone == self.active_zone() && v.cargo.contains(&id))?;
        let data = &self.fleet.as_ref()?.data;
        let at = v.cargo.iter().position(|&i| i == id);
        let part = at
            .and_then(|i| v.cargo_parts.get(i))
            .and_then(|&i| v.parts.get(i))
            .or_else(|| {
                let parts = v.parts.iter();
                parts
                    .filter(|p| data.parts()[&p.part].flags.contains("CARGO"))
                    .next()
            })?;
        let covered = data.parts()[&part.part].flags.contains("COVERED");
        Some((v.position(part.offset)?, covered))
    }

    /// Put `new` into the hold of the stowed item `beside`, or take `beside`
    /// out of it. The item tables are the caller's.
    pub(in crate::world) fn change_hold(&mut self, beside: u64, new: Option<u64>) {
        let Some(fleet) = &mut self.fleet else {
            return;
        };
        for v in &mut fleet.state.vehicles {
            let Some(i) = v.cargo.iter().position(|&n| n == beside) else {
                continue;
            };
            let part = v.cargo_parts.get(i).copied();
            match new {
                Some(id) => {
                    v.cargo.insert(i + 1, id);
                    if let Some(part) = part {
                        v.cargo_parts.insert(i + 1, part);
                    }
                }
                None => {
                    v.cargo.remove(i);
                    if part.is_some() {
                        v.cargo_parts.remove(i);
                    }
                }
            }
        }
    }
}
