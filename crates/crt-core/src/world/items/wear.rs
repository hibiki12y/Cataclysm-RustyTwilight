//! Consumable gunmods retain native thousandths through removal and refitting.
//! Rust is a separate inventory check when swimming through salt water.
use super::{GunEvent, Item, World};
use crate::{random::Random, AmmoStats, GunModWear};
use anyhow::{ensure, Result};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GunModDamage {
    pub id: u64,
    pub damage: u32,
    pub destroyed: bool,
}

impl GunModWear {
    fn roll(self, ammo: &AmmoStats, rolls: &mut Random) -> u32 {
        let pressure = (10 * i64::from(ammo.loudness) + i64::from(ammo.recoil() / 2)) / 100;
        let mut damage = ((pressure as f64).powi(3) * 6.5) as u32 / self.divisor;
        if damage < 1000 {
            damage += rolls.below(201) as u32;
        }
        if (self.chance > 1 && rolls.below(u64::from(self.chance)) != 0) || damage < 800 {
            return 0;
        }
        damage
    }
}

impl World<'_> {
    pub fn prepare_gun_wear(&mut self) -> Result<()> {
        ensure!(
            self.elapsed_moves == 0 && self.gun_maintenance_enabled() && !self.gun_wear,
            "gun wear requires a new gun maintenance campaign"
        );
        if !self.items.found.is_empty() {
            let mut staged = self.clone();
            staged.prepare_found_guns()?;
            self.items = staged.items;
        }
        self.gun_wear = true;
        Ok(())
    }

    pub fn gun_wear_enabled(&self) -> bool {
        self.gun_wear && self.gun_reliability_enabled()
    }

    pub(super) fn wreck_limit(&self, kind: Item) -> Option<u32> {
        if !self.items.exact_wrecks {
            return None;
        }
        self.map.catalog().wreck_limit(self.item_id(kind))
    }

    /// Raw BN damage of a wreck, including an undamaged one. A wreck is
    /// ordinary salvage and cannot be deployed as an inactive robot.
    pub fn wreck_damage(&self, id: u64) -> Option<u32> {
        let (_, batch) = self.items.batch(id)?;
        self.wreck_limit(batch.kind)?;
        Some(batch.damage)
    }

    pub(super) fn wear_step(&self, kind: Item) -> u32 {
        if self.wreck_limit(kind).is_some() {
            1000
        } else {
            1
        }
    }

    pub(in crate::world) fn additional_damage_limit(&self, kind: Item) -> u32 {
        if let Some(limit) = self.wreck_limit(kind) {
            return limit;
        }
        if self.in_wave(crate::world::gates::W_LOCKS)
            && self.map.catalog().pick_wears(self.item_id(kind))
        {
            return self.item_definition(kind).map_or(0, |d| d.max_damage);
        }
        // A magazine and a watertight vessel keep the damage that BN saved,
        // also when nothing here wears them.
        if self.in_wave(crate::world::gates::B_EXACT_WEAR) {
            if let Some(def) = self
                .item_definition(kind)
                .filter(|d| d.kind == "MAGAZINE" || d.container.is_some_and(|slot| slot.watertight))
            {
                return def.max_damage;
            }
        }
        if !self.gun_wear {
            return 0;
        }
        if let Some(part) = self.map.catalog().gun_mod_stats(kind).and_then(|p| p.wear) {
            return part.max_damage;
        }
        self.item_definition(kind)
            .filter(|d| {
                (d.materials.contains("iron") || d.kind == "MAGAZINE") && !d.count_by_charges
            })
            .map_or(0, |d| d.max_damage)
    }

    /// The damage of a lock pick, in whole levels.
    pub(in crate::world) fn pick_damage(&self, id: u64) -> u32 {
        self.items.batch(id).map_or(0, |(_, batch)| batch.damage)
    }

    /// One level of damage on this one lock pick. The others of its stack
    /// stay whole.
    pub(in crate::world) fn wear_pick(&mut self, id: u64) {
        let damage = self.items.isolate(id).damage;
        self.set_wear_units(id, damage + 1);
    }

    /// The most damage that one copy can have, on its own or inside a craft.
    pub(in crate::world) fn damage_limit(&self, kind: Item) -> u32 {
        let pet = self
            .item_definition(kind)
            .and_then(|d| d.pet_armor.as_ref());
        self.weapon_durability(kind)
            .map_or(0, |d| d.max_damage)
            .max(self.armor_profile(kind).map_or(0, |p| p.max_damage))
            .max(self.additional_damage_limit(kind))
            .max(pet.map_or(0, |a| a.max_damage))
            // A gun that CRT cannot fire still wears and can be repaired.
            .max(
                self.item_definition(kind)
                    .filter(|d| d.kind == "GUN" && self.gun_upkeep())
                    .and_then(|d| d.gun_durability)
                    .map_or(0, |d| d.max_damage),
            )
    }

    /// The same with the marks of blows on a thing that is no weapon.
    pub(in crate::world) fn marked_limit(&self, kind: Item) -> u32 {
        let grip = self.any_grip(kind).map_or(0, |grip| grip.1.max_damage);
        self.damage_limit(kind).max(grip)
    }

    /// Return the accumulated damage and the last serviceable value.
    pub fn gun_mod_damage(&self, id: u64) -> Option<(u32, u32)> {
        if !self.gun_wear_enabled() {
            return None;
        }
        let batch = self.items.batch(id).map(|(_, batch)| batch).or_else(|| {
            self.items
                .ammo
                .mods
                .values()
                .flatten()
                .find(|p| p.id == id)
                .map(|p| p.batch)
        })?;
        let part = self.map.catalog().gun_mod_stats(batch.kind)?.wear?;
        Some((batch.damage, part.max_damage))
    }

    pub(in crate::world) fn valid_mod_damage(&self, gun: u64, part: GunModDamage) -> bool {
        if !self.gun_wear_enabled()
            || part.damage < 800
            || part.id == 0
            || part.id > self.items.last_id
        {
            return false;
        }
        if part.destroyed {
            return self.items.batch(part.id).is_none()
                && !self
                    .zones
                    .parked
                    .values()
                    .any(|zone| zone.ground.parked_kind(part.id).is_some())
                && !self.items.cargo.contains_key(&part.id)
                && !self
                    .items
                    .ammo
                    .mods
                    .values()
                    .flatten()
                    .any(|m| m.id == part.id)
                && !self.items.ammo.installed.values().any(|m| m.id == part.id);
        }
        self.gun_mods(gun).any(|(id, _)| id == part.id)
            && self
                .gun_mod_damage(part.id)
                .is_some_and(|(total, _)| total >= part.damage)
    }

    pub(super) fn wear_attachments(&mut self, ammo: &AmmoStats, event: &mut GunEvent) {
        let Some(parts) = self.items.ammo.mods.get_mut(&event.weapon) else {
            return;
        };
        let catalog = self.map.catalog();
        let rolls = &mut self.ranged.as_mut().expect("enabled").rolls;
        parts.retain_mut(|part| {
            let Some(wear) = catalog.gun_mod_stats(part.batch.kind).and_then(|p| p.wear) else {
                return true;
            };
            let damage = wear.roll(ammo, rolls);
            if damage == 0 {
                return true;
            }
            let destroyed = damage > wear.max_damage - part.batch.damage;
            event.attachment = Some(GunModDamage {
                id: part.id,
                damage,
                destroyed,
            });
            if !destroyed {
                part.batch.damage += damage;
                return true;
            }
            self.items
                .quantities
                .get_mut(&part.batch.kind)
                .expect("installed part")
                .total -= 1;
            self.items.provenance.remove(&part.id);
            self.items.alterations.remove(&part.id);
            self.items.native.remove(part.id);
            if let Some(w) = self.items.workshop.as_mut() {
                w.forget(part.id);
            }
            false
        });
        if parts.is_empty() {
            self.items.ammo.mods.remove(&event.weapon);
        }
    }

    /// Physical copies corroded during the last swim step, in inventory order.
    pub fn last_rust(&self) -> &[u64] {
        &self.last_rust
    }

    pub(in crate::world) fn valid_rust(&self, id: u64) -> bool {
        self.gun_wear_enabled()
            && self.items.batch(id).is_some_and(|(_, b)| {
                (b.damage > 0
                    || self.spent_accuracy(id, b.kind)
                    || self.lost_reinforcement(id, b.kind))
                    && b.position.is_none()
                    && !self.items.equipped(id)
                    && self
                        .item_definition(b.kind)
                        .is_some_and(|d| d.materials.contains("iron"))
            })
    }

    /// Rust that took only the accurized or reinforced level leaves no
    /// damage.
    fn spent_accuracy(&self, id: u64, kind: Item) -> bool {
        self.gun_upkeep()
            && !self.garment_reinforced(id)
            && self
                .item_definition(kind)
                .is_some_and(|d| d.kind == "GUN" || d.reinforceable)
    }

    /// inventory::rust_iron_items excludes worn and wielded items. Check each
    /// loose copy independently and isolate only a copy that actually rusted.
    pub(in crate::world) fn rust_inventory(&mut self) {
        let mut rolls = self.wear_rolls;
        let mut rust = Vec::new();
        for (first, batch) in self.items.batches().filter(|(_, b)| b.position.is_none()) {
            let Some(def) = self.item_definition(batch.kind) else {
                continue;
            };
            if def.count_by_charges
                || !def.materials.contains("iron")
                || def.flags.contains("WATERPROOF_GUN")
                || def.flags.contains("WATERPROOF")
            {
                continue;
            }
            let scale = if self
                .map
                .catalog()
                .gun_mod_stats(batch.kind)
                .is_some_and(|m| m.wear.is_some())
            {
                1000
            } else {
                self.wear_step(batch.kind)
            };
            let max = def.max_damage.saturating_mul(scale);
            if batch.damage.saturating_mul(2) >= max {
                continue;
            }
            let interval = (14. * (0.5 * (def.volume_ml as f64 / 250.).max(0.05)).cbrt()) as u64;
            for n in 0..batch.units() {
                let id = first + u64::from(n);
                if !self.items.equipped(id)
                    && !self
                        .fitted_gun_stats(id)
                        .is_some_and(|g| g.reliability.waterproof)
                    && rolls.below(500) == 0
                    && rolls.below(interval) == 0
                {
                    rust.push((id, (batch.damage + scale).min(max)));
                }
            }
        }
        self.wear_rolls = rolls;
        for (id, damage) in rust {
            // In BN the rust takes the accurized or reinforced level first.
            let raised = (self.gun_upkeep()
                || self.in_wave(super::super::gates::ITEMS_GUN_UPKEEP_WEAPONS))
                && self.garment_reinforced(id);
            if raised {
                self.absorb_reinforcement(id, 1);
                #[cfg(feature = "lua")]
                if let Some((_, batch)) = self.items.batch(id) {
                    self.lua_reinforcement_lost(id, batch.kind);
                }
            } else {
                self.set_wear_units(id, damage);
            }
            self.last_rust.push(id);
        }
    }
}
