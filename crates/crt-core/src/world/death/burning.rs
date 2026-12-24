//! Fire on an actor travels with it. The field at its feet can extend
//! the clock, but stepping off that field does not put the fire out.
//!
//! BN removes the effect on the turn after its duration reaches zero. A
//! fire of D seconds therefore burns once when it starts and then on each
//! of the next D + 1 seconds.
use super::KillCredit;
use crate::{DamageType, Monster, MonsterDefinition, World, MOVES_PER_TURN};
use anyhow::{ensure, Result};

const SECOND: u64 = MOVES_PER_TURN as u64;
pub(in crate::world) const MAX_FIRE: u64 = 50;

/// Moves until the last burn tick of a fire with this many seconds left.
pub(in crate::world) fn burn_moves(seconds: u64) -> u64 {
    (seconds.min(MAX_FIRE) + 1) * SECOND
}

impl Monster<'_> {
    /// World move of the last burn tick, or zero when extinguished.
    pub fn burning_until(&self) -> u64 {
        self.timers.burning_until
    }
}

impl World<'_> {
    /// Set an actor on fire or feed the fire it already carries. Return
    /// the damage dealt at once by a new fire.
    pub(in crate::world) fn ignite_monster(&mut self, index: usize, seconds: u16) -> u16 {
        let now = self.elapsed_moves;
        let actor = &self.zombies[index];
        let until = actor.burning_until();
        let (left, scorch) = if until > now {
            ((until - now) / SECOND - 1, None)
        } else {
            (0, Some(self.burning_damage(actor, b"ignite")))
        };
        // Armor that stops the first tick does not end the fire yet. The next
        // tick rolls again, and only then does a stopped flame go out.
        let clock = burn_moves(left + u64::from(seconds));
        self.zombies[index].timers.burning_until = now.saturating_add(clock);
        scorch.unwrap_or(0) as u16
    }

    pub(in crate::world) fn validate_burning(&self, actor: &Monster<'_>, now: u64) -> Result<()> {
        self.validate_burning_with(actor, now, true)
    }

    pub(in crate::world) fn validate_burning_caught(
        &self,
        actor: &Monster<'_>,
        now: u64,
    ) -> Result<()> {
        self.validate_burning_with(actor, now, false)
    }

    fn validate_burning_with(&self, actor: &Monster<'_>, now: u64, allow_hit: bool) -> Result<()> {
        let until = actor.burning_until();
        if until == 0 {
            return Ok(());
        }
        let original = actor
            .native
            .as_ref()
            .and_then(|m| m.burning)
            .map(|n| burn_moves(u64::from(n)));
        let from_field = self.death_blasts_enabled()
            && self.hazard_fields_enabled()
            && now >= SECOND
            && until <= now.saturating_add(burn_moves(MAX_FIRE));
        // A blow or a round that sets a creature alight rounds the end to a
        // whole second.
        let from_hit = allow_hit
            && self.in_wave(crate::world::gates::COMBAT_BURNING_AMMO)
            && self.combat_enabled()
            && self.lifecycle.is_some()
            && until <= now.saturating_add(burn_moves(MAX_FIRE));
        // A stay in a carrier moves the imported end by whole seconds.
        let carried = actor.timers.held > 0
            && original.is_some_and(|end| until >= end)
            && until <= now.saturating_add(burn_moves(MAX_FIRE));
        ensure!(
            until % SECOND == 0
                && (Some(until) == original || from_field || carried || from_hit)
                && self
                    .monster_definition(actor.kind)
                    .is_some_and(MonsterDefinition::flammable),
            "invalid monster fire clock"
        );
        Ok(())
    }

    fn burning_damage(&self, actor: &Monster<'_>, event: &[u8]) -> u32 {
        let Some(profile) = self.monster_defenses(actor) else {
            return 0;
        };
        let base = if profile.materials.contains("veggy") {
            10
        } else if profile.materials.contains("flesh") || profile.materials.contains("iflesh") {
            5
        } else {
            return 0;
        };
        let mut rng = self.lifecycle_rolls(actor.spawn_index, self.elapsed_moves, event);
        let amount = base + rng.below(base + 1);
        (amount as u32).saturating_sub(profile.resistance(DamageType::Heat))
    }

    /// Deliver the final tick while the victim is still burning. Extinguish
    /// survivors afterwards, including anyone whose armor stopped the heat.
    pub(in crate::world) fn advance_burning(&mut self) {
        let now = self.elapsed_moves;
        let mut blasts = Default::default();
        for slot in self.affected_monsters(|m| m.burning_until() != 0) {
            let Some(i) = self.monster_index(slot) else {
                continue;
            };
            let actor = &self.zombies[i];
            let until = actor.burning_until();
            let damage = if until < now {
                0
            } else {
                self.burning_damage(actor, b"burn")
            };
            if damage > 0
                && self.hit_in(i, damage, KillCredit::Other, &mut blasts) == crate::Outcome::Killed
            {
                continue;
            }
            if damage == 0 || until <= now {
                self.zombies[i].timers.burning_until = 0;
            }
        }
        blasts.resolve(self);
    }
}
