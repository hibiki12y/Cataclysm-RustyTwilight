//! World-level dispatch into BN Lua data tables (`L01:tables.actions`),
//! gated strictly on [`gates::LUA_DATA_TABLES_ACTIONS`]. Budget or script
//! errors are recorded via `session.report_error` so only the failing action
//! aborts and the game continues.

use super::World;
use crate::world::gates;
use anyhow::{ensure, Result};

impl World<'_> {
    /// Invoke a callback registered in one of BN's Lua data tables. Returns
    /// `Ok(false)` when gated off or no Lua session/handler is active.
    pub fn lua_call_table(&mut self, table: &str, key: &str, arg: &str) -> Result<bool> {
        ensure!(
            self.in_wave(gates::LUA_DATA_TABLES_ACTIONS),
            "Lua data tables are not enabled"
        );
        let Some(session) = &mut self.lua_session else {
            return Ok(false);
        };
        session.call_table(table, key, arg)
    }

    fn run_lua_table_action(
        &mut self,
        call: impl FnOnce(&mut crate::mods::Session) -> Result<bool>,
    ) -> bool {
        if !self.in_wave(gates::LUA_DATA_TABLES_ACTIONS) {
            return false;
        }
        let Some(session) = &mut self.lua_session else {
            return false;
        };
        match call(session) {
            Ok(ran) => ran,
            Err(err) => {
                session.report_error(err);
                false
            }
        }
    }

    pub fn lua_examine(&mut self, key: &str, arg: &str) -> bool {
        self.run_lua_table_action(|s| s.call_examine(key, arg))
    }

    pub fn lua_activity(&mut self, key: &str, arg: &str) -> bool {
        self.run_lua_table_action(|s| s.call_activity(key, arg))
    }

    pub fn lua_dialogue_fn(&mut self, key: &str, arg: &str) -> bool {
        self.run_lua_table_action(|s| s.call_dialogue(key, arg))
    }

    pub fn lua_recipe(&mut self, key: &str, arg: &str) -> bool {
        self.run_lua_table_action(|s| s.call_recipe(key, arg))
    }

    pub fn lua_spell(&mut self, key: &str, arg: &str) -> bool {
        self.run_lua_table_action(|s| s.call_spell(key, arg))
    }

    pub fn lua_mutation(&mut self, key: &str, arg: &str) -> bool {
        self.run_lua_table_action(|s| s.call_mutation(key, arg))
    }
}
