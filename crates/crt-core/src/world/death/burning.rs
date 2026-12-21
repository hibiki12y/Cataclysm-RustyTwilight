//! Fire on an actor travels with it. The field at its feet can extend
//! the clock, but stepping off that field does not put the fire out.
use super::KillCredit;
use crate::{DamageType, Monster, MonsterDefinition, World, MOVES_PER_TURN};
use anyhow::{ensure, Result};

const SECOND: u64 = MOVES_PER_TURN as u64;
const MAX_FIRE: u64 = 50 * SECOND;

impl Monster<'_> {
    /// World move of the last burn tick, or zero when extinguished.
    pub fn burning_until(&self) -> u64 {
        self.timers.burning_until
    }
}

impl World<'_> {
    pub(in crate::world) fn ignite_monster(&mut self, index: usize, seconds: u16) {
        let until = &mut self.zombies[index].timers.burning_until;
        let remaining = until.saturating_sub(self.elapsed_moves);
        let duration = (remaining + u64::from(seconds) * SECOND).min(MAX_FIRE);
        *until = self.elapsed_moves.saturating_add(duration);
    }

    pub(in crate::world) fn validate_burning(&self, actor: &Monster<'_>, now: u64) -> Result<()> {
        let until = actor.burning_until();
        if until == 0 {
            return Ok(());
        }
        let original = actor
            .native
            .as_ref()
            .and_then(|m| m.burning)
            .map(|n| u64::from(n) * SECOND);
        let from_field = self.death_blasts_enabled()
            && self.hazard_fields_enabled()
            && now >= SECOND
            && until <= now.saturating_add(MAX_FIRE);
        ensure!(
            until % SECOND == 0
                && (Some(until) == original || from_field)
                && self
                    .monster_definition(actor.kind)
                    .is_some_and(MonsterDefinition::flammable),
            "invalid monster fire clock"
        );
        Ok(())
    }

    fn burning_damage(&self, actor: &Monster<'_>) -> u32 {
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
        let mut rng = self.lifecycle_rolls(actor.spawn_index, self.elapsed_moves, b"burn");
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
                self.burning_damage(actor)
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
