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

/// Dedicated non-overlapping slot range above `Summons` (`128` slots) and below `Bodies`.
const FIRST: usize = super::lifecycle::SlotRange::Summons.start() + 0x10_0000;
const MAX: usize = 4096;

impl<'a> World<'a> {
    /// Next free hallucination slot in `[FIRST, FIRST + MAX)`.
    fn next_hallucination_slot(&self) -> Result<usize> {
        (FIRST..FIRST + MAX)
            .find(|&slot| !self.zombies.iter().any(|m| m.spawn_index == slot))
            .context("too many hallucinations")
    }

    /// Spawn a hallucination monster at `at` (no loot, no corpse, no kill
    /// credit). Returns the index in `self.zombies`.
    pub fn spawn_hallucination(&mut self, kind: &str, at: Point) -> Result<usize> {
        ensure!(
            self.in_wave(gates::COMBAT_HALLUCINATIONS),
            "hallucinations require a newer rule wave"
        );
        ensure!(
            self.map.at(at).is_some()
                && self.map.standing_cost(at).is_some()
                && at != self.player
                && self.npc_at(at).is_none()
                && self.vehicle_at(at).is_none(),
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
        let slot = self.next_hallucination_slot()?;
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
        ensure!(
            (FIRST..FIRST + MAX).contains(&slot),
            "invalid hallucination slot"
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

    /// Killing a hallucination through `kill_monster` (`remove_slain_monster`)
    /// leaves zero corpse, zero loot, and zero kill count, and a hallucination
    /// spawned after killing the highest-slot initial monster gets a slot in
    /// `[FIRST, FIRST + MAX)` without colliding.
    #[test]
    fn killing_hallucination_via_death_path_leaves_no_trace_or_slot_collision() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
        let data = crate::Catalog::load(&root).unwrap();
        let spec: crate::MapSpec =
            serde_json::from_value(serde_json::json!({"rows": ["....."], "fill_ter": "t_floor"}))
                .unwrap();
        let mut w = World::new(spec.build(&data).unwrap(), Point { x: 0, y: 0 }).unwrap();
        w.set_survivor(crate::Survivor::new(&data)).unwrap();
        w.enable_wave(crate::Wave::CURRENT).unwrap();
        w.enable_settlement(crate::Calendar::default()).unwrap();
        w.enable_injuries().unwrap();
        w.enable_combat().unwrap();

        w.spawn_monster(Point { x: 1, y: 0 }, "mon_zombie").unwrap();
        w.spawn_monster(Point { x: 2, y: 0 }, "mon_zombie").unwrap();
        let highest = w.zombies[1].spawn_index;
        w.kill_monster(1);
        assert_eq!(w.zombies.len(), 1);

        let idx = w
            .spawn_hallucination("mon_zombie", Point { x: 3, y: 0 })
            .unwrap();
        let slot = w.zombies[idx].spawn_index;
        assert!((FIRST..FIRST + MAX).contains(&slot));
        assert_ne!(slot, highest);

        let items_before = w.instances().count();
        let kills_before = w.kills();
        let mut blasts = crate::world::ranged::BlastQueue::default();
        assert_eq!(
            w.hit_in(
                idx,
                u32::from(w.zombies[idx].hp),
                crate::world::death::KillCredit::Survivor,
                &mut blasts
            ),
            crate::Outcome::Killed
        );
        assert_eq!(w.zombies.len(), 1);
        assert_eq!(w.instances().count(), items_before);
        assert_eq!(w.kills(), kills_before);
    }

    /// A hallucination spawned with `spawn_hallucination` uses `[FIRST, FIRST + MAX)`
    /// and rejects slots outside that range on `restore_hallucination`.
    #[test]
    fn restore_hallucination_rejects_physical_slot() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
        let data = crate::Catalog::load(&root).unwrap();
        let spec: crate::MapSpec =
            serde_json::from_value(serde_json::json!({"rows": ["..."], "fill_ter": "t_floor"}))
                .unwrap();
        let mut w = World::new(spec.build(&data).unwrap(), Point { x: 0, y: 0 }).unwrap();
        w.enable_wave(crate::Wave::CURRENT).unwrap();
        let hallu = Hallucination {
            kind: "mon_zombie".to_owned(),
            born_at: 0,
        };
        assert!(w
            .restore_hallucination(&hallu, Point { x: 1, y: 0 }, 0, 0)
            .is_err());
        assert!(w
            .restore_hallucination(&hallu, Point { x: 1, y: 0 }, FIRST, 0)
            .is_ok());
    }
}
