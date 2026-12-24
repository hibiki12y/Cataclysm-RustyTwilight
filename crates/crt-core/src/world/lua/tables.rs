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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Catalog, MapSpec, Point, Wave};

    fn world_at(data: &Catalog, wave: Wave) -> World<'_> {
        let spec: MapSpec =
            serde_json::from_value(serde_json::json!({"rows": ["."], "fill_ter": "t_floor"}))
                .unwrap();
        let mut w = World::new(spec.build(data).unwrap(), Point { x: 0, y: 0 }).unwrap();
        w.enable_wave(wave).unwrap();
        w
    }

    #[test]
    fn world_helpers_respect_wave_gate_and_tolerate_absent_session() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
        let data = Catalog::load(&root).unwrap();

        let mut old = world_at(&data, Wave::of_release("0.209.0").unwrap());
        assert!(old.lua_call_table("examine_functions", "k", "").is_err());
        assert!(!old.lua_examine("k", ""));
        assert!(!old.lua_activity("k", ""));
        assert!(!old.lua_dialogue_fn("k", ""));
        assert!(!old.lua_recipe("k", ""));
        assert!(!old.lua_spell("k", ""));
        assert!(!old.lua_mutation("k", ""));

        let mut cur = world_at(&data, Wave::CURRENT);
        assert!(!cur.lua_call_table("examine_functions", "k", "").unwrap());
        assert!(!cur.lua_examine("k", ""));
        assert!(!cur.lua_activity("k", ""));
        assert!(!cur.lua_dialogue_fn("k", ""));
        assert!(!cur.lua_recipe("k", ""));
        assert!(!cur.lua_spell("k", ""));
        assert!(!cur.lua_mutation("k", ""));
    }
}
