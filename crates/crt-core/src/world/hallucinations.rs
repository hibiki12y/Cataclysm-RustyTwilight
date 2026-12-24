//! Hallucination monsters spawned by `hallu` (BN `game::spawn_hallucination`
//! and `eff_fun_hallu` in `src/player_hardcoded_effects.cpp`).
//!
//! Hallucinations disappear on death without leaving a corpse, loot, death
//! burst or kill credit. They are persisted with their birth record only under
//! `gates::COMBAT_HALLUCINATIONS`.

use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};

use super::{gates, Monster, World};
use crate::{random::Random, Point};

/// Birth record of a hallucination monster, omitted from snapshots when absent.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::world) struct Hallucination {
    /// Monster id of the phantasm.
    pub kind: String,
    /// Elapsed world moves when the phantasm appeared.
    pub born_at: u64,
}

/// Exact BN `eff_fun_hallu` spawn rule: spawns with 1/50 probability per turn
/// during the peak window `0.3 * total < remaining < 0.8 * total`.
#[allow(dead_code)]
pub(in crate::world) fn hallu_spawn_due(remaining_s: u64, total_s: u64, rng: &mut Random) -> bool {
    if total_s == 0 {
        return false;
    }
    let comedown = total_s.saturating_mul(3) / 10;
    let peak = total_s.saturating_mul(8) / 10;
    remaining_s > comedown && remaining_s < peak && rng.below(50) == 0
}

impl Monster<'_> {
    /// Whether this creature is a hallucination (BN `monster::is_hallucination`).
    pub fn is_hallucination(&self) -> bool {
        self.hallucination.is_some()
    }
}

impl<'a> World<'a> {
    /// Next free monster slot strictly greater than every existing slot.
    fn next_hallucination_slot(&self) -> usize {
        self.zombies
            .iter()
            .map(|m| m.spawn_index)
            .max()
            .map_or(0, |s| s + 1)
    }

    /// Spawn a hallucination monster at `at` (no loot, no corpse, no kill
    /// credit). Returns the index in `self.zombies`.
    pub fn spawn_hallucination(&mut self, kind: &str, at: Point) -> Result<usize> {
        ensure!(
            self.in_wave(gates::COMBAT_HALLUCINATIONS),
            "hallucinations require a newer rule wave"
        );
        ensure!(
            self.map.at(at).is_some() && at != self.player,
            "invalid hallucination position"
        );
        ensure!(
            !self.zombies.iter().any(|m| m.position == at),
            "hallucination position is occupied"
        );
        let def = self
            .map
            .catalog()
            .monster_definition(kind)
            .with_context(|| format!("unknown hallucination monster {kind}"))?;
        let slot = self.next_hallucination_slot();
        let mut actor = Monster::from_definition(slot, at, def);
        actor.hallucination = Some(Hallucination {
            kind: def.id.clone(),
            born_at: self.elapsed_moves,
        });
        let index = self.zombies.len();
        self.zombies.push(actor);
        Ok(index)
    }

    /// Reconstruct a saved hallucination monster during snapshot restore.
    pub(super) fn restore_hallucination(
        &self,
        hallu: &Hallucination,
        position: Point,
        slot: usize,
        paused_at: u64,
    ) -> Result<Monster<'a>> {
        ensure!(
            self.in_wave(gates::COMBAT_HALLUCINATIONS),
            "hallucinations require a newer rule wave"
        );
        ensure!(hallu.born_at <= paused_at, "invalid hallucination birth");
        let def = self
            .map
            .catalog()
            .monster_definition(&hallu.kind)
            .with_context(|| format!("unknown hallucination monster {}", hallu.kind))?;
        let mut actor = Monster::from_definition(slot, position, def);
        actor.hallucination = Some(hallu.clone());
        Ok(actor)
    }

    /// Whether a hallucination stands at `p`.
    pub fn is_hallucination_at(&self, p: Point) -> bool {
        self.zombies
            .iter()
            .any(|m| m.position == p && m.is_hallucination())
    }

    /// Remove a hallucination immediately without corpse, loot or kill credit.
    pub fn vanish_hallucination(&mut self, index: usize) -> bool {
        if self
            .zombies
            .get(index)
            .is_some_and(Monster::is_hallucination)
        {
            self.zombies.remove(index);
            return true;
        }
        false
    }

    /// Tick BN `eff_fun_hallu` spawning for the current second.
    #[allow(dead_code)]
    pub(in crate::world) fn tick_hallucinations(
        &mut self,
        remaining_s: u64,
        total_s: u64,
        kind: &str,
        rng: &mut Random,
    ) {
        if !self.in_wave(gates::COMBAT_HALLUCINATIONS)
            || !hallu_spawn_due(remaining_s, total_s, rng)
        {
            return;
        }
        let dx = rng.below(21) as i32 - 10;
        let dy = rng.below(21) as i32 - 10;
        let (Ok(x), Ok(y)) = (
            u16::try_from(i32::from(self.player.x) + dx),
            u16::try_from(i32::from(self.player.y) + dy),
        ) else {
            return;
        };
        let _ = self.spawn_hallucination(kind, Point { x, y });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Exact BN `eff_fun_hallu` window: only spawns when `0.3 * total < remaining < 0.8 * total`.
    #[test]
    fn hallu_spawn_window_matches_bn() {
        let total = 21_600;
        let mut rng = Random(42);
        let hits = |rem: u64, rng: &mut Random| {
            (0..200)
                .filter(|_| hallu_spawn_due(rem, total, rng))
                .count()
        };
        assert_eq!(hits(total * 9 / 10, &mut rng), 0);
        assert_eq!(hits(total * 8 / 10, &mut rng), 0);
        assert_eq!(hits(total * 3 / 10, &mut rng), 0);
        assert!(hits(total / 2, &mut rng) > 0);
    }
}
