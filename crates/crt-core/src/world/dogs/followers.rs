//! A BN dog whistle changes aggression. The separate wait effect, a
//! tether or species flags can stop movement even while the dog is tame.
use super::{Monster, World, MOVES_PER_TURN};
use crate::overmap::Vertical;
use anyhow::{ensure, Result};

impl World<'_> {
    /// Enable the imported companion rules after the original population
    /// has been placed. A previous campaign keeps its stationary animals.
    pub fn enable_native_animal_followers(&mut self) -> Result<()> {
        ensure!(
            self.elapsed_moves == 0
                && self.map.native.is_some()
                && self.advanced_tactics_enabled()
                && self.lifecycle_enabled()
                && self.rescue_dogs
                && !self.animal_followers,
            "animal followers require a new native campaign"
        );
        self.animal_followers = true;
        Ok(())
    }

    pub fn native_animal_followers_enabled(&self) -> bool {
        self.animal_followers
    }

    /// The whistle decides whether to engage threats. It does not issue
    /// a stay command, and a rescued dog needs no separate pet effect.
    pub fn native_animal_following(&self, animal: &Monster<'_>) -> Option<bool> {
        self.animal_follows_at(animal, self.elapsed_moves)
    }

    pub(in crate::world) fn animal_follows_at(
        &self,
        animal: &Monster<'_>,
        now: u64,
    ) -> Option<bool> {
        if !self.animal_followers || animal.summon.is_some() {
            return None;
        }
        let def = animal.definition?;
        let native = animal.native.as_deref();
        let leash = animal.leash_state();
        let leading = self.pet_leashes && leash.leading;
        if !(animal.is_rescue_dog()
            || native.is_some_and(|n| n.mood.friendly && def.flags.contains("ANIMAL"))
            || self.pet_leashes && animal.leash_pet()
            || self.pet_orders && animal.accepts_pet_orders())
        {
            return None;
        }
        Some(
            !leash.tied
                && (leading || !def.flags.contains("PET_WONT_FOLLOW"))
                && !native.is_some_and(|n| {
                    n.stay
                        || n.ai_waiting
                            .is_some_and(|s| now < u64::from(s) * u64::from(MOVES_PER_TURN))
                })
                && !["IMMOBILE", "STATIONARY"]
                    .iter()
                    .any(|flag| def.flags.contains(*flag))
                && animal.stats.speed > 0
                && animal.webbed() == 0
                && animal.disabled_until() <= now,
        )
    }

    /// BN does not move the group through a staircase with the player.
    /// Count only animals already visible on the current floor.
    pub fn native_stair_animals_staying(&self) -> Option<usize> {
        if !self.animal_followers
            || ![Vertical::Up, Vertical::Down]
                .into_iter()
                .any(|d| self.can_travel_native(d))
        {
            return None;
        }
        Some(
            self.monsters()
                .iter()
                .filter(|m| self.native_animal_following(m).is_some() && self.can_see(m.position))
                .count(),
        )
    }
}
