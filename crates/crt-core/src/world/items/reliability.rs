//! The loaded gun owns its fouling and chamber, even while dropped or stowed.
//! BN checks the gun before consuming each round in a burst.
use super::World;
use crate::{random::Random, AmmoStats, GunReliability, Item};
use anyhow::{ensure, Result};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GunCondition {
    pub dirt: u16,
    pub blackpowder: bool,
    pub unlubricated: bool,
    pub spent: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GunFailure {
    Fouled,
    Underwater,
    Mechanical,
    Recycled,
    SpentChamber,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GunEvent {
    pub weapon: u64,
    pub fired: u16,
    pub cycled: bool,
    pub damage: u8,
    /// One step of `damage` took the accurized level and left no damage.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub accuracy_lost: bool,
    pub failure: Option<GunFailure>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attachment: Option<super::GunModDamage>,
}

impl GunCondition {
    /// With `upkeep`, faults are apart from the amount of dirt, and a fitted
    /// part or a save can give a gun a fault that its type never gets.
    pub(in crate::world) fn validate(self, gun: GunReliability, upkeep: bool) -> Result<()> {
        ensure!(
            self != Self::default()
                && self.dirt <= 10_000
                && (upkeep || !self.blackpowder || self.dirt != 0)
                && (upkeep || !self.spent || gun.chamber_spent),
            "invalid gun condition"
        );
        Ok(())
    }

    /// A spent casing allows the shot that lodged it. The next trigger
    /// clears it for 50 moves, while an ongoing burst stops right here.
    pub(super) fn check(
        &mut self,
        gun: GunReliability,
        ammo: &AmmoStats,
        submerged: bool,
        rolls: &mut Random,
        event: &mut GunEvent,
    ) -> Result<(), GunFailure> {
        use GunFailure::*;
        if self.spent {
            if event.fired > 0 {
                return Err(SpentChamber);
            }
            self.spent = false;
            event.cycled = true;
        }
        if !gun.never_jams && rolls.below(1_000_000_000_000) < u64::from(self.dirt).pow(3) {
            return Err(Fouled);
        }
        if submerged && !gun.waterproof && rolls.below(u64::from(gun.durability.max(1))) == 0 {
            return Err(Underwater);
        }
        let interval = 6_u64
            .checked_shl(u32::from(gun.durability))
            .filter(|&n| n > 0)
            .unwrap_or(u64::MAX);
        if !gun.never_jams && rolls.below(interval) == 0 {
            return Err(Mechanical);
        }
        if (ammo.effects.recycled || gun.effects.recycled) && rolls.below(256) == 0 {
            return Err(Recycled);
        }

        Ok(())
    }

    pub(super) fn after_shot(
        &mut self,
        gun: GunReliability,
        ammo: &AmmoStats,
        rolls: &mut Random,
    ) -> u8 {
        let mut damage = u8::from(self.unlubricated && rolls.below(10_000) < u64::from(self.dirt));
        let fouls = !(ammo.effects.non_fouling || gun.effects.non_fouling || gun.non_fouling);
        let black = ammo.effects.blackpowder || gun.effects.blackpowder;
        if !gun.primitive && (fouls || self.unlubricated) {
            if gun.chamber_spent
                && (black || self.unlubricated)
                && (ammo.recoil() < gun.min_cycle_recoil
                    || (self.unlubricated && rolls.below(16) == 0))
            {
                self.spent = true;
            }
            if fouls {
                if black {
                    let extra = 200_u16.saturating_sub(gun.blackpowder_tolerance.saturating_mul(2));
                    self.dirt = (self.dirt + extra + 1).min(10_000);
                    self.blackpowder = true;
                } else if self.dirt < 7150 {
                    self.dirt += 1;
                }
            }
        }
        if self.dirt > 5000 && rolls.below(5_555_555_555_555) < u64::from(self.dirt).pow(3) {
            damage += 1;
        }
        damage
    }
}

impl World<'_> {
    pub fn prepare_gun_reliability(&mut self) -> Result<()> {
        ensure!(
            self.elapsed_moves == 0 && self.burst_fire && !self.gun_reliability,
            "gun reliability requires a new campaign with burst fire"
        );
        self.gun_reliability = true;
        Ok(())
    }

    pub fn gun_reliability_enabled(&self) -> bool {
        self.gun_reliability && self.burst_fire_enabled()
    }

    pub fn gun_condition(&self, id: u64) -> Option<GunCondition> {
        if !self.gun_reliability_enabled() {
            return None;
        }
        let kind = self
            .items
            .batch(id)
            .map(|(_, b)| b.kind)
            .or_else(|| self.items.cargo.get(&id).map(|b| b.kind))?;
        if !self.items.mounted.is_some_and(|m| m.0 == id) {
            self.map.catalog().gun_stats(kind)?;
        }
        Some(
            self.items
                .ammo
                .condition
                .get(&id)
                .copied()
                .unwrap_or_default(),
        )
    }

    /// A blackpowder round replaces the dirt fault, and an amount of dirt
    /// says it by itself.
    fn drop_covered_dirt_fault(&mut self, id: u64, condition: GunCondition, fouled: bool) {
        const DIRT: &str = "fault_gun_dirt";
        let covered = fouled || condition.dirt > 0 && !condition.blackpowder;
        if covered && self.item_state(id).is_some_and(|s| s.faults.contains(DIRT)) {
            self.update_item_state(id, |s| {
                s.faults.remove(DIRT);
            })
            .expect("removing a fault keeps a valid state");
        }
    }

    pub(super) fn set_gun_condition(&mut self, id: u64, condition: GunCondition) {
        if condition == GunCondition::default() {
            self.items.ammo.condition.remove(&id);
        } else {
            self.items.isolate(id);
            self.items.ammo.condition.insert(id, condition);
        }
    }

    pub fn gun_event(&self) -> Option<GunEvent> {
        self.ranged.as_ref()?.gun_event
    }

    pub(super) fn fouled_reload(&self, weapon: u64) -> bool {
        self.gun_condition(weapon)
            .is_some_and(|state| state.dirt > 7800)
    }

    pub(super) fn loosen_debris(&mut self, weapon: u64) {
        if self.fouled_reload(weapon) {
            let rolls = &mut self.ranged.as_mut().expect("enabled").rolls;
            let debris = 790 + rolls.below(2750 - 790 + 1) as u16;
            self.items
                .ammo
                .condition
                .get_mut(&weapon)
                .expect("fouled")
                .dirt -= debris;
        }
    }

    pub(in crate::world) fn check_gun(&mut self, ammo: Item, event: &mut GunEvent) -> bool {
        let id = event.weapon;
        let Some(mut condition) = self.gun_condition(id) else {
            return true;
        };
        let gun = self
            .fitted_gun_stats(id)
            .expect("configured gun")
            .reliability;
        let round = self.map.catalog().turret_ammo(ammo).expect("loaded round");
        // A new trigger can replace the fault a paused job was working on.
        if let Some(workshop) = &mut self.items.workshop {
            workshop.interrupt_maintenance(id);
        }
        let result = condition.check(
            gun,
            round,
            self.oxygen().is_some(),
            &mut self.ranged.as_mut().expect("enabled").rolls,
            event,
        );
        if let Err(reason) = result {
            self.set_gun_condition(id, condition);
            event.failure = Some(reason);
            return false;
        }
        if self.gun_wear_enabled() && !gun.effects.skips_mod_wear && !round.effects.skips_mod_wear {
            self.wear_attachments(round, event);
        }
        let damage = condition.after_shot(
            gun,
            round,
            &mut self.ranged.as_mut().expect("enabled").rolls,
        );
        self.set_gun_condition(id, condition);
        if self.gun_upkeep() {
            let fouled = (round.effects.blackpowder || gun.effects.blackpowder)
                && !(round.effects.non_fouling || gun.effects.non_fouling || gun.non_fouling);
            self.drop_covered_dirt_fault(id, condition, fouled);
        }
        let accurized = self.gun_upkeep() && self.garment_reinforced(id);
        // handle_gun_damage ignores inc_damage's destruction return value.
        // The gun is still held and usable at its maximum damage tier.
        for _ in 0..damage {
            if self
                .weapon_condition(id)
                .is_some_and(|w| w.damage < w.max_damage)
                && self.damage_weapon(id) == Some(false)
            {
                event.damage = event.damage.saturating_add(1);
            }
        }
        event.accuracy_lost |= accurized && !self.garment_reinforced(id);
        true
    }
}
