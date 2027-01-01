//! Read what ties a BN vehicle to other things. The rules that use it are in
//! `world::vehicles::links`.
use super::super::{Abs, Nearby};
use super::{Inventory, Parked, Point};
use crate::world::{
    loot_zones::LootZone,
    vehicles::{BnAutopilot, VehicleLinks},
};
use anyhow::Result;
use serde::Deserialize;
use serde_json::Value;

/// The absolute square of BN's bubble origin, from the submap that it saves.
pub(in crate::world::bn_save::nearby) fn bubble_corner(body: &Value) -> [i32; 2] {
    let axis = |om: &str, lev: &str| {
        let n = |key: &str| {
            body[key]
                .as_i64()
                .and_then(|n| i32::try_from(n).ok())
                .unwrap_or(0)
        };
        n(om)
            .saturating_mul(360)
            .saturating_add(n(lev))
            .saturating_mul(12)
    };
    [axis("om_x", "levx"), axis("om_y", "levy")]
}

/// The members of BN `vehicle` that only this module reads.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub(super) struct Raw {
    is_alarm_on: bool,
    tracking_on: bool,
    summon_time_limit: Option<i64>,
    zones: Vec<Value>,
    other_tow_point: Option<Abs>,
    is_following: bool,
    /// BN patrols the VEHICLE_PATROL zones around the vehicle.
    is_patrolling: bool,
    follow_distance: Option<i64>,
    /// BN writes `true` for a new vehicle.
    cruise_on: Option<bool>,
    cruise_velocity: i32,
}

/// The members of BN `vehicle_part` that only this module reads.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub(super) struct RawPart {
    crew_id: i32,
    /// The top of the stack comes first.
    carry: Vec<String>,
}

impl RawPart {
    /// Note the crew seat and the rack record of part number `index`.
    pub(super) fn read(&self, flags: i32, index: usize, links: &mut VehicleLinks) {
        const CARRIED: i32 = 4;
        if self.crew_id > 0 {
            links.crew.push((index, self.crew_id));
        }
        if let Some(record) = self.carry.first().filter(|_| flags & CARRIED != 0) {
            links.carried(index, record);
        }
    }
}

/// Zones are kept at mount coordinates. BN bubble coordinates of the tow point
/// become absolute ones in `join_vehicle_links`.
pub(super) fn read(
    raw: Raw,
    [px, py, lowest]: [i16; 3],
    locked: bool,
    engine_on: bool,
    parked: &mut Parked,
    inventory: &mut Inventory<'_>,
) -> Result<()> {
    parked.links.alarm = raw.is_alarm_on;
    parked.links.tracking_on = raw.tracking_on;
    parked.links.locked = locked;
    parked.links.summon = raw.summon_time_limit;
    let cruise_velocity = if raw.cruise_on.unwrap_or(true) {
        raw.cruise_velocity
    } else {
        parked.motion.paused_cruise = Some(raw.cruise_velocity);
        0
    };
    if raw.is_following || raw.is_patrolling || cruise_velocity != 0 {
        parked.links.engine_on = engine_on;
        parked.links.autopilot = Some(BnAutopilot {
            follow: raw.is_following,
            patrol: raw.is_patrolling,
            follow_distance: raw
                .follow_distance
                .and_then(|n| u16::try_from(n).ok())
                .unwrap_or(0),
            cruise_velocity,
            cruise_off: false,
        });
    }
    parked.tow_point = raw.other_tow_point.filter(|&p| p != [0; 3]);
    if raw.zones.is_empty() {
        return Ok(());
    }
    let known = inventory.data.loot_catalog()?;
    for row in &raw.zones {
        let at = |i: usize| row["point"][i].as_i64().and_then(|n| i16::try_from(n).ok());
        let mount = at(0)
            .and_then(|x| x.checked_sub(px))
            .zip(at(1).and_then(|y| y.checked_sub(py)));
        let zone = LootZone::from_vehicle(&row["zone"], known, inventory.warnings);
        let deck = match usize::try_from(i32::from(at(2).unwrap_or(0)) - i32::from(lowest)) {
            Ok(0) => Some(&mut *parked),
            Ok(level) => parked.decks.get_mut(level - 1),
            Err(_) => None,
        };
        if let (Some((x, y)), Some(zone), Some(deck)) = (mount, zone, deck) {
            deck.links.zones.push(([x, y], zone));
        }
    }
    Ok(())
}

impl Nearby {
    /// Whether `at` is a seat of a parked vehicle on dry ground. BN leaves a
    /// passenger there also while the survivor is elsewhere.
    pub(in crate::world::bn_save::nearby) fn seated(
        &self,
        at: Point,
        inventory: &Inventory<'_>,
    ) -> Result<bool> {
        let data = inventory.data.vehicle_catalog()?;
        let seat = self.fleet.iter().filter(|car| car.parked()).any(|car| {
            let chassis = car.chassis(0);
            (0..chassis.parts.len()).any(|i| chassis.native_seat(data, i, at, true))
        });
        Ok(seat && crate::world::vehicles::road(&self.map(inventory.data, true)?, at))
    }

    /// Find the tower of each towed vehicle among those of this floor.
    /// `corner` is the absolute square of BN's bubble origin.
    pub(in crate::world::bn_save::nearby) fn join_vehicle_links(
        &mut self,
        corner: [i32; 2],
        keep_cruise_switch: bool,
        inventory: &mut Inventory<'_>,
    ) -> Result<()> {
        let data = inventory.data.vehicle_catalog()?;
        let hooks: Vec<_> = self
            .fleet
            .iter()
            .map(|car| {
                let chassis = car.chassis(0);
                chassis.parts.iter().find_map(|p| {
                    let tows = p.hp > 0 && data.parts()[&p.part].flags.contains("TOW_CABLE");
                    tows.then(|| chassis.position(p.offset)).flatten()
                })
            })
            .collect();
        let mut tied = vec![false; hooks.len()];
        for towed in 0..hooks.len() {
            let Some([x, y, z]) = self.fleet[towed].tow_point else {
                continue;
            };
            let at = self.local([x.saturating_add(corner[0]), y.saturating_add(corner[1]), z]);
            let tower = (0..hooks.len())
                .find(|&i| i != towed && !tied[i] && at.is_some() && hooks[i] == at);
            if let Some(tower) = tower.filter(|_| hooks[towed].is_some() && !tied[towed]) {
                self.fleet[towed].links.tower = Some(tower);
                tied[tower] = true;
                tied[towed] = true;
            }
        }
        for (i, car) in self.fleet.iter_mut().enumerate() {
            if let Some(velocity) = car.motion.paused_cruise.filter(|_| keep_cruise_switch) {
                let a = car.links.autopilot.get_or_insert_with(Default::default);
                a.cruise_off = true;
                a.cruise_velocity = velocity;
            }
            if car.links.cable.is_some() && !tied[i] {
                car.links.loose = true;
                inventory.warnings.insert(
                    "A tow cable without its other vehicle came off and lies beside it.".into(),
                );
            }
        }
        Ok(())
    }
}
