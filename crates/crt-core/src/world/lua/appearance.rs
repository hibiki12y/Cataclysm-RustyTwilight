//! Item actions use carried physical tools and the original mod's menu.
//! In CRT, detachable tool cells occupy separate inventory slots.
use super::World;
use crate::{
    mods::{LuaMenu, Session, HAIRCUT},
    ItemInstance, Outcome,
};
use anyhow::{ensure, Context, Result};
impl World<'_> {
    pub fn has_lua_haircut(&self) -> bool {
        self.lua_session.as_ref().is_some_and(Session::has_haircut) && self.mutations_enabled()
    }
    pub fn lua_hair_tools(&self) -> Vec<ItemInstance> {
        if !self.has_lua_haircut() {
            return vec![];
        }
        self.instances()
            .filter(|it| {
                it.position.is_none()
                    && self
                        .item_definition(it.kind)
                        .is_some_and(|def| def.use_actions.contains(HAIRCUT))
            })
            .collect()
    }
    fn haircut_cost(&self, id: u64) -> Result<Option<(u64, u32)>> {
        let tool = self
            .lua_hair_tools()
            .into_iter()
            .find(|it| it.id == id)
            .context("carry a haircut tool")?;
        let def = self
            .item_definition(tool.kind)
            .context("missing haircut definition")?;
        let n = def.charges_per_use;
        if n == 0 {
            return Ok(None);
        }
        let cell = self
            .instances()
            .find(|it| {
                it.position.is_none()
                    && def.tool_cells.contains(self.item_id(it.kind))
                    && self.battery(it.id).is_some_and(|b| b.charges >= n)
            })
            .context("need a charged compatible battery")?;
        Ok(Some((cell.id, n)))
    }
    /// Preview a menu in a throwaway session so Lua cannot spend charges or
    /// change the player simply by rendering a panel.
    pub fn lua_hair_menu(&self, tool: u64, kind: Option<i32>) -> Result<LuaMenu> {
        ensure!(self.hp > 0, "the survivor is dead");
        self.haircut_cost(tool)?;
        let current = self.mutations().map(|m| m.id.as_str()).collect::<Vec<_>>();
        Ok(self
            .lua_session
            .clone()
            .context("Lua disabled")?
            .haircut(&current, kind.as_slice())?
            .menu)
    }
    /// The mod changes appearance and consumes a use when the activity
    /// starts. An interrupted activity still leaves this original effect.
    pub fn lua_haircut(&mut self, tool: u64, kind: i32, choice: i32) -> Result<Option<bool>> {
        ensure!(self.hp > 0, "the survivor is dead");
        let preview = self.lua_hair_menu(tool, Some(kind))?;
        ensure!(
            preview.options.contains_key(&choice),
            "unknown appearance option"
        );
        let charge = self.haircut_cost(tool)?;
        let current = self.mutations().map(|m| m.id.as_str()).collect::<Vec<_>>();
        let mut next = self.clone();
        let outcome = next
            .lua_session
            .as_mut()
            .context("Lua disabled")?
            .haircut(&current, &[kind, choice])?;
        ensure!(
            outcome.menu.title == preview.title && outcome.menu.options == preview.options,
            "Lua item menu changed"
        );
        let Some((category, id)) = outcome.selected else {
            self.lua_session = next.lua_session;
            return Ok(None);
        };
        next.update_appearance(category, id)?;
        if let Some((cell, n)) = charge {
            ensure!(
                next.change_battery(cell, n, false) == Ok(Outcome::Discharged(n)),
                "failed to discharge trimmer"
            );
        }
        next.running = false;
        next.reset_aim();
        let moves = next.elapsed_cost(18_000);
        next.advance_activity(moves)?;
        let completed = next.hp > 0
            && next.elapsed_moves - self.elapsed_moves == u64::from(moves)
            && next.damage_taken == 0
            && next.blocked_damage == 0;
        *self = next;
        Ok(Some(completed))
    }
}
