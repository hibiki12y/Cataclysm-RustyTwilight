//! Installed parts leave the loose inventory but retain their ID, damage
//! and crafting history. A fitted magazine and its rounds have separate IDs.

mod advanced;
pub(in crate::world) mod sawing;
pub use advanced::{GunModFailure, GunModKit, GunModOdds};

use std::borrow::Cow;

use anyhow::{ensure, Result};

use super::{ammunition::Installed, Item, Outcome, World};
use crate::{GunModError, GunStats, Point, ShotStats};

struct Change {
    weapon: u64,
    kind: Item,
    moves: u32,
    destination: Option<Point>,
}

impl<'a> World<'a> {
    pub(in crate::world) fn gun_mod_rules(&self) -> crate::catalog::GunModRules {
        use crate::catalog::GunModRules;
        if self.gun_wear_enabled() && self.auxiliary_guns_enabled() {
            GunModRules::Auxiliary
        } else if self.gun_wear_enabled() {
            GunModRules::Wear
        } else if self.gun_reliability_enabled() {
            GunModRules::Reliability
        } else if self.burst_fire_enabled() {
            GunModRules::Burst
        } else if self.advanced_gun_mods_enabled() {
            GunModRules::Advanced
        } else {
            GunModRules::Passive
        }
    }

    /// The gun with all of `parts`. A sawn barrel or stock needs no mount
    /// from the rules of metal cutting on. Before them every part needs one.
    pub(in crate::world) fn assembled(
        &self,
        weapon: crate::Item,
        parts: &[crate::Item],
    ) -> Result<Cow<'a, GunStats>, GunModError> {
        self.assembled_by(weapon, parts, self.gun_mod_rules())
    }

    /// As [`Self::assembled`] for a gun on a turret or in cargo, which also
    /// holds the guns of the residents.
    pub(in crate::world) fn assembled_on_mount(
        &self,
        weapon: crate::Item,
        parts: &[crate::Item],
    ) -> Result<Cow<'a, GunStats>, GunModError> {
        self.map.catalog().assembled_mounted(
            weapon,
            parts,
            self.gun_mod_rules(),
            self.gun_slings_enabled(),
        )
    }

    /// As [`Self::assembled`] by other rules than those in force. A packed
    /// profession is dressed before its campaign prepares the gun parts.
    pub(in crate::world) fn assembled_by(
        &self,
        weapon: crate::Item,
        parts: &[crate::Item],
        rules: crate::catalog::GunModRules,
    ) -> Result<Cow<'a, GunStats>, GunModError> {
        let data = self.map.catalog();
        if self.ups_gun(weapon).is_some() {
            return data.assembled_mounted(weapon, parts, rules, self.gun_slings_enabled());
        }
        let by_hand = if self.in_wave(crate::gates::ITEMS_METAL_CUTTING) {
            &[]
        } else {
            parts
        };
        data.gun_with_parts_aux(
            weapon,
            parts,
            rules,
            by_hand,
            self.auxiliary_guns_enabled(),
            self.gun_slings_enabled(),
        )
    }

    /// Select the equipment rules before importing a profession or BN save.
    pub fn prepare_gun_mods(&mut self) -> Result<()> {
        ensure!(
            self.elapsed_moves == 0 && !self.gun_mods_enabled,
            "prepare gunmods once before play"
        );
        let mut next = self.clone();
        next.gun_mods_enabled = true;
        // An imported gun brings its own parts, also inside a holster.
        let nested = next.items.nested.batches();
        let nested = nested.filter(|_| !next.items.native_inventory);
        let nested = nested.map(|(id, batch)| (id, *batch));
        let initial: Vec<_> = next
            .items
            .batches()
            .chain(nested)
            .filter(|(_, b)| next.map.catalog().default_mods(b.kind).next().is_some())
            .collect();
        for (id, b) in initial {
            next.issue_gun_mods(id, b.kind, b.units())?;
        }
        *self = next;
        Ok(())
    }

    pub fn gun_mods_enabled(&self) -> bool {
        // BN world construction validates fitted weapons before the survivor
        // and the combat RNG exist. Native items already carry their parts.
        self.gun_mods_enabled
            && (self.ranged_enabled()
                || (self.items.native_inventory && self.gun_wear && self.map.native.is_some()))
    }

    /// A detachable default part is a physical item from the moment the
    /// gun spawns. Native saves provide the actual inventory separately.
    pub(super) fn issue_gun_mods(&mut self, first: u64, kind: Item, count: u16) -> Result<()> {
        let data = self.map.catalog();
        for part in data.default_mods(kind) {
            for index in 0..u64::from(count) {
                let id = first + index;
                self.items.isolate(id);
                let mod_id = self.insert_raw_items(part, 1, None)?;
                self.install_mod(id, mod_id);
            }
        }
        Ok(())
    }

    /// Physical IDs in installation order, even for a dropped or stowed gun.
    pub fn gun_mods(&self, weapon: u64) -> impl Iterator<Item = (u64, Item)> + '_ {
        self.items
            .ammo
            .mods
            .get(&weapon)
            .into_iter()
            .flatten()
            .map(|m| (m.id, m.batch.kind))
    }

    pub(in crate::world) fn mod_kinds(&self, weapon: u64) -> Vec<Item> {
        self.gun_mods(weapon).map(|(_, k)| k).collect()
    }

    pub fn fitted_gun_stats(&self, id: u64) -> Option<Cow<'a, GunStats>> {
        let kind = self.items.batch(id)?.1.kind;
        if self.items.mounted.is_some_and(|m| m.0 == id) {
            return self.mounted_stats(id, kind);
        }
        let level = self.weapon_condition(id).map_or(0, |w| w.level);
        let mut gun = self.fitted_gun(id, kind, level)?;
        if self.gun_mods_enabled()
            && self.advanced_gun_mods_enabled()
            && self.weapon_instance() == Some(id)
            && self.gun_support_available()
        {
            let data = self.map.catalog();
            let parts = self.mod_kinds(id);
            for part in data.integral_mods(kind).chain(parts) {
                if self
                    .item_definition(part)
                    .is_some_and(|d| d.flags.contains("BIPOD"))
                {
                    let handling = data.gun_mod_stats(part)?.handling;
                    gun.to_mut().handling = gun.handling.saturating_add(handling);
                }
            }
        }
        if self.in_wave(crate::world::gates::ITEMS_IMPORT_STATE) {
            if let Some(bonuses) = self.item_state(id).and_then(|s| s.bonuses.as_ref()) {
                gun.to_mut().apply_item_bonuses(bonuses);
            }
        }
        Some(gun)
    }

    /// A gun's effective stats given its physical id, type and damage tier.
    /// Works for cargo guns held by residents as well as survivor batches.
    pub(in crate::world) fn fitted_gun(
        &self,
        id: u64,
        kind: Item,
        level: u8,
    ) -> Option<Cow<'a, GunStats>> {
        let data = self.map.catalog();
        if !self.gun_mods_enabled() {
            let gun = data.gun_stats(kind).or_else(|| self.ups_gun(kind));
            return gun.map(Cow::Borrowed);
        }
        let parts = self.mod_kinds(id);
        let mut gun = self.assembled(kind, &parts).ok()?;
        if self.advanced_gun_mods_enabled() {
            if level > 0 {
                gun.to_mut().wear_level = level as i8;
            }
            // BN damage level -1: an accurized gun.
            if self.gun_upkeep() && self.garment_reinforced(id) {
                gun.to_mut().wear_level = -1;
            }
        }
        Some(gun)
    }

    /// The stats of a turret gun, carried for the moment or in its mount.
    pub(in crate::world) fn mounted_stats(&self, id: u64, kind: Item) -> Option<Cow<'a, GunStats>> {
        let data = self.map.catalog();
        if !self.gun_mods_enabled() {
            return data.mounted_gun(kind).map(|(_, gun)| Cow::Borrowed(gun));
        }
        let mut gun = self.assembled_on_mount(kind, &self.mod_kinds(id)).ok()?;
        if self.advanced_gun_mods_enabled() {
            let damage = self
                .items
                .batch(id)
                .map(|(_, b)| b.damage)
                .or_else(|| self.cargo_damage(id))?;
            let max = self.item_definition(kind)?.gun_durability;
            let level = max.map_or(0, |d| crate::catalog::damage_level(damage, d.max_damage));
            if level > 0 {
                gun.to_mut().wear_level = level as i8;
            }
            // BN damage level -1: an accurized gun.
            if self.gun_upkeep() && self.garment_reinforced(id) {
                gun.to_mut().wear_level = -1;
            }
        }
        Some(gun)
    }

    pub fn loaded_shot(&self, id: u64) -> Option<ShotStats> {
        let state = self.ranged_weapon(id)?;
        let gun = self.fitted_gun_stats(id)?;
        self.map.catalog().configured_shot(
            &gun,
            state.ammo?,
            self.survivor.map_or(8, |s| s.strength),
        )
    }

    fn plan_gun_mod(&self, id: u64, remove: bool) -> Result<Change, Outcome> {
        use GunModError::*;
        let err = Outcome::GunModBlocked;
        if !self.gun_mods_enabled() || self.hp == 0 {
            return Err(Outcome::Blocked);
        }
        let weapon = self.weapon_instance().ok_or(Outcome::NoGun)?;
        let it = self.instance(weapon).ok_or(Outcome::NoGun)?;
        let catalog = self.map.catalog();
        let gun = catalog.gun_stats(it.kind).ok_or(Outcome::NoGun)?;
        let kind = if remove {
            self.gun_mods(weapon)
                .find(|&(key, _)| key == id)
                .map(|(_, k)| k)
        } else {
            self.instance(id)
                .filter(|it| {
                    it.position.is_none()
                        && !it.equipped
                        && !self.holds_items(id)
                        && !self.items.portions.contains_key(&id)
                })
                .map(|it| it.kind)
        }
        .ok_or(err(Missing))?;
        let part = catalog.gun_mod_stats(kind).ok_or(err(Missing))?;
        let mut parts: Vec<_> = self
            .gun_mods(weapon)
            .filter(|&(key, _)| key != id)
            .map(|(_, k)| k)
            .collect();
        let mut destination = None;
        if remove {
            if part.permanent {
                return Err(err(Permanent));
            }
            // Keep every dependent optic in the player's possession. Ask for
            // its removal first instead of silently detaching several IDs.
            self.assembled(it.kind, &parts)
                .map_err(|_| err(MountInUse))?;
            let def = self.item_definition(kind).expect("gunmod");
            let weight = it.position.map_or(0, |_| def.weight_for(1));
            destination = self.return_location(weight, def.volume_for(1))?;
        } else {
            parts.push(kind);
            catalog
                .gun_with_parts_aux(
                    it.kind,
                    &parts,
                    self.gun_mod_rules(),
                    &[kind],
                    self.auxiliary_guns_enabled(),
                    self.gun_slings_enabled(),
                )
                .map_err(err)?;
            if part.skills.iter().any(|(name, &level)| {
                self.skill(if name == "weapon" { &gun.skill } else { name }) < level
            }) {
                return Err(err(SkillRequired));
            }
        }
        if part.conversion() && self.items.ammo.has_payload(weapon) {
            return Err(err(UnloadFirst));
        }
        if self.hands_restricted() {
            let def = self.item_definition(it.kind).expect("gun");
            let base = (def.weight_for(1), def.volume_for(1));
            let weight = self.fitted_dimensions(weapon, it.kind, base, &parts).0;
            if self.needs_two_hands(it, weight) {
                return Err(Outcome::HandsBusy);
            }
        }
        Ok(Change {
            weapon,
            kind,
            moves: if remove { 0 } else { part.install_moves },
            destination,
        })
    }

    /// The menu and action share the same checks. No charge, time or random
    /// draw is spent if a different item occupies that location.
    pub fn gun_mod_cost(&self, id: u64, remove: bool) -> Result<u32, Outcome> {
        Ok(self.plan_gun_mod(id, remove)?.moves)
    }

    pub(super) fn install_mod(&mut self, weapon: u64, id: u64) {
        // A paused wipe of a loose mod has no target once the mod is on a gun.
        if let Some(workshop) = &mut self.items.workshop {
            workshop.interrupt_maintenance(id);
        }
        let batch = *self.items.isolate(id);
        self.items.remove_batch(id);
        self.items
            .quantities
            .get_mut(&batch.kind)
            .expect("carried part")
            .carried -= 1;
        self.items
            .ammo
            .mods
            .entry(weapon)
            .or_default()
            .push(Installed { id, batch });
    }

    pub(in crate::world) fn change_gun_mod(
        &mut self,
        id: u64,
        remove: bool,
        kit: Option<GunModKit>,
    ) -> Result<(Outcome, u32), Outcome> {
        let Change {
            weapon,
            kind,
            moves,
            destination,
        } = self.plan_gun_mod(id, remove)?;
        let outcome = if remove {
            let parts = self.items.ammo.mods.get_mut(&weapon).expect("fitted parts");
            let mut part =
                parts.remove(parts.iter().position(|p| p.id == id).expect("fitted part"));
            if parts.is_empty() {
                self.items.ammo.mods.remove(&weapon);
            }
            part.batch.position = destination;
            self.items.insert_batch(id, part.batch);
            if destination.is_none() {
                self.items
                    .quantities
                    .get_mut(&kind)
                    .expect("fitted part")
                    .carried += 1;
            }
            if self.items.ammo.modes.get(&weapon).is_some_and(|mode| {
                !self
                    .fitted_gun_stats(weapon)
                    .is_some_and(|gun| gun.modes.contains_key(mode))
            }) {
                self.items.ammo.modes.remove(&weapon);
            }
            Outcome::GunModRemoved(kind)
        } else {
            let odds = self.installation_odds(weapon, kind, kit)?;
            if let Some(failure) = self.attempt_installation(weapon, odds) {
                Outcome::GunModFailed(failure)
            } else {
                self.install_mod(weapon, id);
                Outcome::GunModInstalled(kind)
            }
        };
        if self
            .preferred_ammo(weapon)
            .is_some_and(|source| !self.preference_fits(weapon, source))
        {
            self.items.ammo.preferred.remove(&weapon);
        }
        Ok((outcome, moves))
    }
}
