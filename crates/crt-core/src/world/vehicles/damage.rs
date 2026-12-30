//! The one way for a mounted part to lose health, after BN `vehicle::damage`,
//! `damage_direct` and `mod_hp`. Crashes, wheels on a trap, blasts and every
//! later cause end in [`Vehicle::strike`]. A part that breaks is reported once.
use super::{PartDefinition, TankLiquid, Vehicle, VehicleCatalog, World};
use crate::world::ranged::Contact;
use crate::{random::Random, DamageType, Point};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;

/// What hits one mounted part.
#[derive(Clone, Copy, Debug)]
pub(super) struct Blow {
    amount: u16,
    kind: DamageType,
    /// What the armor on the mount takes away after the threshold.
    shield: u16,
    /// Nothing absorbs a crash, because the integer driving model already
    /// scales it, and nothing resists true damage.
    raw: bool,
}

impl Blow {
    pub fn new(kind: DamageType, amount: u16, shield: u16) -> Self {
        Self {
            amount,
            kind,
            shield,
            raw: kind == DamageType::True,
        }
    }

    pub fn crash(amount: u16) -> Self {
        Self {
            raw: true,
            ..Self::new(DamageType::Bash, amount, 0)
        }
    }

    fn against(self, def: &PartDefinition) -> u16 {
        if self.raw {
            self.amount
        } else if self.amount < (def.durability / 10).min(20) {
            0
        } else {
            let resist = def.resist(self.kind).saturating_add(self.shield);
            self.amount.saturating_sub(resist)
        }
    }
}

/// A part that has just lost its last health, with what its tank held.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub struct BrokenPart {
    pub vehicle: u32,
    pub part: usize,
    pub zone: String,
    /// Where it was hit. A moving vehicle may have rolled on since then.
    pub position: Point,
    pub damage: DamageType,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fuel: Option<String>,
    pub charges: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub liquid: Option<TankLiquid>,
}

/// What one shot did to the parts of a mount.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::world) struct PartShot {
    pub vehicle: u32,
    /// The part that was picked, and its id.
    pub part: usize,
    pub id: String,
    pub kind: DamageType,
    /// What arrived and what flies on.
    pub amount: u16,
    pub left: u16,
    /// Health that the picked part lost.
    pub lost: u16,
    /// The picked part or the armor broke.
    pub broken: bool,
}

/// A blow from outside: aimed at one chosen part, or with no kind a crash
/// that everything on the mount of that part takes in full.
#[derive(Clone, Copy, Debug)]
struct Aim {
    vehicle: u32,
    part: usize,
    kind: Option<DamageType>,
    amount: u16,
}

/// Broken parts whose consequences are still to come. It is empty between
/// two actions and therefore not saved.
#[derive(Clone, Debug, Default)]
pub(super) struct Breakage {
    waiting: VecDeque<BrokenPart>,
    settling: bool,
    /// Vehicles whose working tow hooks must be removed after `waiting` drains
    /// so queued `BrokenPart` part indices never shift mid-settlement.
    unhook: Vec<u32>,
    /// Blows from outside while an action works on its own copy of a vehicle,
    /// which would overwrite them. `None` when no action is under way.
    held: Option<Vec<Aim>>,
}

impl Vehicle {
    /// Take health from one part. Contents go with the last of it. A part
    /// that is already broken takes no damage and is not reported again.
    fn strike(&mut self, data: &VehicleCatalog, index: usize, blow: Blow) -> Option<BrokenPart> {
        let part = &mut self.parts[index];
        let before = part.hp;
        part.hp = before.saturating_sub(blow.against(&data.parts()[&part.part]));
        if before == 0 || part.hp > 0 {
            return None;
        }
        let (charges, liquid) = (std::mem::take(&mut part.charges), part.liquid.take());
        let fuel = part.fuel.clone().filter(|_| charges > 0);
        let offset = part.offset;
        Some(BrokenPart {
            vehicle: self.id,
            part: index,
            zone: self.zone.clone(),
            position: self.position(offset).expect("registered mount"),
            damage: blow.kind,
            fuel,
            charges,
            liquid,
        })
    }

    /// A broken battery takes its charge along.
    fn limit_charge(&mut self, data: &VehicleCatalog, items: &crate::Catalog) {
        self.battery_j = self.battery_j.min(self.capacity(data, items));
    }

    pub(super) fn halt(&mut self, data: &VehicleCatalog, items: &crate::Catalog) {
        self.speed = 0;
        self.engine_on = false;
        self.limit_charge(data, items);
    }
}

impl World<'_> {
    /// Hit a part of `v`, which may be the moving copy of a vehicle. The
    /// caller puts the copy back and then calls `settle_broken_parts`.
    pub(super) fn strike_part(
        &mut self,
        v: &mut Vehicle,
        data: &VehicleCatalog,
        index: usize,
        blow: Blow,
    ) {
        if let Some(broken) = v.strike(data, index, blow) {
            let fleet = self.fleet.as_mut().expect("enabled");
            fleet.breakage.waiting.push_back(broken);
        }
    }

    /// Everything on the mount of part `index` takes the full crash.
    pub(super) fn crash_vehicle(
        &mut self,
        v: &mut Vehicle,
        data: &VehicleCatalog,
        index: usize,
        damage: u16,
    ) {
        let offset = v.parts[index].offset;
        for i in 0..v.parts.len() {
            if v.parts[i].offset == offset {
                self.strike_part(v, data, i, Blow::crash(damage));
            }
        }
        v.halt(data, self.map.catalog());
    }

    /// Let the systems answer for each broken part, in the order in which
    /// they broke. What breaks meanwhile joins the same queue, so a chain
    /// ends after each part of each vehicle at the latest. During an action
    /// they wait for `release_blows`.
    pub(super) fn settle_broken_parts(&mut self) -> Vec<BrokenPart> {
        let mut settled = Vec::new();
        let systems = self.systems();
        let Some(breakage) = self.fleet.as_mut().map(|f| &mut f.breakage) else {
            return settled;
        };
        if breakage.held.is_some() || std::mem::replace(&mut breakage.settling, true) {
            return settled;
        }
        let limit = self
            .fleet
            .as_ref()
            .map_or(0, |f| f.state.vehicles.iter().map(|v| v.parts.len()).sum())
            .max(1);
        let mut seen = std::collections::BTreeSet::new();
        while settled.len() < limit {
            let Some(broken) = self.breakage().waiting.pop_front() else {
                break;
            };
            if !seen.insert((broken.vehicle, broken.part)) {
                continue;
            }
            systems.broken(self, &broken);
            self.settle_broken_fuel(&broken);
            settled.push(broken);
        }
        self.breakage().waiting.clear();
        self.breakage().settling = false;
        let deferred = std::mem::take(&mut self.breakage().unhook);
        for id in deferred {
            if let Some(v) = self
                .fleet
                .as_mut()
                .and_then(|f| f.state.vehicles.iter_mut().find(|v| v.id == id))
            {
                v.unhook();
            }
        }
        settled
    }

    /// Remove a vehicle's working tow hook now, or defer it until the current
    /// `settle_broken_parts` pass finishes draining queued part indices.
    pub(super) fn unhook_or_defer(&mut self, id: u32) {
        if self.breakage().settling {
            self.breakage().unhook.push(id);
        } else if let Some(v) = self
            .fleet
            .as_mut()
            .and_then(|f| f.state.vehicles.iter_mut().find(|v| v.id == id))
        {
            v.unhook();
        }
    }

    /// An action takes a copy of a vehicle and will put it back.
    pub(super) fn hold_blows(&mut self) {
        self.breakage().held = Some(vec![]);
    }

    /// The copy is back. Land what hit any vehicle meanwhile and return every
    /// part that the action broke.
    pub(super) fn release_blows(&mut self) -> Vec<BrokenPart> {
        for aim in self.breakage().held.take().into_iter().flatten() {
            self.land(aim, None);
        }
        self.settle_broken_parts()
    }

    /// The squares of a vehicle on the active floor, as they stand when the
    /// wheel of `contact` is where it was hit.
    fn blast_squares(
        &self,
        contact: Option<Contact>,
    ) -> impl Iterator<Item = (&Vehicle, usize, Point)> + '_ {
        let driven = contact.map(|c| c.vehicle);
        self.vehicles()
            .filter(|v| v.zone == self.active_zone())
            .flat_map(move |v| {
                v.parts.iter().enumerate().filter_map(move |(i, part)| {
                    let at = v.position(part.offset)?;
                    let at = match contact {
                        Some(c) if driven == Some(v.id) => c.place(at)?,
                        _ => at,
                    };
                    Some((v, i, at))
                })
            })
    }

    /// Whether a working part stops movement through this square.
    pub(in crate::world) fn blast_vehicle_obstacle(
        &self,
        at: Point,
        contact: Option<Contact>,
    ) -> bool {
        let Some(fleet) = &self.fleet else {
            return false;
        };
        self.blast_squares(contact).any(|(v, i, p)| {
            let part = &v.parts[i];
            let flags = &fleet.data.parts()[&part.part].flags;
            p == at
                && part.hp > 0
                && flags.contains("OBSTACLE")
                && !(part.systems.is_open() && flags.contains("OPENABLE"))
        })
    }

    /// The record of a folded vehicle needs its item.
    pub(in crate::world) fn holds_folded_vehicle(&self, item: u64) -> bool {
        self.fleet
            .as_ref()
            .is_some_and(|f| f.state.vehicles.iter().any(|v| v.folded_item == Some(item)))
    }

    pub(in crate::world) fn blast_vehicle_at(&self, at: Point, contact: Option<Contact>) -> bool {
        self.blast_squares(contact).any(|(_, _, p)| p == at)
    }

    /// BN `vehicle::damage` without an aimed part: one part of the mount
    /// takes a blow of a blast. A rotor in the last place of the mount takes
    /// half of them before the draw. Armor on the mount takes the full blow.
    pub(in crate::world) fn blast_mount(
        &mut self,
        at: Point,
        amount: u16,
        contact: Option<Contact>,
        rolls: &mut Random,
    ) {
        if amount == 0 {
            return;
        }
        let mounted: Vec<(u32, usize)> = self
            .blast_squares(contact)
            .filter(|&(_, _, p)| p == at)
            .map(|(v, i, _)| (v.id, i))
            .collect();
        let Some(&(vehicle, last)) = mounted.last() else {
            return;
        };
        let data = self
            .fleet
            .as_ref()
            .expect("vehicle at the square")
            .data
            .clone();
        let part = &self.vehicle(vehicle).expect("listed").parts[last];
        let rotor = data.parts()[&part.part].rotor_diameter > 0;
        let part = if rotor && rolls.below(2) == 0 {
            last
        } else {
            let parts: Vec<_> = mounted.iter().filter(|m| m.0 == vehicle).collect();
            parts[rolls.below(parts.len() as u64) as usize].1
        };
        let aim = Aim {
            vehicle,
            part,
            kind: Some(DamageType::Bash),
            amount,
        };
        if contact.is_some() {
            // The wheel sweep has put its copy back and reads this result.
            self.land(aim, contact);
        } else {
            self.blow_from_outside(aim);
        }
    }

    /// A cargo part that breaks spills what it holds on its square.
    pub(super) fn spill_broken_cargo(
        &mut self,
        vehicle: u32,
        before: &[u16],
        contact: Option<Contact>,
    ) {
        let fleet = self.fleet.as_ref().expect("enabled");
        let v = self.vehicle(vehicle).expect("checked");
        let spilled: Vec<_> = v
            .parts
            .iter()
            .enumerate()
            .filter(|&(i, p)| {
                p.hp == 0 && before[i] > 0 && fleet.data.parts()[&p.part].flags.contains("CARGO")
            })
            .filter_map(|(i, p)| {
                let at = v.position(p.offset)?;
                // A wheel blast hit the vehicle where it was at the contact.
                let at = match contact.filter(|c| c.vehicle == vehicle) {
                    Some(c) => c.place(at)?,
                    None => at,
                };
                Some((i, at))
            })
            .collect();
        let zone = v.zone.clone();
        for (part, at) in spilled {
            let v = self.vehicle_mut(vehicle);
            let mut ids = Vec::new();
            // Older records have one shared hold and keep it.
            for i in (0..v.cargo_parts.len()).rev() {
                if v.cargo_parts[i] == part {
                    v.cargo_parts.remove(i);
                    ids.push(v.cargo.remove(i));
                }
            }
            if !ids.is_empty() {
                ids.reverse();
                self.drop_stored_items(&zone, at, ids.into_iter());
                self.invalidate_visibility();
            }
        }
    }

    fn breakage(&mut self) -> &mut Breakage {
        &mut self.fleet.as_mut().expect("enabled").breakage
    }

    /// Hit a chosen part from outside, for example with a claw or a bullet,
    /// as BN `vehicle::damage` does with an aimed blow. Working armor on the
    /// mount takes the full blow and spares the rest, but nothing on the roof.
    /// A blow aimed at the armor itself meets it twice, as in BN. Lights,
    /// coolers, sight and the engine follow at once. A blow aimed at a
    /// `DOOR_MOTOR` lands on the closed door of its mount, as in BN, in the
    /// waves that have vehicle doors.
    ///
    /// Returns what broke. While a vehicle action is under way, for example
    /// for a monster that explodes under the wheels, the blow lands at the end
    /// of the action, also on the driven vehicle. The call then returns nothing
    /// and the parts are in [`VehicleReport::broken`](super::VehicleReport).
    /// Inside the answer of a system to a broken part it returns nothing
    /// either, because the outer call still settles the new ones.
    /// A caller that uses another kind than bash and bullet binds its games to
    /// the BN field `damage_reduction`.
    pub fn damage_vehicle_part(
        &mut self,
        vehicle: u32,
        part: usize,
        kind: DamageType,
        amount: u16,
    ) -> Result<Vec<BrokenPart>> {
        let source = self
            .vehicle(vehicle)
            .filter(|v| v.folded_item.is_none())
            .context("unknown vehicle")?;
        ensure!(part < source.parts.len(), "unknown vehicle part");
        Ok(self.blow_from_outside(Aim {
            vehicle,
            part,
            kind: Some(kind),
            amount,
        }))
    }

    /// BN `vehicle::damage` for a shot at a square. A blow that is not aimed
    /// passes a mount without an obstacle. It hits one part of the mount at
    /// random, a rotor at the front first. `None` means that nothing here
    /// stops the shot, and then nothing was drawn.
    ///
    /// Working armor on the mount decides what flies on. A part that is
    /// already broken lets everything pass, because CRT tears no part off.
    pub(in crate::world) fn shoot_vehicle(
        &mut self,
        p: Point,
        amount: u16,
        kind: DamageType,
        aimed: bool,
        rolls: &mut Random,
    ) -> Option<PartShot> {
        if amount == 0 {
            return None;
        }
        let data = self.fleet.as_ref()?.data.clone();
        let v = self.vehicle_at(p)?;
        let def = |i: usize| &data.parts()[&v.parts[i].part];
        let mount: Vec<_> = (0..v.parts.len())
            .filter(|&i| v.position(v.parts[i].offset) == Some(p))
            .collect();
        if !aimed && !mount.iter().any(|&i| def(i).flags.contains("OBSTACLE")) {
            return None;
        }
        let first = *mount.first()?;
        let rotor = def(first)
            .extra
            .get::<i64>("rotor_diameter")
            .ok()
            .flatten()
            .is_some_and(|n| n > 0);
        let part = if rotor && rolls.below(2) == 0 {
            first
        } else {
            mount[rolls.below(mount.len() as u64) as usize]
        };
        let armor = mount
            .iter()
            .copied()
            .find(|&i| v.parts[i].hp > 0 && def(i).flags.contains("ARMOR"));
        let through = Blow::new(kind, amount, 0);
        let taker = armor.unwrap_or(part);
        let left = match v.parts[taker].hp {
            0 => amount,
            hp => through.against(def(taker)).saturating_sub(hp),
        };
        let exposed = def(part).flags.contains("ROOF") || def(part).location == "on_roof";
        let rest = match armor {
            Some(a) if !exposed => amount.saturating_sub(def(a).resist(kind)),
            _ => amount,
        };
        let breaks = |i: usize, blow: u16| {
            let hp = v.parts[i].hp;
            hp > 0 && Blow::new(kind, blow, 0).against(def(i)) >= hp
        };
        // Armor that is itself the part takes both blows, as in BN.
        let first = match armor {
            Some(a) if a == part => Blow::new(kind, amount, 0).against(def(a)),
            _ => 0,
        };
        let taken = first.saturating_add(Blow::new(kind, rest, 0).against(def(part)));
        let hp = v.parts[part].hp;
        // A report cannot name more than the blow that arrived.
        let lost = taken.min(hp).min(amount);
        let broken = hp > 0 && taken >= hp || armor.is_some_and(|a| breaks(a, amount));
        let shot = PartShot {
            vehicle: v.id,
            part,
            id: v.parts[part].part.clone(),
            kind,
            amount,
            left,
            lost,
            broken,
        };
        self.damage_vehicle_part(shot.vehicle, part, kind, amount)
            .ok()?;
        Some(shot)
    }

    /// Crash into the mount of an existing part from outside, as a closing
    /// gate, a falling roof or a flung body does. It stops the vehicle. Like
    /// an aimed blow it waits while a vehicle action is under way.
    pub(super) fn crash_mount(&mut self, vehicle: u32, part: usize, amount: u16) {
        self.blow_from_outside(Aim {
            vehicle,
            part,
            kind: None,
            amount,
        });
    }

    fn blow_from_outside(&mut self, aim: Aim) -> Vec<BrokenPart> {
        if let Some(held) = &mut self.breakage().held {
            held.push(aim);
            return vec![];
        }
        self.land(aim, None);
        self.settle_broken_parts()
    }

    fn land(&mut self, aim: Aim, contact: Option<Contact>) {
        let Aim {
            vehicle,
            part,
            kind,
            amount,
        } = aim;
        let mut v = self.vehicle(vehicle).expect("checked").clone();
        let data = self.fleet.as_ref().expect("enabled").data.clone();
        let before: Vec<_> = v.parts.iter().map(|p| p.hp).collect();
        match kind {
            Some(kind) => self.pierce_mount(&mut v, &data, part, kind, amount),
            None => self.crash_vehicle(&mut v, &data, part, amount),
        }
        *self.vehicle_mut(vehicle) = v;
        if let Some(kind) = kind {
            if self.vehicle(vehicle).is_some_and(|v| v.parts[part].hp > 0) {
                self.try_explode_surviving_fuel(vehicle, part, kind);
            }
        }
        if self.blast_damage_enabled() {
            self.spill_broken_cargo(vehicle, &before, contact);
        }
        self.reconcile_vehicle_power();
        self.refresh_vehicle_sight();
        self.refresh_senses();
    }

    /// What an aimed blow does to the mount of `part`.
    fn pierce_mount(
        &mut self,
        v: &mut Vehicle,
        data: &VehicleCatalog,
        part: usize,
        kind: DamageType,
        amount: u16,
    ) {
        let def = |p: &super::VehiclePart| &data.parts()[&p.part];
        // A blow at a door motor lands on the strongest closed door of the
        // mount, a broken one too.
        let part = if self.in_wave(crate::world::gates::VEH_ACCESS_DOORS)
            && def(&v.parts[part]).flags.contains("DOOR_MOTOR")
        {
            v.door_behind_motor(data, part).unwrap_or(part)
        } else {
            part
        };
        let hit = def(&v.parts[part]);
        let offset = v.parts[part].offset;
        let armor = v
            .parts
            .iter()
            .position(|p| p.hp > 0 && p.offset == offset && def(p).flags.contains("ARMOR"));
        let exposed = hit.flags.contains("ROOF") || hit.location == "on_roof";
        let mut rest = amount;
        if let Some(armor) = armor {
            if !exposed {
                rest = amount.saturating_sub(def(&v.parts[armor]).resist(kind));
            }
            self.strike_part(v, data, armor, Blow::new(kind, amount, 0));
        }
        self.strike_part(v, data, part, Blow::new(kind, rest, 0));
        let items = self.map.catalog();
        v.limit_charge(data, items);
        let upstairs = v.has_decks()
            && self.is_aboard(v.id)
            && self.boarded_vehicle().is_some_and(Vehicle::is_upper_deck);
        let driven = self.drive_source(v, data, 2).is_some()
            && (upstairs || self.berth(v, data) == Some(self.player))
            // The last working controls with a seat keep the engine alive.
            && (!self.rider() || self.has_wheel(v, data))
            && (!self.vehicle_hazards_enabled() || v.speed.abs() <= v.rolling_limit(data, items));
        if v.engine_on && !driven {
            v.halt(data, items);
        }
    }
}

#[cfg(test)]
mod tests;
