//! Opaque panels, active lamps, and active-zone tile occupancy are derived
//! from working mounts. Cache them per zone so movement, combat, LOS, and the
//! map renderer use O(1) lookups instead of scanning the fleet.

use std::collections::BTreeMap;

use super::{
    lamps::{self, Beam, Spread},
    VehicleCatalog, VehiclePart, World,
};
use crate::{
    catalog::flags::PartFlags,
    world::senses::{Optics, PORTABLE},
    Point,
};

pub(super) const TILE_OPAQUE: u8 = 1 << 0;
pub(super) const TILE_BARRIER: u8 = 1 << 1;
pub(super) const TILE_AISLE: u8 = 1 << 2;
pub(super) const TILE_SLANT_WALL: u8 = 1 << 3;
pub(super) const TILE_BOARDABLE: u8 = 1 << 4;
pub(super) const TILE_COVERED: u8 = 1 << 5;

#[derive(Clone, Copy, Debug)]
pub(super) struct VehTile {
    pub(super) vehicle_id: u32,
    pub(super) mount: [i16; 2],
    pub(super) mask: u8,
}

#[derive(Clone, Copy, Debug)]
pub(in crate::world) struct Lamp {
    pub(in crate::world) at: Point,
    dx: i32,
    dy: i32,
    beam: Beam,
    power: u16,
    optics: Optics,
}

impl Lamp {
    fn on_mount(
        data: &VehicleCatalog,
        part: &VehiclePart,
        at: Point,
        heading: Point,
        lit: bool,
        each: bool,
        optics: Optics,
    ) -> Option<Self> {
        if part.hp == 0 {
            return None;
        }
        let def = data.part_def(part);
        let wired = lit && def.epower < 0 && def.flag_bits.has(PartFlags::ANY_LIGHT);
        (wired || part.systems.lit.is_some()).then(|| Self {
            at,
            dx: i32::from(heading.x) - 1,
            dy: i32::from(heading.y) - 1,
            optics,
            power: lamps::power(def) as u16,
            beam: if each {
                lamps::beam(def, optics.indoors)
            } else {
                Beam {
                    reach: 12,
                    spread: if def.flag_bits.has(PartFlags::CIRCLE_LIGHT) {
                        Spread::Circle
                    } else {
                        Spread::Quarter
                    },
                }
            },
        })
    }

    pub(in crate::world) fn covers(self, delta: [i32; 2]) -> bool {
        self.beam
            .covers(delta, [self.dx, self.dy], self.optics.shape)
    }

    /// The light on the square this far from the lamp. Older worlds had full
    /// light in the whole beam.
    pub(in crate::world) fn light(self, delta: [i32; 2]) -> u8 {
        if !self.covers(delta) {
            0
        } else if self.optics.indoors {
            let [dx, dy] = delta.map(|n| n.unsigned_abs() as u16);
            let range = self.optics.shape.length(dx, dy);
            self.optics.lamp(self.power, range, PORTABLE)
        } else {
            100
        }
    }

    /// `veh_luminance`: every headlight shines with the light of all of them,
    /// where each one after the first adds a little less.
    fn join(lamps: &mut [Self]) {
        let Some(optics) = lamps.first().map(|l| l.optics).filter(|o| o.indoors) else {
            return;
        };
        let cone = |l: &Self| matches!(l.beam.spread, Spread::Narrow | Spread::Quarter);
        let cones = lamps.iter().filter(|l| cone(l));
        let (sum, _) = cones.fold((0., 1.), |(sum, share), l| {
            (sum + f64::from(l.power) / share, share * 1.1)
        });
        for lamp in lamps {
            if cone(lamp) {
                lamp.power = sum as u16;
            }
            lamp.beam.reach = optics.span(lamp.power, PORTABLE);
        }
    }

    pub(in crate::world) fn reach(self) -> u16 {
        self.beam.reach
    }
}

#[derive(Clone, Debug, Default)]
pub(in crate::world) struct VehicleSight {
    zone: String,
    width: u16,
    height: u16,
    has_opaque: bool,
    pub(super) has_overlap: bool,
    tiles: Vec<Option<VehTile>>,
    lamps: Vec<Lamp>,
    /// The squares that hide what is behind them.
    panels: Vec<Point>,
    /// Lamps of worlds whose light follows BN, see `beacons`.
    pub(super) lanterns: Vec<super::beacons::Lantern>,
    /// Active-zone tile indices per vehicle id, to detect moved/turned hulls.
    footprints: BTreeMap<u32, Vec<u32>>,
    /// Former tile indices of vehicles that moved or turned since `observe()`.
    pub(in crate::world) moved_from: BTreeMap<u32, Vec<u32>>,
    /// Former `(zone, vehicle_id, tiles)` for vehicles that left their zone.
    pub(in crate::world) departed: Vec<(String, u32, Vec<u32>)>,
}

impl VehicleSight {
    #[inline]
    pub(super) fn tile_at(&self, p: Point) -> Option<VehTile> {
        if p.x >= self.width || p.y >= self.height {
            return None;
        }
        let idx = usize::from(p.y) * usize::from(self.width) + usize::from(p.x);
        self.tiles.get(idx).copied().flatten()
    }

    #[inline]
    fn opaque_at(&self, p: Point) -> bool {
        self.tile_at(p).is_some_and(|t| t.mask & TILE_OPAQUE != 0)
    }

    pub(in crate::world) fn clear(&self, from: Point, to: Point) -> bool {
        !self.has_opaque || from.line_to(to).all(|p| p == to || !self.opaque_at(p))
    }

    /// The light of all lamps on this square. `sees` tells whether the map lets
    /// the light of a lamp pass.
    pub(in crate::world) fn light(&self, p: Point, sees: impl Fn(Point) -> bool) -> u8 {
        self.lamps.iter().fold(0, |most, lamp| {
            let dx = i32::from(p.x) - i32::from(lamp.at.x);
            let dy = i32::from(p.y) - i32::from(lamp.at.y);
            let light = lamp.light([dx, dy]);
            if light > most && sees(lamp.at) && self.clear(lamp.at, p) {
                light
            } else {
                most
            }
        })
    }
}

impl World<'_> {
    pub(in crate::world) fn refresh_vehicle_sight(&mut self) {
        self.sync_decks();
        let Some(fleet) = &self.fleet else { return };
        let each = self.in_wave(crate::world::gates::B_VEHICLE_PARTS);
        let casts = self.casts_light();
        let optics = self.optics();
        let width = self.map.width();
        let height = self.map.height();
        let active = self.active_zone();
        let track_moved = self.in_wave(crate::world::gates::W_VEHICLE_HULL_MEM);
        let track_departed = self.in_wave(crate::world::gates::W_VEHICLE_TRANSFER_MEM);
        let mut sight = VehicleSight {
            zone: active.to_owned(),
            width,
            height,
            has_opaque: false,
            has_overlap: false,
            tiles: vec![None; usize::from(width) * usize::from(height)],
            lamps: Vec::new(),
            panels: Vec::new(),
            lanterns: self.lanterns(active),
            footprints: BTreeMap::new(),
            moved_from: BTreeMap::new(),
            departed: Vec::new(),
        };
        let data = &fleet.data;
        for v in self.vehicles().filter(|v| v.zone == active) {
            let lit = v.lights_on && self.vehicle_supplied(&fleet.state, v);
            let heading = Point { x: 1, y: 1 }.neighbor(v.facing).expect("neighbor");
            let first = sight.lamps.len();
            let mut footprint = Vec::new();
            for (i, part) in v.parts.iter().enumerate() {
                let Some(at) = v.position(part.offset) else {
                    continue;
                };
                let hides = v.hides(data, i);
                if at.x < width && at.y < height {
                    if hides {
                        sight.panels.push(at);
                    }
                    let idx = usize::from(at.y) * usize::from(width) + usize::from(at.x);
                    if track_moved {
                        footprint.push(idx as u32);
                    }
                    match &mut sight.tiles[idx] {
                        None => {
                            let mount = part.offset;
                            let mut mask = 0u8;
                            if hides {
                                mask |= TILE_OPAQUE;
                                sight.has_opaque = true;
                            }
                            if v.barrier(data, mount).is_some() {
                                mask |= TILE_BARRIER;
                            }
                            if v.aisle(data, mount) == 2 {
                                mask |= TILE_AISLE;
                            }
                            if v.walls(data, mount) {
                                mask |= TILE_SLANT_WALL;
                            }
                            if v.working(data).any(|(q, d)| {
                                q.offset == mount && d.flag_bits.has(PartFlags::BOARDABLE)
                            }) {
                                mask |= TILE_BOARDABLE;
                            }
                            if self.compute_vehicle_cover(v, at) {
                                mask |= TILE_COVERED;
                            }
                            sight.tiles[idx] = Some(VehTile {
                                vehicle_id: v.id,
                                mount,
                                mask,
                            });
                        }
                        Some(existing) => {
                            if existing.vehicle_id != v.id {
                                sight.has_overlap = true;
                            }
                            if hides {
                                existing.mask |= TILE_OPAQUE;
                                sight.has_opaque = true;
                            }
                        }
                    }
                }
                if !casts {
                    let lamp = Lamp::on_mount(data, part, at, heading, lit, each, optics);
                    sight.lamps.extend(lamp);
                }
            }
            Lamp::join(&mut sight.lamps[first..]);
            if track_moved && !footprint.is_empty() {
                footprint.sort_unstable();
                footprint.dedup();
                sight.footprints.insert(v.id, footprint);
            }
        }
        let fleet = self.fleet.as_mut().expect("enabled");
        let old = std::mem::replace(&mut fleet.sight, sight);
        if track_moved {
            let mut moved = BTreeMap::new();
            let mut departed = old.departed;
            if old.zone == fleet.sight.zone {
                moved = old.moved_from;
                for (vid, old_tiles) in old.footprints {
                    match fleet.sight.footprints.get(&vid) {
                        Some(new_tiles) if old_tiles != *new_tiles => {
                            moved.entry(vid).or_default().extend(old_tiles);
                        }
                        None if track_departed
                            && fleet
                                .state
                                .vehicles
                                .iter()
                                .any(|v| v.id == vid && v.zone != old.zone) =>
                        {
                            let mut tiles = old_tiles;
                            if let Some(prev) = moved.remove(&vid) {
                                tiles.extend(prev);
                            }
                            departed.push((old.zone.clone(), vid, tiles));
                        }
                        _ => {}
                    }
                }
                if track_departed {
                    let left: Vec<_> = moved
                        .keys()
                        .copied()
                        .filter(|&vid| {
                            fleet
                                .state
                                .vehicles
                                .iter()
                                .any(|v| v.id == vid && v.zone != old.zone)
                        })
                        .collect();
                    for vid in left {
                        if let Some(tiles) = moved.remove(&vid) {
                            departed.push((old.zone.clone(), vid, tiles));
                        }
                    }
                }
            } else if track_departed {
                let mut left: BTreeMap<u32, Vec<u32>> = old.moved_from;
                for (vid, old_tiles) in old.footprints {
                    if fleet
                        .state
                        .vehicles
                        .iter()
                        .any(|v| v.id == vid && v.zone != old.zone)
                    {
                        left.entry(vid).or_default().extend(old_tiles);
                    }
                }
                for (vid, tiles) in left {
                    if fleet
                        .state
                        .vehicles
                        .iter()
                        .any(|v| v.id == vid && v.zone != old.zone)
                    {
                        departed.push((old.zone.clone(), vid, tiles));
                    }
                }
            }
            fleet.sight.moved_from = moved;
            fleet.sight.departed = departed;
        }
        self.bump_topology_epoch();
        self.invalidate_visibility();
    }

    pub(in crate::world) fn has_moved_vehicle_tiles(&self) -> bool {
        self.fleet
            .as_ref()
            .is_some_and(|f| !f.sight.moved_from.is_empty())
    }

    pub(in crate::world) fn moved_vehicle_footprint(&self, id: u32) -> Option<&[u32]> {
        self.fleet
            .as_ref()?
            .sight
            .footprints
            .get(&id)
            .map(Vec::as_slice)
    }

    pub(in crate::world) fn has_departed_vehicle_tiles(&self) -> bool {
        self.fleet
            .as_ref()
            .is_some_and(|f| !f.sight.departed.is_empty())
    }

    pub(in crate::world) fn take_departed_vehicle_tiles(&mut self) -> Vec<(String, u32, Vec<u32>)> {
        self.fleet
            .as_mut()
            .map(|f| std::mem::take(&mut f.sight.departed))
            .unwrap_or_default()
    }

    pub(in crate::world) fn take_moved_vehicle_tiles(&mut self) -> BTreeMap<u32, Vec<u32>> {
        self.fleet
            .as_mut()
            .map(|f| std::mem::take(&mut f.sight.moved_from))
            .unwrap_or_default()
    }

    pub fn vehicle_opaque(&self, p: Point) -> bool {
        self.fleet.as_ref().is_some_and(|f| f.sight.opaque_at(p))
    }

    /// Use the live index on the current map and the same power and part
    /// rules for vehicles parked just across a scenario boundary.
    pub(in crate::world) fn vehicle_lamps(&self, zone: &str) -> Vec<Lamp> {
        let Some(fleet) = &self.fleet else {
            return Vec::new();
        };
        if zone == self.active_zone() {
            return fleet.sight.lamps.clone();
        }
        let each = self.in_wave(crate::world::gates::B_VEHICLE_PARTS);
        let optics = self.optics();
        let mut lamps = Vec::new();
        for v in self.vehicles().filter(|v| v.zone == zone && v.shines()) {
            let lit = v.lights_on && self.vehicle_supplied(&fleet.state, v);
            let heading = Point { x: 1, y: 1 }.neighbor(v.facing).expect("neighbor");
            let first = lamps.len();
            lamps.extend(v.parts.iter().filter_map(|part| {
                Lamp::on_mount(
                    &fleet.data,
                    part,
                    v.position(part.offset)?,
                    heading,
                    lit,
                    each,
                    optics,
                )
            }));
            Lamp::join(&mut lamps[first..]);
        }
        lamps
    }

    /// The squares of an area that parts of vehicles hide.
    pub(in crate::world) fn panels(&self, zone: &str) -> Vec<Point> {
        match &self.fleet {
            Some(fleet) if zone == self.active_zone() => fleet.sight.panels.clone(),
            _ => self.parked_vehicle_occluders(zone).collect(),
        }
    }

    /// Parked maps do not have the active vehicle sight index. Check the
    /// same working panels and open doors when looking across a border.
    pub(in crate::world) fn parked_vehicle_occluders<'w>(
        &'w self,
        zone: &'w str,
    ) -> impl Iterator<Item = Point> + 'w {
        self.vehicles()
            .filter(move |v| v.zone == zone)
            .flat_map(move |v| {
                v.parts.iter().enumerate().filter_map(move |(i, part)| {
                    v.hides(&self.fleet.as_ref()?.data, i)
                        .then(|| v.position(part.offset))?
                })
            })
    }

    pub fn sees(&self, from: Point, to: Point) -> bool {
        self.map.sees(from, to)
            && self
                .fleet
                .as_ref()
                .map_or(true, |f| f.sight.clear(from, to))
    }

    pub fn vehicle_illuminates(&self, p: Point) -> bool {
        if self.casts_light() {
            return self.lit_by_vehicle(p);
        }
        self.fleet
            .as_ref()
            .is_some_and(|f| f.sight.light(p, |from| self.map.sees(from, p)) > 0)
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
        fleet.cargo_epoch = fleet.cargo_epoch.wrapping_add(1);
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
