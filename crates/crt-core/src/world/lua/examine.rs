//! Monster examine menu Lua hooks on `World`, strictly gated on
//! `gates::ROBOT_MENU_HOOKS`. Hook errors leave the world state untouched.

use anyhow::{ensure, Context, Result};

use super::super::{gates, World};
use crate::{
    mods::{ExamineEntry, ExamineOutcome},
    MonsterAttitude,
};

impl World<'_> {
    fn monster_ref(&self, slot: usize) -> Result<crate::catalog::mods::MonsterRef> {
        let index = self.monster_index(slot).context("no such monster")?;
        let m = &self.zombies[index];
        let attitude = match m.attitude(self.player) {
            MonsterAttitude::Attack => "hostile",
            MonsterAttitude::Follow => "follow",
            MonsterAttitude::Flee => "flee",
            MonsterAttitude::Ignore => "ignore",
            MonsterAttitude::Friend => "friendly",
        };
        Ok(crate::catalog::mods::MonsterRef {
            id: m.kind.id().to_owned(),
            name: m
                .definition
                .map_or_else(|| m.kind.id().to_owned(), |d| d.name.clone()),
            hp: m.hp,
            max_hp: m.max_hp(),
            x: i32::from(m.position.x),
            y: i32::from(m.position.y),
            friendly: m.attitude(self.player) == MonsterAttitude::Friend,
            attitude: attitude.to_owned(),
        })
    }

    /// Call `on_try_monster_interaction` before opening a monster examine menu.
    /// Returns `Ok(true)` when gated off or when no Lua session is active.
    pub fn try_monster_interaction(&mut self, slot: usize) -> Result<bool> {
        if !self.in_wave(gates::ROBOT_MENU_HOOKS) {
            return Ok(true);
        }
        let Some(mut session) = self.lua_session.clone() else {
            return Ok(true);
        };
        let monster = self.monster_ref(slot)?;
        let allowed = session.try_monster_interaction(&monster)?;
        self.lua_session = Some(session);
        Ok(allowed)
    }

    /// Collect custom entries from `on_monster_get_examine_menu_entries` to
    /// append after built-in actions. Read-only; errors leave state unchanged.
    pub fn monster_examine_entries(&self, slot: usize) -> Result<Vec<ExamineEntry>> {
        if !self.in_wave(gates::ROBOT_MENU_HOOKS) {
            return Ok(Vec::new());
        }
        let Some(session) = self.lua_session.as_ref() else {
            return Ok(Vec::new());
        };
        let monster = self.monster_ref(slot)?;
        session.monster_examine_entries(&monster)
    }

    /// Execute `on_monster_examine_menu_entry` for the selected `entry` and
    /// advance the world clock by any moves spent. Atomic: on hook error,
    /// `self` is unchanged.
    pub fn run_monster_examine_entry(
        &mut self,
        slot: usize,
        entry: &str,
    ) -> Result<ExamineOutcome> {
        ensure!(
            self.in_wave(gates::ROBOT_MENU_HOOKS),
            "monster examine hooks are not enabled"
        );
        ensure!(self.hp > 0, "the survivor is dead");
        let monster = self.monster_ref(slot)?;
        let mut next = self.clone();
        let mut session = next.lua_session.take().context("Lua disabled")?;
        let outcome = session.run_monster_examine_entry(&monster, entry)?;
        next.lua_session = Some(session);
        if outcome.moves > 0 {
            let cost = next.elapsed_cost(outcome.moves);
            next.work(cost)?;
        }
        *self = next;
        Ok(outcome)
    }
}
