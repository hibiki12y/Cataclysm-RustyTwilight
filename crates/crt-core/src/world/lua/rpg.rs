//! Starting items, physical access, XP and five-minute recovery are tied to
//! the same approved player session. The immutable survivor stays unchanged.
use super::World;
use crate::mods::{LuaMenu, RpgProgress, Session};
use anyhow::{ensure, Context, Result};
impl World<'_> {
    pub fn lua_rpg(&self) -> Option<&RpgProgress> {
        self.lua_session.as_ref()?.rpg.as_ref()
    }
    pub(in crate::world) fn rpg_bonus(&self, index: usize) -> u8 {
        self.lua_rpg().map_or(0, |r| r.bonus[index])
    }
    pub(super) fn start_rpg(&mut self) -> Result<()> {
        if !self.lua_session.as_ref().is_some_and(Session::has_rpg) {
            return Ok(());
        }
        ensure!(
            self.settlement_enabled(),
            "RPG interface requires a campaign"
        );
        let item = self
            .map
            .catalog()
            .item_kind("system_interface")
            .context("missing system interface")?;
        ensure!(
            self.item_definition(item).is_some_and(
                |d| d.use_actions.contains("RPG_SYSTEM_MENU") && d.flags.contains("PSEUDO")
            ),
            "invalid system interface"
        );
        let next = self
            .items
            .last_id
            .checked_add(1)
            .context("item id overflow")?;
        let id = self
            .instances()
            .find(|i| i.kind == item && i.position.is_none())
            .map_or(next, |i| i.id);
        let mut session = self.lua_session.take().expect("RPG session");
        if session.init_rpg(self, Some(id), next)? {
            ensure!(
                self.give_starting_item(item)? == next,
                "invalid issued interface"
            );
        }
        self.lua_session = Some(session);
        Ok(())
    }
    pub(super) fn restore_rpg(&mut self) -> Result<()> {
        if !self.lua_session.as_ref().is_some_and(Session::has_rpg) {
            return Ok(());
        }
        let mut session = self.lua_session.take().expect("RPG session");
        let issued = session
            .rpg
            .as_ref()
            .context("missing issued interface")?
            .interface;
        session.init_rpg(self, None, 0)?;
        ensure!(
            session
                .rpg
                .as_ref()
                .context("missing RPG progress")?
                .interface
                == issued
                && issued <= self.items.last_id,
            "changed issued interface"
        );
        let kind = self.instance(issued).map(|it| it.kind).or_else(|| {
            self.zones
                .parked
                .values()
                .find_map(|z| z.ground.parked_kind(issued))
        });
        ensure!(
            kind.map_or(true, |k| self.item_id(k) == "system_interface"),
            "invalid issued interface"
        );
        self.lua_session = Some(session);
        Ok(())
    }
    pub(super) fn lua_rpg_use(&mut self, id: u64, choices: &[i32]) -> Result<Option<LuaMenu>> {
        ensure!(
            self.instance(id)
                .is_some_and(|item| item.position.is_none()),
            "carry the system interface"
        );
        let mut next = self.clone();
        let result = next
            .lua_session
            .as_mut()
            .context("RPG disabled")?
            .rpg_use(self, choices)?;
        if result.is_some() {
            return Ok(result);
        }
        if next.lua_rpg() != self.lua_rpg() {
            next.running = false;
            next.reset_aim();
            next.invalidate_visibility();
            next.advance_activity(next.elapsed_cost(100))?;
        }
        *self = next;
        Ok(None)
    }
    pub(in crate::world) fn lua_rpg_clock(&mut self, start: u64) {
        const PERIOD: u64 = 300 * crate::MOVES_PER_TURN as u64;
        let ticks = self.elapsed_moves / PERIOD - start / PERIOD;
        if ticks == 0 {
            return;
        }
        let maximum = self.stamina_max();
        if let Some(session) = &mut self.lua_session {
            match session.rpg_stamina() {
                Ok(0) => (),
                Ok(gain) => {
                    if let Some(s) = &mut self.survivor {
                        s.stamina = (u64::from(s.stamina) + u64::from(gain) * ticks)
                            .min(u64::from(maximum)) as u32;
                    }
                }
                Err(e) => session.report_error(e),
            }
        }
    }
}
