//! Resolve the condition once, after loot placement succeeds. The same
//! decision controls the body, the fire and any secondary pressure wave.
use crate::{
    catalog::DeathBurst, random::Random, world::ranged::BlastQueue, ExplosionStats, Monster, World,
};

pub(super) enum Burst {
    None,
    /// Gasoline that failed to catch. It changes nothing on the map.
    Fizzle,
    Pressure(ExplosionStats, Random),
    Spark,
    Fireball,
    Conflagration,
}

impl Burst {
    pub(super) fn consumes_body(&self) -> bool {
        matches!(self, Self::Fireball)
    }
}

impl World<'_> {
    pub(super) fn death_burst(&self, actor: &Monster<'_>) -> Burst {
        let Some(burst) = actor
            .definition
            .filter(|_| self.death_blasts_enabled())
            .and_then(|def| def.death_burst())
        else {
            return Burst::None;
        };
        let mut rolls = self.lifecycle_rolls(actor.spawn_index, self.elapsed_moves, b"burst");
        let lit = actor.burning_until() != 0 && actor.burning_until() >= self.elapsed_moves;
        match burst {
            DeathBurst::Pressure(stats) => Burst::Pressure(stats, rolls),
            DeathBurst::Gasoline if lit => Burst::Conflagration,
            DeathBurst::Gasoline if rolls.below(2) == 0 => Burst::Spark,
            DeathBurst::Gasoline => Burst::Fizzle,
            DeathBurst::Fireball if lit && rolls.below(2) == 0 => Burst::Fireball,
            _ => Burst::None,
        }
    }

    /// BN keeps the aim of a searchlight in up to three processors. They
    /// are not loot, so its death removes every processor on its square.
    pub(super) fn discard_processors(&mut self, actor: &Monster<'_>) {
        let beam = actor
            .definition
            .is_some_and(|def| def.life.death_functions.contains("FOCUSEDBEAM"));
        if !beam || !self.death_blasts_enabled() {
            return;
        }
        let found: Vec<_> = self
            .instances()
            .filter(|it| it.position == Some(actor.position))
            .filter(|it| self.item_id(it.kind) == "processor")
            .map(|it| it.id)
            .collect();
        for id in found {
            self.dismiss_item(id);
        }
    }

    pub(super) fn release_burst(
        &mut self,
        actor: &Monster<'_>,
        burst: Burst,
        blasts: &mut BlastQueue,
    ) {
        self.witness_flames(actor, &burst);
        // Nine overlapping bursts of 18 left 83 levels in the native capture
        // of the conflagration. The others are a single burst.
        let (amount, noise) = match burst {
            Burst::None | Burst::Fizzle => return,
            Burst::Pressure(stats, rolls) => {
                blasts.push(actor.kind.id(), actor.position, stats, rolls);
                return;
            }
            Burst::Spark => (1, 0),
            Burst::Fireball => (15, 140),
            Burst::Conflagration => (83, 110),
        };
        if noise > 0 {
            self.monster_noise(actor.kind, actor.position, noise, self.elapsed_moves);
        }
        self.spread_fire(actor, amount);
    }
}
