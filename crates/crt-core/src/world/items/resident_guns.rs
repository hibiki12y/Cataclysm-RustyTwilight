//! Resident firearms live in `items.cargo`, outside the survivor's batches.
//! These helpers read, load, spend and check cargo guns without mutating the
//! survivor's fire-mode switches or carried counts.

use std::borrow::Cow;

use super::{ammunition::Installed, ammunition::Load, GunCondition, GunEvent, Item, World};
use crate::{random::Random, GunStats};

#[derive(Clone, Copy, Debug)]
pub(in crate::world) struct HeldGun {
    pub kind: Item,
    pub ammo: Option<Item>,
    pub rounds: u16,
    pub capacity: u16,
    pub magazine: Option<u64>,
    pub integral: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(in crate::world) struct Loaded {
    pub used_up: bool,
    pub came_out: Option<u64>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(in crate::world) struct CargoSupply {
    pub id: u64,
    pub rounds: u16,
    pub magazine: bool,
    pub cost: u32,
}

impl<'a> World<'a> {
    /// Handling cost to put an ejected magazine back into a resident's pack.
    pub(in crate::world) fn cargo_put_away_cost(&self, id: u64) -> u32 {
        let ml = self.cargo_dimensions(id).map_or(0, |(_, vol)| vol);
        (100 + ml / 20).min(400) as u32
    }

    /// Handling cost of loading a magazine or a batch of loose rounds.
    fn cargo_handling_cost(&self, item: Item, volume_ml: u64) -> u32 {
        let mut handling = (volume_ml / 20).min(200) as u32;
        if self
            .item_definition(item)
            .is_some_and(|d| d.flags.contains("MAG_BULKY"))
        {
            handling = (f64::from(handling) * 1.5) as u32;
        }
        handling
    }

    /// A cargo item if it is a firearm residents can use (not a launcher,
    /// UPS gun, ammo-less gun, or loaded with an explosive round).
    pub(in crate::world) fn cargo_gun(&self, id: u64) -> Option<(HeldGun, Cow<'a, GunStats>)> {
        let batch = self.items.cargo.get(&id)?;
        let kind = batch.kind;
        let data = self.map.catalog();
        let base = data.gun_stats(kind)?;
        if base.skill == "launcher" || base.ammo_types.is_empty() {
            return None;
        }
        let level = self.weapon_durability(kind).map_or(0, |d| {
            crate::catalog::damage_level(batch.damage, d.max_damage)
        });
        let gun = self.fitted_gun(id, kind, level)?;
        let installed = self.items.ammo.installed.get(&id);
        let integral = gun.integral() || gun.reload_and_shoot;
        let holder = installed.map_or(id, |m| m.id);
        let load = self.items.ammo.loads.get(&holder);
        if let Some(load) = load {
            if data.explosion_stats(load.ammo).is_some() {
                return None;
            }
        }
        let capacity = if gun.integral() {
            gun.clip_size
        } else if gun.reload_and_shoot {
            gun.ammo_to_fire
        } else {
            installed
                .and_then(|m| data.magazine_stats(m.batch.kind))
                .map_or(0, |m| m.capacity)
        };
        let held = HeldGun {
            kind,
            ammo: load.map(|l| l.ammo),
            rounds: load.map_or(0, |l| l.rounds),
            capacity,
            magazine: installed.map(|m| m.id),
            integral,
        };
        Some((held, gun))
    }

    /// Rounds remaining in a loose ammo pack in `items.cargo`. A full pack
    /// has no entry in `portions`.
    pub(in crate::world) fn cargo_loose_rounds(&self, id: u64) -> Option<u16> {
        let kind = self.items.cargo.get(&id)?.kind;
        self.map.catalog().ammo_stats(kind)?;
        Some(
            self.items
                .portions
                .get(&id)
                .copied()
                .unwrap_or(self.item_definition(kind)?.default_charges.max(1)),
        )
    }

    /// Load of a detached magazine sitting in `items.cargo`.
    pub(in crate::world) fn cargo_magazine_load(&self, id: u64) -> Option<(Item, u16)> {
        let kind = self.items.cargo.get(&id)?.kind;
        self.map.catalog().magazine_stats(kind)?;
        let load = self.items.ammo.loads.get(&id)?;
        Some((load.ammo, load.rounds))
    }

    /// Default ammunition item id for a gun (or its default magazine's default
    /// ammo), if one is usable (non-explosive).
    pub(in crate::world) fn default_ammo_for(&self, gun: &GunStats) -> Option<Item> {
        let data = self.map.catalog();
        let by_gun = gun
            .default_ammo
            .as_deref()
            .and_then(|id| data.item_kind(id))
            .filter(|&k| data.ammo_stats(k).is_some_and(|a| gun.accepts_ammo(a)));
        let by_mag = || {
            let mag = data.item_kind(gun.default_magazine.as_deref()?)?;
            let ammo = data.item_kind(data.magazine_stats(mag)?.default_ammo.as_deref()?)?;
            data.ammo_stats(ammo)
                .is_some_and(|a| gun.accepts_ammo(a))
                .then_some(ammo)
        };
        let by_caliber = || {
            gun.ammo_types.iter().find_map(|cal| {
                data.caliber_ammo(cal).into_iter().find_map(|id| {
                    let kind = data.item_kind(id)?;
                    let stats = data.ammo_stats(kind)?;
                    stats.default_for_type.then_some(kind)
                })
            })
        };
        let ammo = by_gun.or_else(by_mag).or_else(by_caliber)?;
        data.explosion_stats(ammo).is_none().then_some(ammo)
    }

    /// Supplies from `ids` that can reload `gun_id`, with BN reload costs.
    /// `want_loose`: whether loose rounds are considered (true in danger or
    /// for integral/RAS guns).
    pub(in crate::world) fn cargo_supplies(
        &self,
        gun_id: u64,
        ids: &[u64],
        strength: u8,
        skill: u8,
        want_loose: bool,
    ) -> Vec<CargoSupply> {
        let Some((held, gun)) = self.cargo_gun(gun_id) else {
            return Vec::new();
        };
        let data = self.map.catalog();
        let mag_kind = held.magazine.and_then(|mid| {
            self.items
                .ammo
                .installed
                .get(&gun_id)
                .filter(|m| m.id == mid)
                .map(|m| m.batch.kind)
        });
        let mut out = Vec::new();
        for &id in ids {
            let Some(batch) = self.items.cargo.get(&id) else {
                continue;
            };
            if let Some(mag_stats) = data.magazine_stats(batch.kind) {
                let mag_id = self.item_id(batch.kind);
                if !gun.integral()
                    && !gun.reload_and_shoot
                    && gun.accepts_magazine(mag_id)
                    && mag_stats.capacity > 0
                {
                    if let Some((ammo, rounds)) = self.cargo_magazine_load(id) {
                        if rounds > 0
                            && data.explosion_stats(ammo).is_none()
                            && data.ammo_stats(ammo).is_some_and(|a| gun.accepts_ammo(a))
                        {
                            let vol = self.cargo_dimensions(id).map_or(0, |(_, v)| v);
                            let handling = self.cargo_handling_cost(batch.kind, vol);
                            let cost = gun.reload_cost_with_skill(strength, handling, skill);
                            out.push(CargoSupply {
                                id,
                                rounds,
                                magazine: true,
                                cost,
                            });
                        }
                    }
                }
                continue;
            }
            if want_loose && (held.integral || held.magazine.is_some()) {
                if let Some(rounds) = self.cargo_loose_rounds(id) {
                    if rounds > 0
                        && data.explosion_stats(batch.kind).is_none()
                        && held.ammo.map_or(true, |a| a == batch.kind)
                        && self.accepts_round(&gun, mag_kind, batch.kind)
                    {
                        let def = self.item_definition(batch.kind).expect("ammo def");
                        let fit = held.capacity.saturating_sub(held.rounds).min(rounds);
                        let vol = def.volume_for(fit.max(1));
                        let handling = (vol / 20).min(200) as u32;
                        let cost = gun.reload_cost_with_skill(strength, handling, skill);
                        out.push(CargoSupply {
                            id,
                            rounds,
                            magazine: false,
                            cost,
                        });
                    }
                }
            }
        }
        out
    }

    /// Loose ammo packs from `ids` that fit a detached cargo magazine.
    pub(in crate::world) fn cargo_magazine_supplies(
        &self,
        mag_id: u64,
        ids: &[u64],
        gun_skill: u8,
    ) -> Vec<CargoSupply> {
        let Some(mag_batch) = self.items.cargo.get(&mag_id) else {
            return Vec::new();
        };
        let data = self.map.catalog();
        let Some(mag_stats) = data.magazine_stats(mag_batch.kind) else {
            return Vec::new();
        };
        let current = self.items.ammo.loads.get(&mag_id);
        let cur_rounds = current.map_or(0, |l| l.rounds);
        if cur_rounds >= mag_stats.capacity {
            return Vec::new();
        }
        let mut out = Vec::new();
        for &id in ids {
            let Some(batch) = self.items.cargo.get(&id) else {
                continue;
            };
            let Some(ammo_stats) = data.ammo_stats(batch.kind) else {
                continue;
            };
            if !mag_stats.accepts_ammo(ammo_stats)
                || data.explosion_stats(batch.kind).is_some()
                || current.is_some_and(|l| l.ammo != batch.kind)
            {
                continue;
            }
            let Some(rounds) = self.cargo_loose_rounds(id).filter(|&r| r > 0) else {
                continue;
            };
            let fit = mag_stats.capacity.saturating_sub(cur_rounds).min(rounds);
            let vol = self
                .item_definition(batch.kind)
                .map_or(0, |d| d.volume_for(fit));
            let handling = self.cargo_handling_cost(mag_batch.kind, vol);
            let cost = mag_stats.reload_cost_with_skill(fit, handling, gun_skill);
            out.push(CargoSupply {
                id,
                rounds,
                magazine: false,
                cost,
            });
        }
        out
    }

    /// Count total usable rounds a resident has for a cargo gun (loaded,
    /// fitting magazines if `include_spares`, and loose rounds for integral
    /// or RAS guns if `include_spares`).
    pub(in crate::world) fn cargo_gun_rounds(
        &self,
        gun_id: u64,
        carried: &[u64],
        include_spares: bool,
    ) -> u16 {
        let Some((held, gun)) = self.cargo_gun(gun_id) else {
            return 0;
        };
        let mut total = u32::from(held.rounds);
        if !include_spares {
            return total.min(u32::from(u16::MAX)) as u16;
        }
        let data = self.map.catalog();
        for &id in carried {
            let Some(batch) = self.items.cargo.get(&id) else {
                continue;
            };
            if !gun.integral()
                && !gun.reload_and_shoot
                && data.magazine_stats(batch.kind).is_some()
                && gun.accepts_magazine(self.item_id(batch.kind))
            {
                if let Some((ammo, r)) = self.cargo_magazine_load(id) {
                    if data.explosion_stats(ammo).is_none()
                        && data.ammo_stats(ammo).is_some_and(|a| gun.accepts_ammo(a))
                    {
                        total += u32::from(r);
                    }
                }
            } else if held.integral {
                if let Some(r) = self.cargo_loose_rounds(id) {
                    if data.explosion_stats(batch.kind).is_none()
                        && held.ammo.map_or(true, |a| a == batch.kind)
                        && self.accepts_round(&gun, None, batch.kind)
                    {
                        total += u32::from(r);
                    }
                }
            }
        }
        total.min(u32::from(u16::MAX)) as u16
    }

    /// Remove one cargo unit and all per-id records belonging to it.
    pub(in crate::world) fn consume_cargo(&mut self, id: u64) {
        let batch = self.items.cargo.remove(&id).expect("cargo item");
        self.items
            .quantities
            .get_mut(&batch.kind)
            .expect("live cargo item")
            .total -= u32::from(batch.count);
        self.items.end_nested(id);
        self.items.forget(id);
    }

    fn load_loose_into(&mut self, holder: u64, supply: u64, rounds: u16) -> Loaded {
        let kind = self.items.cargo.get(&supply).expect("cargo ammo").kind;
        let available = self.cargo_loose_rounds(supply).expect("loose rounds");
        debug_assert!(rounds > 0 && rounds <= available);
        let entry = self.items.ammo.loads.entry(holder).or_insert(Load {
            ammo: kind,
            rounds: 0,
        });
        debug_assert_eq!(entry.ammo, kind);
        entry.rounds = entry.rounds.saturating_add(rounds);
        if rounds == available {
            self.consume_cargo(supply);
            Loaded {
                used_up: true,
                came_out: None,
            }
        } else {
            self.items.portions.insert(supply, available - rounds);
            Loaded {
                used_up: false,
                came_out: None,
            }
        }
    }

    /// Reload a cargo gun with either a cargo magazine or `rounds` from a
    /// loose ammo pack in cargo. Counts in `quantities.total` stay unchanged
    /// when a magazine moves between cargo and the gun.
    pub(in crate::world) fn load_cargo_gun(
        &mut self,
        gun: u64,
        supply: u64,
        rounds: u16,
    ) -> Loaded {
        let supply_kind = self.items.cargo.get(&supply).expect("cargo supply").kind;
        if self.map.catalog().magazine_stats(supply_kind).is_some() {
            let batch = self.items.cargo.remove(&supply).expect("cargo magazine");
            let came_out = self
                .items
                .ammo
                .installed
                .insert(gun, Installed { id: supply, batch })
                .map(|old| {
                    self.items.cargo.insert(old.id, old.batch);
                    old.id
                });
            return Loaded {
                used_up: true,
                came_out,
            };
        }
        let holder = self.items.ammo.installed.get(&gun).map_or(gun, |m| m.id);
        self.load_loose_into(holder, supply, rounds)
    }

    /// Fill a detached cargo magazine from a loose cargo ammo pack.
    pub(in crate::world) fn fill_cargo_magazine(
        &mut self,
        magazine: u64,
        supply: u64,
        rounds: u16,
    ) -> Loaded {
        self.load_loose_into(magazine, supply, rounds)
    }

    /// Consume `ammo_to_fire` rounds from a cargo gun. Drops empty loads from
    /// `items.ammo.loads` so snapshots remain valid.
    pub(in crate::world) fn spend_cargo_round(&mut self, gun: u64) -> Option<Item> {
        let (held, stats) = self.cargo_gun(gun)?;
        let required = stats.ammo_to_fire;
        if held.rounds < required {
            return None;
        }
        let holder = held.magazine.unwrap_or(gun);
        let load = self.items.ammo.loads.get_mut(&holder)?;
        let ammo = load.ammo;
        load.rounds -= required;
        if load.rounds == 0 {
            self.items.ammo.loads.remove(&holder);
        }
        Some(ammo)
    }

    /// Reliability check and wear update for a resident's cargo gun, using the
    /// caller's random stream (`combat_state().rolls`).
    pub(in crate::world) fn check_cargo_gun(
        &mut self,
        gun_id: u64,
        ammo: Item,
        rolls: &mut Random,
        event: &mut GunEvent,
    ) -> bool {
        let Some((held, gun_stats)) = self.cargo_gun(gun_id) else {
            return false;
        };
        if !self.gun_reliability_enabled() {
            return true;
        }
        let gun = gun_stats.reliability;
        let round = self.map.catalog().loaded_ammo(ammo).expect("loaded round");
        let mut condition = self
            .items
            .ammo
            .condition
            .get(&gun_id)
            .copied()
            .unwrap_or_default();
        if let Err(reason) = condition.check(gun, round, false, rolls, event) {
            if condition == GunCondition::default() {
                self.items.ammo.condition.remove(&gun_id);
            } else {
                self.items.ammo.condition.insert(gun_id, condition);
            }
            event.failure = Some(reason);
            return false;
        }
        let damage = condition.after_shot(gun, round, rolls);
        if condition == GunCondition::default() {
            self.items.ammo.condition.remove(&gun_id);
        } else {
            self.items.ammo.condition.insert(gun_id, condition);
        }
        if damage > 0 {
            let max_damage = self
                .weapon_durability(held.kind)
                .map_or(0, |d| d.max_damage);
            if let Some(batch) = self.items.cargo.get_mut(&gun_id) {
                if batch.damage < max_damage {
                    batch.damage = batch
                        .damage
                        .saturating_add(u32::from(damage))
                        .min(max_damage);
                    event.damage = event.damage.saturating_add(damage);
                }
            }
        }
        true
    }
}

#[cfg(test)]
impl World<'_> {
    pub(in crate::world) fn test_install_cargo_mag(&mut self, gun: u64, mag: u64) {
        let batch = self.items.cargo.remove(&mag).expect("cargo mag");
        self.items
            .ammo
            .installed
            .insert(gun, Installed { id: mag, batch });
    }

    pub(in crate::world) fn test_load_cargo_holder(
        &mut self,
        holder: u64,
        ammo: Item,
        rounds: u16,
    ) {
        self.items.ammo.loads.insert(holder, Load { ammo, rounds });
    }

    pub(in crate::world) fn test_set_cargo_portion(&mut self, id: u64, count: u16) {
        self.items.portions.insert(id, count);
    }

    pub(in crate::world) fn test_item_total(&self, kind: Item) -> u32 {
        self.items.quantities.get(&kind).map_or(0, |q| q.total)
    }
}
