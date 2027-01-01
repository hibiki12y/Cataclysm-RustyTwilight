//! Join the map's passenger flags to the independently saved avatar and NPCs.
//! BN clears passenger_flag when someone gets out but can leave passenger_id.
use super::{Abs, BnSave, Inventory, Nearby, Point};
use crate::{world::vehicles::AIR_SPEEDS, Direction};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet, HashSet};

/// Temporary map input. Only resolved occupants survive in a CRT checkpoint.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub(super) struct Motion {
    pub pivot: Option<Vec<i16>>,
    pub engine_on: bool,
    /// A disabled BN switch still has a remembered target. Only new
    /// rules carry it from the map reader into the saved vehicle links.
    #[serde(skip)]
    pub paused_cruise: Option<i32>,
    pub velocity: i32,
    pub skidding: bool,
    pub falling: bool,
    pub flying: bool,
    pub floating: bool,
    pub vertical_velocity: i32,
    pub is_locked: bool,
    /// The driver sits on an upper deck and takes the wheel there later.
    #[serde(skip)]
    pub steered_above: bool,
    #[serde(skip)]
    pub claims: Vec<(usize, Option<i32>, i32)>,
}

/// Vehicle numbers are CRT fleet ids. Seats are indices into the original
/// parts array. Passengers use BN ids until the resident templates exist.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::world) struct Boarding {
    pub vehicle: u32,
    pub avatar: i32,
    pub seat: usize,
    pub controlling: bool,
    pub locked: bool,
    pub engine_on: bool,
    pub speed: i8,
    pub passengers: BTreeMap<i32, usize>,
}

impl Boarding {
    pub(super) fn validate(
        &self,
        area: &Nearby,
        player: Abs,
        wave: Option<crate::Wave>,
    ) -> Result<()> {
        let vehicle = self
            .vehicle
            .checked_sub(1)
            .and_then(|i| area.fleet.get(i as usize))
            .context("unknown BN boarded vehicle")?
            .chassis_for(self.vehicle, wave);
        let seat = |i: usize| {
            vehicle
                .parts
                .get(i)
                .filter(|p| p.hp > 0)
                .and_then(|p| vehicle.position(p.offset))
        };
        let at = area.local(player).context("missing BN rider location")?;
        let mut occupied = HashSet::from([at]);
        ensure!(
            self.avatar > 0
                && seat(self.seat) == Some(at)
                && (area.origin[2] > 0 && AIR_SPEEDS.contains(&self.speed)
                    || (-2..=4).contains(&self.speed)
                        && (self.speed == 0 || self.engine_on)
                        && (!self.engine_on || self.controlling))
                && !(self.controlling && self.locked)
                && self.passengers.len() <= area.actors.residents.len()
                && !area.actors.residents.iter().any(|n| n.id == self.avatar)
                && self.passengers.iter().all(|(&id, &index)| {
                    area.actors.residents.iter().any(|n| {
                        n.id == id
                            && n.follows
                            && !n.hostile
                            && n.state.as_ref().is_some_and(|s| s.webbed == 0)
                            && seat(index) == Some(n.position)
                            && occupied.insert(n.position)
                    })
                }),
            "invalid BN seat, occupants or motion"
        );
        Ok(())
    }
}

impl Boarding {
    /// A carrier lost the parts of its racked vehicles.
    pub(in crate::world) fn renumber(&mut self, moved: &BTreeMap<u32, Vec<Option<usize>>>) {
        let Some(map) = moved.get(&self.vehicle) else {
            return;
        };
        let new = |i: usize| map.get(i).copied().flatten().unwrap_or(i);
        self.seat = new(self.seat);
        for index in self.passengers.values_mut() {
            *index = new(*index);
        }
    }
}

impl BnSave {
    pub fn includes_native_boarding(&self) -> bool {
        self.nearby
            .as_ref()
            .is_some_and(|area| area.boarding.is_some())
    }
}

impl Nearby {
    pub(super) fn resolve_boarding(
        &mut self,
        floors: &mut [Nearby],
        player: &Value,
        position: Abs,
        keep_seated: bool,
        inventory: &mut Inventory<'_>,
    ) -> Result<Abs> {
        let aboard = player["in_vehicle"] == true;
        let controls = player["controlling_vehicle"] == true;
        let avatar = player["id"]
            .as_i64()
            .and_then(|id| i32::try_from(id).ok())
            .filter(|&id| id > 0);
        let here = self.local(position).context("missing BN starting tile")?;
        // A duplicate claim must never silently choose the first vehicle.
        let mut claimed = BTreeSet::new();
        let mut duplicate = BTreeSet::new();
        let mut claims = 0;
        for area in std::iter::once(&*self).chain(floors.iter()) {
            for car in &area.fleet {
                for &(_, owner, _) in &car.motion.claims {
                    claims += 1;
                    if let Some(id) = owner {
                        if !claimed.insert(id) {
                            duplicate.insert(id);
                        }
                    }
                }
            }
            if area.actors.residents.iter().any(|r| Some(r.id) == avatar) {
                duplicate.extend(avatar);
            }
        }
        if let Some(id) = avatar.filter(|id| {
            aboard && !duplicate.contains(id) && player.get("mounted_creature").is_none()
        }) {
            self.boarding = self.find_driver(id, here, controls, &duplicate, inventory)?;
        }
        let joined = self.boarding.as_ref().map_or(0, |b| 1 + b.passengers.len());
        if !aboard && controls {
            inventory.warnings.insert(
                "Remote vehicle control is unavailable. The survivor starts on foot.".into(),
            );
        }
        let mut start = here;
        // Claims of people who stand on a floor or in a doorway.
        let mut standing = 0;
        if (aboard || avatar.is_some_and(|id| claimed.contains(&id))) && self.boarding.is_none() {
            if self.stands(here, inventory)? {
                standing += usize::from(avatar.is_some_and(|id| claimed.contains(&id)));
            } else {
                inventory.warnings.insert("No matching working BN seat. The survivor starts on foot, beside the vehicle if necessary.".into());
                start = self.on_foot(here, None, inventory)?;
            }
        }
        for area in std::iter::once(&mut *self).chain(floors) {
            // A flagged seat can name an actor who is no longer aboard.
            // Do not award the seat or let a stale claim strand them inside it.
            let mut unresolved = std::mem::take(&mut area.actors.aboard);
            unresolved.extend(
                area.actors
                    .residents
                    .iter()
                    .map(|r| r.id)
                    .filter(|id| claimed.contains(id)),
            );
            for id in unresolved {
                if area
                    .boarding
                    .as_ref()
                    .is_some_and(|b| b.passengers.contains_key(&id))
                {
                    continue;
                }
                let i = area
                    .actors
                    .residents
                    .iter()
                    .position(|n| n.id == id)
                    .context("unknown BN occupant")?;
                let at = area.actors.residents[i].position;
                if area.stands(at, inventory)? || keep_seated && area.seated(at, inventory)? {
                    standing += usize::from(claimed.contains(&id));
                    continue;
                }
                let player_at = area.local(position).is_some().then_some(start);
                area.actors.residents[i].position =
                    area.on_foot(area.actors.residents[i].position, player_at, inventory)?;
                inventory.warnings.insert("Only linked followers on a spare seat of the survivor's vehicle remain aboard. Other residents start on foot.".into());
            }
        }
        if joined + standing < claims {
            inventory
                .warnings
                .insert("Unmatched or duplicate BN vehicle seat claims were ignored.".into());
        }
        let [x, y, z] = self.origin;
        Ok([x + i32::from(start.x), y + i32::from(start.y), z])
    }

    fn find_driver(
        &self,
        avatar: i32,
        here: Point,
        controls: bool,
        duplicate: &BTreeSet<i32>,
        inventory: &mut Inventory<'_>,
    ) -> Result<Option<Boarding>> {
        let data = inventory.data.vehicle_catalog()?;
        for (i, source) in self.fleet.iter().enumerate() {
            let motion = &source.motion;
            let Some(&(index, _, _)) = motion
                .claims
                .iter()
                .find(|&&(_, id, z)| id == Some(avatar) && z == 0)
            else {
                continue;
            };
            let controls = controls && !motion.steered_above;
            let car = source.chassis(i as u32 + 1);
            // Who does not steer and has no seat stands there like anybody.
            if !controls && source.parked() && car.native_floor(data, here) {
                continue;
            }
            if !car.native_seat(data, index, here, false) {
                continue;
            }
            let controlling = controls && !motion.is_locked && car.native_controls(data, here);
            if controls && !controlling {
                inventory.warnings.insert("Saved controls were locked, damaged or unavailable. The survivor starts as a passenger.".into());
            }
            // Above the ground an engine without a pilot goes on: to turn it
            // off would drop everybody.
            let airspeed = (motion.flying && self.origin[2] > 0)
                .then(|| car.native_airspeed(data, motion.velocity))
                .flatten();
            let engine_on =
                motion.engine_on && (controlling || airspeed.is_some()) && car.native_powered(data);
            let supported = !motion.skidding
                && !motion.falling
                && !motion.flying
                && !motion.floating
                && motion.vertical_velocity == 0;
            let speed = if let Some(airspeed) = airspeed {
                airspeed
            } else if engine_on && supported {
                car.native_speed(data, inventory.data, motion.velocity)
            } else {
                0
            };
            if motion.engine_on != engine_on {
                inventory.warnings.insert(
                    "Saved vehicle engine turned off. No usable driver or drive power.".into(),
                );
            }
            if motion.velocity != 0 && airspeed.is_none() {
                inventory.warnings.insert(format!(
                    "Saved vehicle velocity {} cm/s converts to {speed} squares per second after rounding and land speed limits. Unsupported motion stops.",
                    motion.velocity
                ));
            }
            let mut passengers = BTreeMap::new();
            for &(part, owner, z) in &motion.claims {
                let Some(owner) = owner else { continue };
                if z == 0
                    && !duplicate.contains(&owner)
                    && self.actors.aboard.contains(&owner)
                    && self.actors.residents.iter().any(|n| {
                        n.id == owner
                            && n.follows
                            && !n.hostile
                            && n.state.as_ref().is_some_and(|s| s.webbed == 0)
                            && car.native_seat(data, part, n.position, true)
                    })
                {
                    passengers.insert(owner, part);
                }
            }
            return Ok(Some(Boarding {
                vehicle: car.id,
                avatar,
                seat: index,
                controlling,
                locked: motion.is_locked,
                engine_on,
                speed,
                passengers,
            }));
        }
        Ok(None)
    }

    /// Whether somebody without a seat can stay at `at`: a floor or doorway of
    /// a parked vehicle on dry ground.
    fn stands(&self, at: Point, inventory: &Inventory<'_>) -> Result<bool> {
        let data = inventory.data.vehicle_catalog()?;
        let floor = self
            .fleet
            .iter()
            .any(|car| car.parked() && car.chassis(0).native_floor(data, at));
        Ok(floor && crate::world::vehicles::road(&self.map(inventory.data, true)?, at))
    }

    /// Unresolved riders cannot remain inside a parked footprint. Do not
    /// choose an unseen map, a trap, a hazard or another actor as an exit.
    fn on_foot(
        &self,
        from: Point,
        player: Option<Point>,
        inventory: &Inventory<'_>,
    ) -> Result<Point> {
        let mut blocked = HashSet::new();
        for car in &self.fleet {
            let chassis = car.chassis(0);
            blocked.extend(
                chassis
                    .parts
                    .iter()
                    .filter_map(|part| chassis.position(part.offset)),
            );
        }
        if !blocked.contains(&from) {
            return Ok(from);
        }
        let map = self.map(inventory.data, true)?;
        blocked.extend(player);
        blocked.extend(self.actors.residents.iter().map(|r| r.position));
        blocked.extend(self.actors.monsters.iter().map(|m| m.0));
        blocked.extend(map.initial_traps().iter().map(|trap| trap.position));
        if let Some(conditions) = &self.conditions {
            blocked.extend(conditions.harmful(inventory.data));
        }
        Direction::ALL
            .into_iter()
            .filter_map(|d| from.neighbor(d))
            .filter(|p| {
                // The starting overmap tile determines which 5×5 area was read.
                (player.is_some() || (p.x / 24 == from.x / 24 && p.y / 24 == from.y / 24))
                    && !blocked.contains(p)
                    && crate::world::vehicles::road(&map, *p)
            })
            .min_by_key(|p| (p.x.abs_diff(from.x) + p.y.abs_diff(from.y), p.y, p.x))
            .context("no safe adjacent exit for an unlinked BN vehicle occupant")
    }
}
