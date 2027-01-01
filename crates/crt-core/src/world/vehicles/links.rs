//! What ties a vehicle to other things and BN saves with it: racked vehicles,
//! tow lines, the car alarm, crew seats, vehicle zones and the time a summoned
//! vehicle has left (`vehicle::serialize`, `vehicle_part::serialize`).
use super::{
    rack::RackMount, systems::System, towing::Pull, TowLine, Vehicle, VehicleIdentity, World,
    NO_PACKAGE,
};
use crate::{
    character::StartingItem,
    world::{gates, loot_zones::LootZone},
    Direction, Point, MOVES_PER_TURN,
};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// BN headings in the order of `faceDir`, one eighth of a turn each.
pub(in crate::world) const HEADINGS: [Direction; 8] = [
    Direction::East,
    Direction::SouthEast,
    Direction::South,
    Direction::SouthWest,
    Direction::West,
    Direction::NorthWest,
    Direction::North,
    Direction::NorthEast,
];

/// What the import read about the links of one vehicle. Part numbers are those
/// of the imported vehicle.
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub(in crate::world) struct Imported {
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub alarm: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub tracking_on: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub locked: bool,
    /// BN `summon_time_limit`, in turns.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub summon: Option<i64>,
    /// Zones at the mounts of the imported vehicle.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub zones: Vec<([i16; 2], LootZone)>,
    /// Seats with the BN id of their assigned crew member.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub crew: Vec<(usize, i32)>,
    /// The vehicle of the same area that tows this one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tower: Option<usize>,
    /// The tow cable item of this vehicle.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cable: Option<StartingItem>,
    /// The tow cable has no partner.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub loose: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub carried: Vec<Carried>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub autopilot: Option<super::autopilot::BnAutopilot>,
    /// Whether BN had the engine on, for the autopilot.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub engine_on: bool,
    /// Charge of each battery part, until its rack record is read.
    #[serde(skip)]
    charge: BTreeMap<usize, u64>,
}

/// One part that stands on a rack.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(in crate::world) struct Carried {
    pub part: usize,
    /// The top of BN `carry_names`: axis, old mount, heading and name.
    pub record: String,
    /// Charge of this part, if it is a battery.
    #[serde(default)]
    pub battery_j: u64,
}

impl Imported {
    /// Part `part` rides on a rack under this record.
    pub(in crate::world) fn carried(&mut self, part: usize, record: &str) {
        if record.len() <= 256 && !record.chars().any(char::is_control) {
            self.carried.push(Carried {
                part,
                record: record.to_owned(),
                battery_j: self.charge.get(&part).copied().unwrap_or(0),
            });
        }
    }

    /// The charge of battery part `part`, known before its rack record.
    pub(in crate::world) fn charged(&mut self, part: usize, joules: u64) {
        self.charge.insert(part, joules);
    }

    pub(in crate::world) fn is_empty(&self) -> bool {
        !self.alarm
            && !self.tracking_on
            && !self.locked
            && !self.loose
            && self.summon.is_none()
            && self.autopilot.is_none()
            && self.tower.is_none()
            && self.cable.is_none()
            && self.zones.is_empty()
            && self.crew.is_empty()
            && self.carried.is_empty()
    }
}

/// A zone that goes with one mount.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct VehicleZone {
    id: u64,
    at: [i16; 2],
}

pub(super) const SUMMONED: System = System {
    name: "summoned",
    wave: gates::B_VEHICLE_LINKS,
    check: Some(|case| {
        let v = case.vehicle;
        ensure!(
            v.systems.summoned != Some(0) || v.folded_item == Some(NO_PACKAGE),
            "a summoned vehicle that is gone still stands"
        );
        Ok(())
    }),
    pass: expire,
    ..System::NONE
};

pub(super) const ZONES: System = System {
    name: "vehicle_zones",
    wave: gates::B_VEHICLE_LINKS,
    check: Some(|case| {
        let zones = &case.vehicle.systems.vehicle_zones;
        let ids: BTreeSet<_> = zones.iter().map(|z| z.id).collect();
        ensure!(
            ids.len() == zones.len() && !ids.contains(&0),
            "invalid vehicle zones"
        );
        Ok(())
    }),
    pass: follow,
    ..System::NONE
};

pub(super) const CREW: System = System {
    name: "crew",
    wave: gates::B_VEHICLE_LINKS,
    check: Some(|case| {
        ensure!(
            case.vehicle.parts.iter().all(|p| p.systems.crew != Some(0)),
            "invalid crew member"
        );
        Ok(())
    }),
    ..System::NONE
};

impl Vehicle {
    /// A summoned vehicle whose time ran out. Vehicle ids are positions, so
    /// its record stays, as that of a burnt folding package does.
    pub(super) fn vanished(&self) -> bool {
        self.folded_item == Some(NO_PACKAGE) && self.systems.summoned == Some(0)
    }

    /// The seat of the crew member with this resident id.
    pub fn crew_seat(&self, resident: u32) -> Option<[i16; 2]> {
        let seat = self
            .parts
            .iter()
            .find(|p| p.systems.crew == Some(resident))?;
        Some(seat.offset)
    }

    /// Seconds (BN turns) until a summoned vehicle disappears.
    pub fn summoned_until(&self) -> Option<u64> {
        self.systems.summoned
    }
}

/// BN `decrement_summon_timer`: when the time is up the items stay behind and
/// the vehicle is gone.
fn expire(world: &mut World<'_>, id: u32, _start: u64) {
    let Some(v) = world.vehicle(id) else {
        return;
    };
    if v.systems
        .summoned
        .map_or(true, |end| end > world.elapsed_moves)
    {
        return;
    }
    let zone = v.zone.clone();
    let spill: Vec<_> = v
        .cargo
        .iter()
        .enumerate()
        .filter_map(|(i, &item)| {
            let part = v.cargo_parts.get(i).and_then(|&p| v.parts.get(p));
            let at = v.position(part.map_or([0, 0], |p| p.offset))?;
            Some((at, item))
        })
        .collect();
    let zones: Vec<_> = v.systems.vehicle_zones.iter().map(|z| z.id).collect();
    let cables = world.shed_vehicle_cables(id);
    let line = world
        .vehicle_tows()
        .iter()
        .find(|t| t.involves(id))
        .cloned();
    let origin = world.vehicle(id).map(|v| v.origin);
    if let (Some(line), Some(origin)) = (line, origin) {
        world.tows_mut().retain(|t| t.item != line.item);
        for end in [line.tower, line.towed] {
            world.vehicle_mut(end).unhook();
        }
        world.drop_stored_items(&zone, origin, std::iter::once(line.item));
    }
    if !cables.is_empty() {
        if let Some(origin) = origin {
            world.drop_stored_items(&zone, origin, cables.into_iter());
        }
    }
    for (at, item) in spill {
        world.drop_stored_items(&zone, at, std::iter::once(item));
    }
    for zone in zones {
        world.drop_vehicle_zone(zone);
    }
    let state = &mut world.fleet.as_mut().expect("enabled").state;
    if state.boarded == Some(id) {
        state.boarded = None;
        state.passenger_only = false;
        state.passengers.clear();
    }
    for other in &mut state.vehicles {
        if other
            .systems
            .racked
            .as_ref()
            .is_some_and(|m| m.carrier == id)
        {
            other.systems.racked = None;
        }
    }
    let v = world.vehicle_mut(id);
    v.cargo.clear();
    v.cargo_parts.clear();
    v.cooling_parts.clear();
    v.battery_j = 0;
    v.speed = 0;
    v.engine_on = false;
    v.lights_on = false;
    for part in &mut v.parts {
        part.systems = Default::default();
    }
    v.systems = Default::default();
    v.systems.summoned = Some(0);
    v.folded_item = Some(NO_PACKAGE);
    world.refresh_vehicle_sight();
}

/// Where the mount `at` of `v` lies on the map. A racked vehicle is part of
/// its carrier in BN, so its mounts lie along the rack parts that hold it.
fn mount_square(world: &World<'_>, v: &Vehicle, at: [i16; 2]) -> Option<(String, Option<Point>)> {
    let Some(mount) = &v.systems.racked else {
        return Some((v.zone.clone(), v.position(at)));
    };
    let carrier = world.vehicle(mount.carrier)?;
    let own: BTreeSet<_> = v.parts.iter().map(|p| p.offset).collect();
    let mut rack: Vec<_> = mount
        .parts
        .iter()
        .filter_map(|&i| carrier.parts.get(i).map(|p| p.offset))
        .collect();
    rack.sort_unstable();
    let index = own.iter().position(|&o| o == at)?;
    let held = *rack.get(index).or_else(|| rack.last())?;
    Some((carrier.zone.clone(), carrier.position(held)))
}

/// Keep the zones of a vehicle on their mounts. A zone that the player removed
/// is forgotten.
fn follow(world: &mut World<'_>, id: u32, _start: u64) {
    let Some(v) = world.vehicle(id) else {
        return;
    };
    if v.systems.vehicle_zones.is_empty() {
        return;
    }
    let places: Vec<_> = v
        .systems
        .vehicle_zones
        .iter()
        .map(|z| (z.clone(), mount_square(world, v, z.at)))
        .collect();
    let mut kept = Vec::new();
    for (bound, place) in places {
        let present = world
            .vehicle(id)
            .is_some_and(|v| v.parts.iter().any(|p| p.offset == bound.at));
        if !present {
            world.drop_vehicle_zone(bound.id);
        } else if place.map_or(true, |(zone, at)| {
            at.map_or(true, |at| world.move_vehicle_zone(bound.id, &zone, at))
        }) {
            kept.push(bound);
        }
    }
    if world
        .vehicle(id)
        .is_some_and(|v| v.systems.vehicle_zones != kept)
    {
        world.vehicle_mut(id).systems.vehicle_zones = kept;
    }
}

impl World<'_> {
    /// Join the imported vehicles of all floors, before the fleet is checked.
    /// `records` are in fleet order. Returns the index map of the parts of
    /// each carrier that lost parts to a new vehicle.
    pub(in crate::world) fn link_bn_vehicles(
        &mut self,
        fleet: &mut Vec<Vehicle>,
        records: &[(usize, Imported)],
    ) -> Result<BTreeMap<u32, Vec<Option<usize>>>> {
        let mut moved = BTreeMap::new();
        if !self.in_wave(gates::B_VEHICLE_LINKS) {
            return Ok(moved);
        }
        let now = self.elapsed_moves;
        let ignition = self.ignition_enabled();
        // `first` is the fleet index of the first vehicle of the same floor.
        for (i, (_, record)) in records.iter().enumerate() {
            let v = fleet.get_mut(i).context("unknown linked vehicle")?;
            v.systems.tracking_on = self.in_wave(gates::VEH_TRACKING) && record.tracking_on;
            if ignition && (record.alarm || record.locked) {
                super::ignition::keep(v, record.locked, record.alarm);
            }
            if let Some(turns) = record.summon {
                let turns = u64::try_from(turns).unwrap_or(0).saturating_add(1);
                v.systems.summoned =
                    Some(now.saturating_add(turns.saturating_mul(MOVES_PER_TURN.into())));
            }
            for &(part, id) in &record.crew {
                let template = format!("bn_resident_{id}");
                let resident = self.npcs().find(|n| n.template == template).map(|n| n.id);
                if let (Some(part), Some(resident)) = (v.parts.get_mut(part), resident) {
                    part.systems.crew = Some(resident);
                }
            }
        }
        // Zones are bound while every mount is still on its imported vehicle.
        let mut bound: Vec<Vec<VehicleZone>> = vec![Vec::new(); records.len()];
        for (i, (_, record)) in records.iter().enumerate() {
            let v = &fleet[i];
            for (at, zone) in &record.zones {
                let square = v.position(*at);
                let id = square.and_then(|p| self.bind_vehicle_zone(zone, &v.zone, p));
                bound[i].extend(id.map(|id| VehicleZone { id, at: *at }));
            }
        }
        for (i, zones) in bound.into_iter().enumerate() {
            fleet[i].systems.vehicle_zones = zones;
        }
        if self.in_wave(gates::VEH_RACK) {
            for (i, (_, record)) in records.iter().enumerate() {
                if let Some(map) = self.unrack_import(fleet, i, &record.carried)? {
                    moved.insert(fleet[i].id, map);
                }
            }
        }
        if !self.vehicle_refrigeration_enabled() {
            fleet.iter_mut().for_each(|v| v.cargo_parts.clear());
        }
        if self.in_wave(gates::VEH_TOW) {
            self.tie_imported_tows(fleet, records)?;
        }
        Ok(moved)
    }

    /// BN keeps the parts of a racked vehicle on the carrier. CRT keeps the
    /// vehicle, so take each group of carried parts out again.
    fn unrack_import(
        &mut self,
        fleet: &mut Vec<Vehicle>,
        carrier: usize,
        carried: &[Carried],
    ) -> Result<Option<Vec<Option<usize>>>> {
        if carried.is_empty() {
            return Ok(None);
        }
        let data = self.fleet.as_ref().context("vehicle rules")?.data.clone();
        let assembly = self.vehicle_assembly_enabled();
        let source = fleet[carrier].clone();
        let suffix = |c: &Carried| c.record.get(4..).map(str::to_owned);
        let mut left: Vec<&Carried> = carried
            .iter()
            .filter(|c| c.part < source.parts.len() && suffix(c).is_some())
            .collect();
        let mut taken = BTreeSet::new();
        let mut groups = Vec::new();
        while let Some(first) = left.pop() {
            let mut group = vec![first];
            let mut next = 0;
            while next < group.len() {
                let at = source.parts[group[next].part].offset;
                let name = suffix(group[next]);
                next += 1;
                let (near, far): (Vec<_>, Vec<_>) = left.into_iter().partition(|c| {
                    let other = source.parts[c.part].offset;
                    suffix(c) == name && other[0].abs_diff(at[0]) + other[1].abs_diff(at[1]) <= 1
                });
                group.extend(near);
                left = far;
            }
            let Some(along) = group.iter().find_map(|c| match c.record.get(..1) {
                Some("X") => Some(0),
                Some("Y") => Some(1),
                _ => None,
            }) else {
                continue;
            };
            group.sort_by_key(|c| c.part);
            groups.push((along, group));
        }
        for (along, group) in groups {
            let record = &group[0].record;
            let turn: i32 = record
                .get(4..7)
                .and_then(|t| t.trim().parse().ok())
                .context("invalid BN rack record")?;
            let name = record.get(7..).unwrap_or_default().to_owned();
            let host = HEADINGS
                .iter()
                .position(|&d| d == source.facing)
                .unwrap_or(0) as i32;
            let facing = HEADINGS[(host + (turn.rem_euclid(360) + 22) / 45) as usize % 8];
            let mut identity = source.identity.clone();
            identity
                .get_or_insert(VehicleIdentity {
                    name: None,
                    owner: None,
                    old_owner: None,
                    theft_time: None,
                })
                .name = Some(name);
            let prototype = if assembly {
                "none"
            } else {
                source.prototype.as_str()
            };
            let id = fleet.len() as u32 + 1;
            let mut v = Vehicle::new(id, prototype, "", source.origin, facing);
            v.zone = source.zone.clone();
            v.rotation = source.rotation;
            v.identity = identity;
            let mut racks = BTreeSet::new();
            for c in &group {
                let old: i16 = c
                    .record
                    .get(1..4)
                    .and_then(|t| t.trim().parse().ok())
                    .context("invalid BN rack mount")?;
                let mut part = source.parts[c.part].clone();
                let at = part.offset;
                part.offset = [0, 0];
                part.offset[along] = old;
                for zone in fleet[carrier].systems.vehicle_zones.clone() {
                    if zone.at == at && !v.systems.vehicle_zones.iter().any(|z| z.id == zone.id) {
                        v.systems.vehicle_zones.push(VehicleZone {
                            id: zone.id,
                            at: part.offset,
                        });
                    }
                }
                racks.extend(source.parts.iter().enumerate().filter_map(|(i, rack)| {
                    let beside = rack.offset[0].abs_diff(at[0]) + rack.offset[1].abs_diff(at[1]);
                    (beside == 1
                        && data
                            .parts()
                            .get(&rack.part)
                            .is_some_and(|d| d.flags.contains("BIKE_RACK_VEH")))
                    .then_some(i)
                }));
                for (i, &item) in source.cargo.iter().enumerate() {
                    if source.cargo_parts.get(i) == Some(&c.part) {
                        v.cargo.push(item);
                        v.cargo_parts.push(v.parts.len());
                    }
                }
                if source.cooling_parts.contains(&c.part) {
                    v.cooling_parts.insert(v.parts.len());
                }
                v.battery_j = v.battery_j.saturating_add(c.battery_j);
                v.parts.push(part);
                taken.insert(c.part);
            }
            ensure!(!racks.is_empty(), "a carried BN vehicle without a rack");
            v.systems.racked = Some(RackMount {
                carrier: source.id,
                parts: racks.into_iter().collect(),
            });
            fleet.push(v);
        }
        if taken.is_empty() {
            return Ok(None);
        }
        let mut map = Vec::new();
        let mut kept = 0;
        for i in 0..source.parts.len() {
            map.push((!taken.contains(&i)).then(|| {
                kept += 1;
                kept - 1
            }));
        }
        let renumber = |i: usize| map.get(i).copied().flatten();
        let gone: BTreeSet<_> = fleet[carrier + 1..]
            .iter()
            .filter(|v| {
                v.systems
                    .racked
                    .as_ref()
                    .is_some_and(|m| m.carrier == source.id)
            })
            .flat_map(|v| v.systems.vehicle_zones.iter().map(|z| z.id))
            .collect();
        for v in &mut fleet[carrier + 1..] {
            let Some(mount) = v.systems.racked.as_mut() else {
                continue;
            };
            if mount.carrier == source.id {
                mount.parts = mount.parts.iter().filter_map(|&i| renumber(i)).collect();
            }
        }
        let v = &mut fleet[carrier];
        v.parts = source
            .parts
            .iter()
            .enumerate()
            .filter(|(i, _)| !taken.contains(i))
            .map(|(_, p)| p.clone())
            .collect();
        v.cargo.clear();
        v.cargo_parts.clear();
        for (i, &item) in source.cargo.iter().enumerate() {
            match source.cargo_parts.get(i) {
                None => v.cargo.push(item),
                Some(&part) => {
                    if let Some(part) = renumber(part) {
                        v.cargo.push(item);
                        v.cargo_parts.push(part);
                    }
                }
            }
        }
        v.cooling_parts = source
            .cooling_parts
            .iter()
            .filter_map(|&i| renumber(i))
            .collect();
        v.battery_j = source
            .battery_j
            .saturating_sub(carried.iter().map(|c| c.battery_j).sum());
        v.systems.vehicle_zones.retain(|z| !gone.contains(&z.id));
        Ok(Some(map))
    }

    /// Tie each towed vehicle to its tower. A cable without a partner comes
    /// off and lies where it hung (BN `invalidate_towing`).
    fn tie_imported_tows(
        &mut self,
        fleet: &mut [Vehicle],
        records: &[(usize, Imported)],
    ) -> Result<()> {
        let data = self.fleet.as_ref().context("vehicle rules")?.data.clone();
        let hook = |v: &Vehicle| {
            v.parts.iter().position(|p| {
                p.hp > 0
                    && data
                        .parts()
                        .get(&p.part)
                        .is_some_and(|d| d.flags.contains("TOW_CABLE"))
            })
        };
        let cables = self
            .fleet
            .as_ref()
            .is_some_and(|f| f.state.cables.is_some());
        let mut loose: BTreeSet<usize> =
            (0..records.len()).filter(|&i| records[i].1.loose).collect();
        for (towed, (first, record)) in records.iter().enumerate() {
            let Some(tower) = record.tower.map(|i| first + i) else {
                continue;
            };
            let (Some(a), Some(b)) = (
                fleet.get(tower).and_then(hook),
                fleet.get(towed).and_then(hook),
            ) else {
                continue;
            };
            let spool = records[tower].1.cable.as_ref().or(record.cable.as_ref());
            let Some(spool) = spool.filter(|_| cables) else {
                loose.extend([tower, towed]);
                continue;
            };
            let ids = self.place_bn_stack(self.player, std::slice::from_ref(spool))?;
            let [item] = ids.as_slice() else {
                anyhow::bail!("invalid BN tow cable");
            };
            self.store_cargo(*item)?;
            fleet[tower].parts[a].systems.tow_hook = true;
            fleet[towed].parts[b].systems.tow_hook = true;
            let pull = fleet[towed].pulled_by().unwrap_or(Pull::Front);
            let line = TowLine {
                tower: fleet[tower].id,
                towed: fleet[towed].id,
                item: *item,
                cable: spool.id.clone(),
                pull,
            };
            self.tows_mut().push(line);
        }
        for i in loose {
            let (Some(part), Some(spool)) =
                (fleet.get(i).and_then(hook), records[i].1.cable.as_ref())
            else {
                continue;
            };
            let v = &mut fleet[i];
            let Some(at) = v.position(v.parts[part].offset) else {
                continue;
            };
            if v.release_mount(part).is_err() {
                continue;
            }
            v.parts.remove(part);
            let zone = v.zone.clone();
            let ids = self.place_bn_stack(self.player, std::slice::from_ref(spool))?;
            for &item in &ids {
                self.store_cargo(item)?;
            }
            self.drop_stored_items(&zone, at, ids.into_iter());
        }
        Ok(())
    }
}
