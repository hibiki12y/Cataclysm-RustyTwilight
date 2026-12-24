//! Console-triggered turret removal (`src/computer_session.cpp`:
//! `remove_submap_turrets` and `action_unlock_labpass`). A dismissed turret
//! disappears without leaving a corpse, loot or kill count.

use anyhow::{ensure, Context, Result};

use super::World;
use crate::{overmap::Overmap, Monster, MonsterAttitude};

/// True when the monster definition carries BN's `CONSOLE_DESPAWN` flag.
pub(in crate::world) fn despawnable_by_console(monster: &Monster<'_>) -> bool {
    monster
        .definition
        .is_some_and(|def| def.flags.contains("CONSOLE_DESPAWN"))
}

impl World<'_> {
    /// Remove hostile `CONSOLE_DESPAWN` monsters in the survivor's overmap
    /// sector, recording their spawn slots in `site.retired` so reloads keep
    /// them gone without corpses, loot or kill counts.
    pub(super) fn remove_submap_turrets(&mut self) -> usize {
        let sector = Overmap::sector_of(self.player);
        let player = self.player;
        let mut retired = Vec::new();
        self.zombies.retain(|m| {
            if Overmap::sector_of(m.position) == sector
                && despawnable_by_console(m)
                && m.attitude(player) == MonsterAttitude::Attack
            {
                retired.push(m.spawn_index);
                false
            } else {
                true
            }
        });
        let removed = retired.len();
        if removed > 0 {
            self.retire_turrets(retired);
        }
        removed
    }

    /// Consume one carried `labpass` override printout. Fails without altering
    /// inventory or world state if none is available.
    pub(super) fn consume_labpass(&mut self) -> Result<()> {
        let card = self
            .map
            .catalog()
            .item_kind("labpass")
            .context("missing labpass item type")?;
        ensure!(self.count(card) > 0, "override code required");
        ensure!(self.consume(card), "no unequipped labpass");
        Ok(())
    }
}
