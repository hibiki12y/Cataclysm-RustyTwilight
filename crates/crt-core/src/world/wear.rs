//! Mechanical wear uses its own random stream, independent of enemy rolls.

use serde::{Deserialize, Serialize};

use super::{gates, Item, World};

/// Ordinary survival uses BN's wear odds. Always is useful for short scenarios,
/// and Off disables wear while keeping the current melee damage rules.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum WeaponWear {
    #[default]
    Normal,
    Always,
    Off,
    /// Only for replaying and continuing saves from before v0.13.3.
    Legacy,
}

/// Keep the physical number even after a broken weapon has left the inventory.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct WeaponWearEvent {
    pub id: u64,
    pub kind: Item,
    pub destroyed: bool,
}

impl World<'_> {
    pub fn set_weapon_wear(&mut self, mode: WeaponWear) {
        self.weapon_wear = mode;
    }

    pub fn weapon_wear(&self) -> WeaponWear {
        self.weapon_wear
    }

    pub fn last_weapon_wear(&self) -> Option<WeaponWearEvent> {
        self.last_weapon_wear
    }

    /// One in N successful strikes damages the weapon. BN truncates the
    /// floating-point result before applying the durable weapon multiplier.
    /// Generated weapons have no crafted components and use their own materials.
    pub fn wear_chance(&self, kind: Item) -> Option<u32> {
        self.melee_wear_chance(kind, self.weapon_durability(kind)?.chip_resistance)
    }

    /// Striking with a weapon and parrying with strapped armor use the same odds.
    pub(super) fn melee_wear_chance(&self, kind: Item, chip: u32) -> Option<u32> {
        // BN uses the current strength and dexterity, effects included.
        let player = if self.in_wave(gates::ITEMS_GUN_UPKEEP_WEAPONS) {
            self.spell_survivor()?
        } else {
            self.survivor()?
        };
        let def = self.item_definition(kind)?;
        if def.flags.contains("UNBREAKABLE_MELEE") {
            return None;
        }
        match self.weapon_wear {
            WeaponWear::Off | WeaponWear::Legacy => return None,
            WeaponWear::Always => return Some(1),
            WeaponWear::Normal => {}
        }
        let stat = f32::from(player.dexterity) / 2.0
            + f32::from(player.melee)
            + 64.0 / f32::from(player.strength.max(4));
        let mut material = chip as f32;
        if def.flags.contains("FRAGILE_MELEE") {
            material /= 6.0;
        }
        let mut chance = (stat * material) as u32;
        if def.flags.contains("DURABLE_MELEE") {
            chance = chance.saturating_mul(4);
        }
        // In BN both a nonpositive denominator and one_in(1) guarantee wear.
        Some(chance.max(1))
    }

    /// The wear of the weapon and the answer of the struck monster.
    pub(super) fn after_blow(&mut self, reach: bool, wear: bool, hit: bool) {
        let touched = self.combat_enabled() && self.last_target.is_some();
        let worn_first = self.in_wave(gates::ITEMS_GUN_UPKEEP_WEAPONS);
        if touched && !worn_first {
            self.contact_retaliation(reach);
        }
        if wear {
            self.brittle_weapon_effects(hit);
            self.wear_after_strike();
        }
        if touched && worn_first {
            self.contact_retaliation(reach);
        }
    }

    /// BN skips this against hallucinations (a strike or a parry) and when a
    /// technique already killed the target. CRT has neither case yet.
    pub(super) fn wear_after_strike(&mut self) {
        let Some(id) = self.weapon_instance() else {
            return;
        };
        let kind = self.weapon().expect("wielded weapon");
        let Some(chance) = self.instance_wear_chance(id) else {
            return;
        };
        if chance > 1 && self.wear_rolls.below(u64::from(chance)) != 0 {
            return;
        }
        if let Some(destroyed) = self.break_weapon(id) {
            self.last_weapon_wear = Some(WeaponWearEvent {
                id,
                kind,
                destroyed,
            });
        }
    }
}
