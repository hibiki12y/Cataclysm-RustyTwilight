//! Each supported robot uses one 100-move action or waits. Preserve fractional
//! credit across inputs and keep every robot's cooldown with its spawn slot.
use super::World;
use crate::{mods::AiTurn, Monster};
impl Monster<'_> {
    pub fn lua_value(&self, key: &str) -> Option<&str> {
        self.timers.lua.as_ref()?.value(key)
    }
    pub fn lua_special_ready_at(&self, id: &str) -> Option<u64> {
        self.timers.lua.as_ref()?.ready_at(id)
    }
}
impl World<'_> {
    pub(in crate::world) fn lua_ai_turn(&mut self, index: usize, now: u64) -> bool {
        if matches!(
            self.zombies[index].kind.id(),
            "mon_lua_ai_debug" | "mon_lua_dancer"
        ) && self
            .lua_session
            .as_ref()
            .is_some_and(crate::mods::Session::has_drones)
        {
            return self.lua_drone_turn(index, now);
        }
        let actor = &mut self.zombies[index];
        let (Some(def), Some(session)) = (actor.definition, self.lua_session.as_mut()) else {
            return false;
        };
        if !session.handles_ai(def) {
            return false;
        }
        if !actor.spend(100) {
            return true;
        }
        let turn = AiTurn {
            now,
            position: actor.position,
            target: self.player,
            hp: actor.hp,
            state: actor.timers.lua.as_deref().cloned().unwrap_or_default(),
        };
        match session.ai_turn(def, turn) {
            Ok(state) => actor.timers.lua = Some(Box::new(state)),
            Err(e) => session.report_error(e),
        }
        true
    }
}

impl World<'_> {
    /// BN supplies these actors for manual spawning. Place both only on an
    /// explicit request, using the regular occupancy and loot checks.
    pub fn add_lua_training_pair(&mut self) -> anyhow::Result<()> {
        use anyhow::{ensure, Context};
        ensure!(
            self.elapsed_moves == 0 && self.hp > 0 && self.active_zone() == self.initial_zone_id(),
            "Lua training requires a new world at its starting location"
        );
        let mut next = self.clone();
        for id in ["mon_lua_special_attack_demo", "mon_lua_boss_phase_demo"] {
            let def = next
                .map
                .catalog()
                .monster_definition(id)
                .context("missing training actor")?;
            ensure!(
                next.lua_session.as_ref().is_some_and(|s| s.handles_ai(def))
                    && !next.zombies.iter().any(|m| m.kind.id() == id),
                "missing or duplicate Lua training actor"
            );
            let at = crate::Direction::ALL
                .into_iter()
                .filter_map(|d| next.player.neighbor(d))
                .find(|&p| {
                    next.map.standing_cost(p).is_some()
                        && next.vehicle_at(p).is_none()
                        && next.npc_at(p).is_none()
                        && next.zombies.iter().all(|m| m.position != p)
                })
                .context("no open square for Lua training")?;
            next.spawn_monster(at, id)?;
        }
        *self = next;
        Ok(())
    }
}
