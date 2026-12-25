//! Opaque panels and active lamps are derived from working mounts. Cache
//! them per zone so the map renderer only scans the small set of lights.

use std::collections::BTreeSet;

use super::{
    lamps::{self, Beam, Spread},
    World,
};
use crate::{Map, Point};

#[derive(Clone, Debug)]
struct Lamp {
    at: Point,
    dx: i32,
    dy: i32,
    beam: Beam,
}

#[derive(Clone, Debug, Default)]
pub(in crate::world) struct VehicleSight {
    opaque: BTreeSet<Point>,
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
            lamp.beam.covers([dx, dy], [lamp.dx, lamp.dy])
                && map.sees(lamp.at, p)
                && self.clear(lamp.at, p)
        })
    }
}

impl World<'_> {
    pub(in crate::world) fn refresh_vehicle_sight(&mut self) {
        let Some(fleet) = &self.fleet else { return };
        let each = self.in_wave(crate::world::gates::B_VEHICLE_PARTS);
        let mut sight = VehicleSight::default();
        for v in self.vehicles().filter(|v| v.zone == self.active_zone()) {
            let lit = v.lights_on && self.vehicle_supplied(&fleet.state, v);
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
                let wired =
                    lit && def.epower < 0 && def.flags.iter().any(|f| f.ends_with("_LIGHT"));
                if wired || part.systems.lit.is_some() {
                    sight.lamps.push(Lamp {
                        at,
                        dx: i32::from(heading.x) - 1,
                        dy: i32::from(heading.y) - 1,
                        beam: if each {
                            lamps::beam(def)
                        } else {
                            Beam {
                                reach: 12,
                                spread: if def.flags.contains("CIRCLE_LIGHT") {
                                    Spread::Circle
                                } else {
                                    Spread::Quarter
                                },
                            }
                        },
                    });
                }
            }
        }
        self.fleet.as_mut().expect("enabled").sight = sight;
        self.bump_topology_epoch();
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

    /// A square of a vehicle on this floor that is under cover on all sides.
    pub(in crate::world) fn inside_at(&self, p: Point) -> bool {
        self.vehicle_at(p).is_some_and(|v| self.vehicle_cover(v, p))
    }

    /// Out of the weather. BN asks no boardable part for that, only cover.
    pub(in crate::world) fn under_vehicle_cover(&self) -> bool {
        self.inside_vehicle()
            || self.in_wave(crate::world::gates::VEH_ACCESS_DOORS) && self.inside_at(self.player)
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
                let mut parts = v.parts.iter();
                parts.find(|p| data.parts()[&p.part].flags.contains("CARGO"))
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
