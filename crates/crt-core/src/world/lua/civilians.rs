//! Regenerate first-entry spawns from the same zone, seed and arrival time
//! used at creation. Never accept actor identities from Lua save data.
use super::World;
use crate::mods::{CivilianTurn, Session};
use anyhow::Result;
use std::collections::BTreeMap;
impl World<'_> {
    pub(in crate::world) fn prepare_civilians(
        &self,
        initial: &mut World,
        zone: &str,
        arrival: u64,
    ) -> Result<()> {
        if let Some(session) = &self.lua_session {
            let arrival = if self.lifecycle_enabled() { arrival } else { 0 };
            session.populate_civilians(initial, zone, self.civilian_seed(), arrival)?;
        }
        Ok(())
    }
    pub(in crate::world) fn lua_civilian_turn(
        &mut self,
        now: u64,
    ) -> BTreeMap<usize, CivilianTurn> {
        if !self
            .lua_session
            .as_ref()
            .is_some_and(Session::has_civilians)
            || !self.corpses().any(|c| !c.spent())
        {
            return BTreeMap::new();
        }
        let mut session = self.lua_session.take().expect("civilian mod");
        let orders = match session.civilian_orders(self, now, self.civilian_seed()) {
            Ok(orders) => orders
                .into_iter()
                .map(|(idx, action)| (self.zombies[idx].spawn_index, action))
                .collect(),
            Err(e) => {
                session.report_error(e);
                BTreeMap::new()
            }
        };
        self.lua_session = Some(session);
        orders
    }
    pub(in crate::world) fn civilian_action(&mut self, index: usize, action: CivilianTurn) {
        let actor = &self.zombies[index];
        if actor.webbed() > 0 {
            return;
        }
        let from = actor.position;
        match action {
            CivilianTurn::Pulp(slot) => {
                let yields = self.yields_enabled();
                let Ok(Some(body)) = self.body_mut(slot) else {
                    return;
                };
                if body.spent()
                    || from.x.abs_diff(body.position.x) > 1
                    || from.y.abs_diff(body.position.y) > 1
                {
                    return;
                }
                body.smash(yields);
                self.zombies[index].credit = self.zombies[index].credit.saturating_sub(10_000);
            }
            CivilianTurn::Approach(to) => {
                if self.corpses().any(|c| !c.spent() && c.position == to) {
                    if let Some((p, cost)) = self.pursuit_step(actor, to) {
                        // Friendly actors reset their unused credit every turn.
                        // Limit a requested step to one ten-second interval.
                        if cost <= u32::from(actor.stats.speed) * 10 {
                            self.zombies[index].credit = self.zombies[index]
                                .credit
                                .saturating_sub(u64::from(cost) * 100);
                            self.zombies[index].position = p;
                            self.enter_monster_web(index);
                        }
                    }
                }
            }
        }
    }
}

impl World<'_> {
    pub fn lua_civilian_pulping(&self) -> Option<bool> {
        self.lua_session.as_ref()?.pulping_enabled()
    }
    pub fn set_lua_civilian_pulping(&mut self, enabled: bool) -> Result<()> {
        use anyhow::{ensure, Context};
        ensure!(self.hp > 0, "the survivor is dead");
        self.lua_session
            .as_mut()
            .context("Lua disabled")?
            .set_pulping(enabled)
    }
}
