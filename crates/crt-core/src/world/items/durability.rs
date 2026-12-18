//! Per-copy melee weapon damage. A successful wear roll applies one whole
//! increment, while BN calculates its four damage levels in thousandths.

use serde::Serialize;

use super::World;
use crate::{ItemDefinition, WeaponWear};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct WeaponCondition {
    pub damage: u32,
    pub max_damage: u32,
    pub level: u8,
    pub bashing: u16,
}

impl World<'_> {
    /// Earlier saves used raw bashing even on custom weapons with
    /// REDUCED_BASHING. Their action histories rely on the old hit values.
    pub(in crate::world) fn weapon_bashing(&self, def: &ItemDefinition, level: u8) -> Option<u16> {
        def.durability?;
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
        let def = self.item_definition(batch.kind)?;
        let max_damage = def.durability?.max_damage;
        let damage = batch.damage;
        let level = if damage == 0 {
            0
        } else {
            // item::damage_level(4) subtracts one internal point from each
            // scaled value before dividing, which matters for short lifetimes.
            let scaled = |n| u64::from(n) * 1000 - 1;
            (3 * scaled(damage) / scaled(max_damage) + 1) as u8
        };
        Some(WeaponCondition {
            damage,
            max_damage,
            level,
            bashing: self.weapon_bashing(def, level)?,
        })
    }

    /// Apply a confirmed melee wear event without consuming another turn.
    /// Return true on destruction, false on damage, or None for an invalid target.
    pub fn damage_weapon(&mut self, id: u64) -> Option<bool> {
        let item = self.instance(id)?;
        let def = self.item_definition(item.kind)?;
        if self.hp == 0 || item.position.is_some() || def.flags.contains("UNBREAKABLE_MELEE") {
            return None;
        }
        let limit = def.durability?.max_damage;
        let weapon = self.items.isolate(id);
        if weapon.damage < limit {
            weapon.damage += 1;
            return Some(false);
        }
        if self.items.weapon == Some(id) {
            self.items.weapon = None;
        }
        // Contents spill on breakage. CRT does not retain loose liquid on
        // the map, so the contained stack leaves play with its vessel.
        self.items.consume_one(id);
        Some(true)
    }
}
