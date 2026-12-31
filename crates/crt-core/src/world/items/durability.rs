//! Per-copy melee weapon damage. A successful wear roll applies one whole
//! increment, while BN calculates its four damage levels in thousandths.

use serde::Serialize;

use super::World;
use crate::{DurabilityStats, Item, WeaponWear};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct WeaponCondition {
    pub damage: u32,
    pub max_damage: u32,
    pub level: u8,
    pub bashing: u16,
}

impl World<'_> {
    pub(in crate::world) fn weapon_durability(&self, kind: Item) -> Option<DurabilityStats> {
        let mut stats = self
            .base_weapon_durability(kind)
            .or_else(|| self.held_part(kind).map(|part| part.1))
            // What is no weapon wears like one only in the hands.
            .or_else(|| {
                self.any_grip(kind)
                    .filter(|_| self.weapon() == Some(kind))
                    .map(|grip| grip.1)
            })?;
        if let Some(limit) = self.wreck_limit(kind) {
            stats.max_damage = limit;
        }
        Some(stats)
    }

    fn base_weapon_durability(&self, kind: Item) -> Option<DurabilityStats> {
        if self.fist_gear {
            if let Some((_, durability)) = self.item_definition(kind)?.fist_weapon {
                return Some(durability);
            }
        }
        if self.advanced_gun_mods_enabled()
            && (self.map.catalog().gun_stats(kind).is_some()
                || self.items.mounted.is_some_and(|m| m.1 == kind))
        {
            return self.item_definition(kind)?.gun_durability;
        }
        if self.weapon_attacks_enabled() {
            return self.map.catalog().profiled_durability(kind);
        }
        #[cfg(feature = "lua")]
        if self.item_id(kind) == "stick_long"
            && self
                .lua_session
                .as_ref()
                .is_some_and(crate::mods::Session::has_callbacks)
        {
            return self.item_definition(kind)?.durability;
        }
        if self.combat_enabled() {
            self.map.catalog().combat_durability(kind)
        } else {
            self.item_definition(kind)?.durability
        }
    }

    /// Earlier saves used raw bashing even on custom weapons with
    /// REDUCED_BASHING. Their action histories rely on the old hit values.
    pub(in crate::world) fn weapon_bashing(&self, kind: Item, level: u8) -> Option<u16> {
        self.weapon_durability(kind)?;
        let def = self.item_definition(kind)?;
        if let Some(attack) = self.preview_weapon_attack(kind) {
            return Some(attack.bash(def, level));
        }
        Some(if self.weapon_wear() == WeaponWear::Legacy {
            def.bashing as u16
        } else {
            def.bashing_at_level(level)
        })
    }

    /// Inspect a weapon in the inventory or on the ground. A weapon can
    /// survive at maximum damage until the next increment destroys it.
    pub fn weapon_condition(&self, id: u64) -> Option<WeaponCondition> {
        let (_, batch) = self.items.batch(id)?;
        let damage = batch.damage;
        let durability = self.weapon_durability(batch.kind);
        let Some(durability) = durability else {
            // A blow has marked a thing that is no weapon.
            let limit = self.any_grip(batch.kind)?.1.max_damage;
            let def = self.item_definition(batch.kind)?;
            let level = crate::catalog::damage_level(damage, limit);
            return (damage > 0 && self.damage_limit(batch.kind) == 0).then(|| WeaponCondition {
                damage,
                max_damage: limit,
                level,
                bashing: def.bashing_at_level(level),
            });
        };
        let max_damage = durability.max_damage;
        let level = crate::catalog::damage_level(damage, max_damage);
        let mut bashing = if let Some(a) = self.instance_weapon_attack(id) {
            a.bash(self.item_definition(batch.kind)?, level)
        } else {
            self.weapon_bashing(batch.kind, level)?
        };
        if self.in_wave(crate::world::gates::ITEMS_IMPORT_STATE) {
            if let Some(bash) = self
                .item_state(id)
                .and_then(|s| s.bonuses.as_ref())
                .and_then(|b| b.melee_damage.get("bash").copied())
            {
                bashing = (i32::from(bashing) + bash).clamp(0, i32::from(u16::MAX)) as u16;
            }
        }
        Some(WeaponCondition {
            damage,
            max_damage,
            level,
            bashing,
        })
    }

    /// Apply a confirmed melee wear event without consuming another turn.
    /// Return true on destruction, false on damage, or None for an invalid target.
    pub fn damage_weapon(&mut self, id: u64) -> Option<bool> {
        self.wear_weapon(id, true)
    }

    /// One damage step. `spill` is for melee wear: BN destroys the contents of
    /// a gun that a failed gunmod installation breaks.
    pub(super) fn wear_weapon(&mut self, id: u64, spill: bool) -> Option<bool> {
        let item = self.instance(id)?;
        let def = self.item_definition(item.kind)?;
        if self.hp == 0 || item.position.is_some() || def.flags.contains("UNBREAKABLE_MELEE") {
            return None;
        }
        let limit = self.weapon_durability(item.kind)?.max_damage;
        if self.absorb_reinforcement(id, 1) == 0 {
            #[cfg(feature = "lua")]
            self.lua_reinforcement_lost(id, item.kind);
            return Some(false);
        }
        if self.spend_worn_charge(id, item.kind) {
            return Some(false);
        }
        let step = self.wear_step(item.kind);
        let offset = self.wear_offset(id);
        let weapon = self.items.isolate(id);
        // With thousandths beyond the increment, BN breaks the item as soon
        // as the exact value would pass the limit.
        let room = if offset == 0 {
            weapon.damage < limit
        } else {
            i64::from(weapon.damage) * 1000 + offset + i64::from(step) * 1000
                <= i64::from(limit) * 1000
        };
        if room {
            let before = weapon.damage;
            self.set_wear_units(id, before.saturating_add(step).min(limit));
            #[cfg(feature = "lua")]
            {
                let n = self.items.isolate(id).damage;
                self.lua_durability(id, item.kind, before, n);
            }
            return Some(false);
        }
        // If every adjacent square is blocked, leave the occupied carrier
        // at maximum damage until there is room to escape.
        if let Some((uid, _)) = self.caged_cat(id) {
            self.spill_caged_cat(uid)?;
        } else if !self.release_before_breaking(id) {
            return Some(false);
        }
        #[cfg(feature = "lua")]
        self.lua_weapon_destroyed(id, item.kind, limit);
        if self.items.weapon == Some(id) {
            self.items.equip_weapon(None);
        }
        self.eject_tool_cell(id);
        if spill {
            self.spill_broken_weapon(id);
            self.put_away_drink(id);
        }
        // Contents spill on breakage. CRT does not retain loose liquid on
        // the map, so the contained stack leaves play with its vessel.
        self.spill_at_item(id);
        self.items.consume_one(id);
        Some(true)
    }

    /// Destroy a shattering wielded weapon, spilling its contents, ejecting
    /// any cell, and consuming one copy from the stack.
    pub(in crate::world) fn shatter_weapon_item(&mut self, id: u64) {
        if self.items.weapon == Some(id) {
            self.items.equip_weapon(None);
        }
        self.eject_tool_cell(id);
        self.spill_broken_weapon(id);
        self.put_away_drink(id);
        self.spill_at_item(id);
        self.items.consume_one(id);
    }
}
