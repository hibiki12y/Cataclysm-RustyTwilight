//! A contact belongs to a working wheel, never to a frame or a rider. Sweep
//! mount paths only after collision checks have accepted that part of a move.
#[cfg(test)]
mod tests;
use super::{damage::Blow, Vehicle, VehicleCatalog, VehiclePart, World};
use crate::world::ranged::{Contact, Frame};
use crate::{
    fingerprint::Fingerprint, Catalog, DamageType, ExplosionStats, Point, VehicleTrap, WheelHit,
};
use anyhow::{Context, Result};
use std::collections::BTreeMap;

pub(super) enum Sweep<'v> {
    Local(&'v Vehicle),
    Depart { gate: Point, horizontal: bool },
    Enter { gate: Point, horizontal: bool },
}

impl Sweep<'_> {
    fn path(&self, v: &Vehicle, offset: [i16; 2]) -> (Point, Point, bool) {
        let here = v.position(offset).expect("accepted pose");
        let edge = |gate: Point, horizontal: bool| {
            if horizontal {
                Point { x: gate.x, ..here }
            } else {
                Point { y: gate.y, ..here }
            }
        };
        match *self {
            Self::Local(old) => (old.position(offset).expect("departure pose"), here, false),
            Self::Depart { gate, horizontal } => (here, edge(gate, horizontal), false),
            Self::Enter { gate, horizontal } => (edge(gate, horizontal), here, true),
        }
    }
}

/// Convert the power and 0.5 distance factor used by vehicle::handle_trap.
/// The old shrapnel value selects fragments, not a second damage amount.
fn explosion(action: &VehicleTrap) -> ExplosionStats {
    let power = f64::from(action.damage) * 2.0 / 15.0;
    let radius = power.powf(0.25) * (0.75f64.ln() / 0.5f64.ln());
    let fragments = action.shrapnel > 0;
    ExplosionStats {
        damage: power as u16,
        radius: radius as u16,
        fuse: 0,
        fragment_damage: if fragments { power as u16 } else { 0 },
        fragment_range: if fragments { (radius * 2.0) as u16 } else { 0 },
        fragment_type: DamageType::Bullet,
        fragment_armor_percent: 300,
    }
}

impl Vehicle {
    /// Use wheel support and the center of the fitted parts after a puncture.
    /// The integer driving model allows one tile per turn on a limping axle.
    pub(super) fn rolling_limit(&self, data: &VehicleCatalog, catalog: &Catalog) -> i8 {
        if self.is_remote() && self.has_drone_rotors(data) {
            return 4;
        }
        let mut total = 0;
        let mut live = 0;
        let mut stable = false;
        let mut lo = [i16::MAX; 2];
        let mut hi = [i16::MIN; 2];
        for p in &self.parts {
            let def = &data.parts()[&p.part];
            if !def.flags.contains("WHEEL") {
                continue;
            }
            total += 1;
            if p.hp == 0 {
                continue;
            }
            stable |= def.flags.contains("STABLE");
            live += 1;
            for i in 0..2 {
                lo[i] = lo[i].min(p.offset[i]);
                hi[i] = hi[i].max(p.offset[i]);
            }
        }
        if live == 0 {
            return 0;
        }
        if live >= 2 && live == total {
            return 4;
        }
        let mut center = [0i128; 2];
        let mut weight = 0;
        let mut frames = 0;
        for part in &self.parts {
            let def = &data.parts()[&part.part];
            frames += usize::from(def.location == "structure");
            let mass = catalog
                .item_definition(&def.item)
                .map_or(1, |i| i128::from(i.weight_mg).max(1));
            weight += mass;
            for (sum, &axis) in center.iter_mut().zip(&part.offset) {
                *sum += i128::from(axis) * mass;
            }
        }
        if live == 1 && (!stable || frames > 3) {
            return 0;
        }
        let supported = (0..2).all(|i| {
            let axis = (center[i] + weight / 2).div_euclid(weight);
            (i128::from(lo[i])..=i128::from(hi[i])).contains(&axis)
        });
        i8::from(supported)
    }
}

impl World<'_> {
    pub(in crate::world) fn vehicle_protection_hash(&self) -> Result<u64> {
        let data = &self.fleet.as_ref().context("vehicles disabled")?.data;
        let mut hash = Fingerprint::new();
        for (id, d) in data.parts() {
            let mass = self
                .map
                .catalog()
                .item_definition(&d.item)
                .map(|i| i.weight_mg);
            hash.record(&(id, d.bash_resist, d.bullet_resist, mass))?;
        }
        Ok(hash.finish())
    }
    pub(in crate::world) fn valid_wheel_health(&self, part: &VehiclePart, hp: u16) -> bool {
        self.fleet
            .as_ref()
            .and_then(|f| f.data.parts().get(&part.part))
            .is_some_and(|d| d.flags.contains("WHEEL") && hp <= d.durability)
    }
    pub fn vehicle_speed_limit(&self, id: u32) -> Option<i8> {
        let v = self.vehicle(id)?;
        let data = &self.fleet.as_ref()?.data;
        let v = self.vehicle(v.base())?;
        if self.in_wave(crate::world::gates::VEH_WATERCRAFT)
            && self
                .zone_map(&v.zone)
                .is_some_and(|map| self.is_watercraft_ready_on(v, data, map))
        {
            return Some(4);
        }
        Some(self.rolling_limit(v, data))
    }

    /// Clear assignments as soon as an occupant dies. The NPC and its
    /// physical position remain in the population and can still be saved.
    pub(in crate::world) fn release_dead_riders(&mut self) {
        let Some(fleet) = self
            .fleet
            .as_ref()
            .filter(|f| !f.state.passengers.is_empty())
        else {
            return;
        };
        let dead = fleet
            .state
            .passengers
            .keys()
            .copied()
            .filter(|&id| !self.npc(id).is_some_and(|n| n.alive()))
            .collect::<Vec<_>>();
        let seats = &mut self.fleet.as_mut().expect("riders aboard").state.passengers;
        for id in dead {
            seats.remove(&id);
        }
    }

    pub(super) fn sweep_wheels(
        &mut self,
        v: &mut Vehicle,
        data: &VehicleCatalog,
        travel: Sweep<'_>,
    ) -> Result<bool> {
        if !self.vehicle_hazards_enabled() {
            return Ok(false);
        }
        let mut contacts = vec![];
        for (index, part) in v.parts.iter().enumerate() {
            if part.hp == 0
                || !data.parts()[&part.part].flags.contains("WHEEL")
                || v.working(data)
                    .any(|(p, d)| p.offset == part.offset && d.flags.contains("TRAP_PROOF"))
            {
                continue;
            }
            let (start, end, include) = travel.path(v, part.offset);
            if include && self.has_wheel_trap(start) {
                contacts.push((0, index, start));
            }
            if start == end {
                continue;
            }
            for (step, p) in start.line_to(end).enumerate() {
                if self.has_wheel_trap(p) {
                    contacts.push((step + 1, index, p));
                }
            }
        }
        if contacts.is_empty() {
            return Ok(false);
        }
        contacts.sort_by_key(|&(step, index, _)| (step, index));
        self.settle_drive(v, data)?;
        let mut stop = None;
        for (step, index, p) in contacts {
            if stop.is_some_and(|at| step > at) || self.hp == 0 {
                break;
            }
            let before = v.parts[index].hp;
            if before == 0 {
                continue;
            }
            let Some((trap, identified)) = self.trip_wheel(p)? else {
                continue;
            };
            let action = trap.vehicle_data.as_ref().expect("vehicle action");
            if action.do_explosion {
                *self.vehicle_mut(v.id) = v.clone();
                let tire = v.position(v.parts[index].offset).expect("registered mount");
                self.wheel_blast(data, p, tire, explosion(action));
                v.clone_from(self.vehicle(v.id).expect("registered"));
            } else {
                // damage_direct defaults to DT_TRUE. Only a TRAP_PROOF
                // mount prevents the direct hit on the tire.
                let blow = Blow::new(DamageType::True, action.damage, 0);
                self.strike_part(v, data, index, blow);
            }
            let after = v.parts[index].hp;
            if action.do_explosion || after == 0 {
                stop = Some(step);
                v.halt(data, self.map.catalog());
            }
            self.note_wheel_hit(WheelHit {
                vehicle: v.id,
                zone: v.zone.clone(),
                position: p,
                part: index,
                before,
                after,
                exploded: action.do_explosion,
                identified: identified.then(|| trap.id.clone()),
            });
        }
        Ok(stop.is_some())
    }

    fn wheel_blast(
        &mut self,
        data: &VehicleCatalog,
        center: Point,
        tire: Point,
        stats: ExplosionStats,
    ) {
        let extent = stats.radius.max(stats.fragment_range);
        let driven = self.boarded_vehicle().expect("driver").base();
        // Only the final pose is parked in the world. Translate each moving
        // mount back to the instant its tire crossed this particular tile.
        let contact = Contact {
            vehicle: driven,
            center,
            tire,
        };
        let at_contact = |p: Point| contact.place(p).filter(|&q| self.map.at(q).is_some());
        if self.blast_damage_enabled() {
            // The common blast damages parts and residents itself.
            let frame = Frame {
                rider: at_contact(self.player),
                contact: Some(contact),
            };
            self.blast_framed(center, stats, self.elapsed_moves, frame);
            self.release_dead_riders();
            self.reconcile_vehicle_power();
            self.refresh_vehicle_sight();
            return;
        }
        let mut impacts = BTreeMap::new();
        for other in self
            .vehicles()
            .filter(|v| v.zone == self.active_zone() && v.folded_item.is_none())
        {
            for part in &other.parts {
                let Some(at) = other.position(part.offset).and_then(|p| {
                    if other.id == driven {
                        at_contact(p)
                    } else {
                        Some(p)
                    }
                }) else {
                    continue;
                };
                if let Some(dist) = self.exposed(center, at, extent) {
                    impacts.insert((other.id, part.offset), dist);
                }
            }
        }
        let pressure = |d| {
            if d > stats.radius || stats.radius == 0 {
                0
            } else if d > stats.radius / 2 {
                stats.damage / 2
            } else {
                stats.damage
            }
        };
        let shards = |d| {
            if d <= stats.fragment_range {
                stats.fragment_damage
            } else {
                0
            }
        };
        let targets = self
            .npcs()
            .filter(|n| n.alive() && n.zone == self.active_zone())
            .filter_map(|n| {
                let position = if self.is_vehicle_passenger(n.id) {
                    at_contact(n.position)?
                } else {
                    n.position
                };
                let d = self.exposed(center, position, extent)?;
                Some((n.id, pressure(d).saturating_add(shards(d))))
            })
            .collect::<Vec<_>>();
        // All exposure tests use the same pre-damage vehicle silhouettes.
        self.trap_blast(center, stats, self.elapsed_moves, at_contact(self.player));
        for (id, amount) in targets {
            self.hurt_npc(id, amount);
        }
        self.release_dead_riders();
        let catalog = self.map.catalog();
        for ((id, offset), dist) in impacts {
            let mut vehicle = self.vehicle(id).expect("exposed vehicle").clone();
            let armor = vehicle
                .working(data)
                .find(|(p, d)| p.offset == offset && d.flags.contains("ARMOR"))
                .map(|(_, d)| (d.bash_resist, d.bullet_resist))
                .unwrap_or_default();
            for part in 0..vehicle.parts.len() {
                let mount = &vehicle.parts[part];
                if mount.hp == 0 || mount.offset != offset {
                    continue;
                }
                let armored = data.parts()[&mount.part].flags.contains("ARMOR");
                let (bash, bullet) = if armored { (0, 0) } else { armor };
                for (kind, amount, shield) in [
                    (DamageType::Bullet, shards(dist) / 4, bullet),
                    (DamageType::Bash, pressure(dist), bash),
                ] {
                    let blow = Blow::new(kind, amount, shield);
                    self.strike_part(&mut vehicle, data, part, blow);
                }
            }
            vehicle.halt(data, catalog);
            *self.vehicle_mut(id) = vehicle;
        }
        // A parked vehicle may have a remote supply, and the blast can
        // also destroy a battery powering vehicles outside its radius.
        self.reconcile_vehicle_power();
        self.refresh_vehicle_sight();
    }
}
