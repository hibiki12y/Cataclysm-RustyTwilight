//! BN Lua data tables (`src/catalua.cpp:342-381`): registers every table on
//! `game` and executes keyed callbacks in a fresh budgeted VM so runaway
//! scripts fail only that action.

use super::{checked, Program, Session};
use anyhow::{ensure, Result};
use mlua::{Function, Lua, Table, Value};

/// Every BN function table in `src/catalua.cpp:342-381` except
/// `iuse_functions` and `monster_ai_functions` (installed separately).
pub(super) const BN_TABLES: &[&str] = &[
    "iwieldable_functions",
    "iwearable_functions",
    "iequippable_functions",
    "istate_functions",
    "iconsume_functions",
    "imelee_functions",
    "iranged_functions",
    "itrap_functions",
    "addiction_functions",
    "examine_functions",
    "harvest_functions",
    "activity_functions",
    "recipe_functions",
    "construction_functions",
    "dialogue_functions",
    "bionic_functions",
    "mutation_functions",
    "horde_behaviours",
    "mapgen_functions",
    "monster_attitude_functions",
    "monster_functions",
    "npc_ai_functions",
    "enchanter_can_make",
    "enchanter_can_use_on",
    "spell_functions",
];

fn registry_key(name: &str) -> String {
    format!("crt.table.{name}")
}

/// Create every BN data table on `game` (reusing any table already installed
/// by another subsystem, such as `monster_attitude_functions`) and store a
/// handle in the registry.
pub(in crate::catalog::mods::lua) fn install(lua: &Lua, game: &Table) -> mlua::Result<()> {
    for &name in BN_TABLES {
        let table = match game.raw_get::<_, Option<Table>>(name)? {
            Some(existing) => existing,
            None => {
                let created = lua.create_table()?;
                game.raw_set(name, created.clone())?;
                created
            }
        };
        lua.set_named_registry_value(&registry_key(name), table)?;
    }
    Ok(())
}

/// Run `game[table][key](arg)` inside a fresh budgeted VM. Returns `Ok(true)`
/// if a function ran, `Ok(false)` if no handler was registered, or `Err` if
/// the table is unknown or the script failed / exceeded its execution budget.
pub(super) fn call_in_program(
    program: &Program,
    table: &str,
    key: &str,
    arg: &str,
) -> Result<bool> {
    ensure!(
        BN_TABLES.contains(&table),
        "unknown Lua data table `{table}`"
    );
    ensure!(!key.is_empty() && key.len() <= 128, "invalid table key");
    let lua = program.start()?;
    let tbl: Table = checked(lua.named_registry_value(&registry_key(table)))?;
    let func: Option<Function> = checked(tbl.raw_get(key))?;
    let Some(func) = func else {
        return Ok(false);
    };
    checked(func.call::<_, Value>(arg))?;
    Ok(true)
}

impl Session {
    /// Invoke `game[table][key](arg)` across active programs, returning `true`
    /// if at least one handler ran. Rejects unknown table names; errors inside
    /// a handler are reported on that program so later handlers still run.
    pub(crate) fn call_table(&mut self, table: &str, key: &str, arg: &str) -> Result<bool> {
        ensure!(
            BN_TABLES.contains(&table),
            "unknown Lua data table `{table}`"
        );
        let mut ran = false;
        let programs = self.programs.clone();
        for program in programs.iter() {
            match call_in_program(program, table, key, arg) {
                Ok(hit) => ran |= hit,
                Err(err) => self.report_error(err),
            }
        }
        Ok(ran)
    }

    pub(crate) fn call_examine(&mut self, key: &str, arg: &str) -> Result<bool> {
        self.call_table("examine_functions", key, arg)
    }

    pub(crate) fn call_activity(&mut self, key: &str, arg: &str) -> Result<bool> {
        self.call_table("activity_functions", key, arg)
    }

    pub(crate) fn call_dialogue(&mut self, key: &str, arg: &str) -> Result<bool> {
        self.call_table("dialogue_functions", key, arg)
    }

    pub(crate) fn call_recipe(&mut self, key: &str, arg: &str) -> Result<bool> {
        self.call_table("recipe_functions", key, arg)
    }

    pub(crate) fn call_spell(&mut self, key: &str, arg: &str) -> Result<bool> {
        self.call_table("spell_functions", key, arg)
    }

    pub(crate) fn call_mutation(&mut self, key: &str, arg: &str) -> Result<bool> {
        self.call_table("mutation_functions", key, arg)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::{BTreeMap, BTreeSet};

    fn program(main_lua: &str) -> Program {
        Program {
            hooks: BTreeSet::new(),
            entries: BTreeMap::new(),
            iuse: BTreeSet::new(),
            ai: BTreeSet::new(),
            callbacks: BTreeSet::new(),
            id: "tbl_test".to_owned(),
            scripts: vec![("main.lua", main_lua.to_owned())],
        }
    }

    #[test]
    fn all_bn_tables_exist_and_unknown_table_is_rejected() {
        let mut script = String::new();
        for name in BN_TABLES {
            script.push_str(&format!("assert(type(game.{name}) == 'table', '{name}')\n"));
        }
        script.push_str("assert(game.nonexistent_table == nil)\n");
        let prog = program(&script);
        assert!(call_in_program(&prog, "nonexistent_table", "k", "").is_err());
        assert!(!call_in_program(&prog, "examine_functions", "missing", "").unwrap());
    }

    #[test]
    fn action_tables_invoke_callbacks_and_contain_budget_overrun() {
        let script = r#"
game.examine_functions.ex = function(a) assert(a == 'arg_ex', 'bad arg') return a end
game.activity_functions.act = function(a) assert(a == 'arg_act', 'bad arg') return a end
game.dialogue_functions.dlg = function(a) assert(a == 'arg_dlg', 'bad arg') return a end
game.recipe_functions.rec = function(a) assert(a == 'arg_rec', 'bad arg') return a end
game.spell_functions.spl = function(a) assert(a == 'arg_spl', 'bad arg') return a end
game.mutation_functions.mut = function(a) assert(a == 'arg_mut', 'bad arg') return a end
game.activity_functions.runaway = function()
    while true do end
end
"#;
        let prog = program(script);
        for (tbl, key, expected) in [
            ("examine_functions", "ex", "arg_ex"),
            ("activity_functions", "act", "arg_act"),
            ("dialogue_functions", "dlg", "arg_dlg"),
            ("recipe_functions", "rec", "arg_rec"),
            ("spell_functions", "spl", "arg_spl"),
            ("mutation_functions", "mut", "arg_mut"),
        ] {
            assert!(call_in_program(&prog, tbl, key, expected).unwrap());
        }
        // Budget overrun returns Err without panicking or breaking later calls.
        assert!(call_in_program(&prog, "activity_functions", "runaway", "").is_err());
        assert!(call_in_program(&prog, "examine_functions", "ex", "arg_ex").unwrap());
    }

    #[test]
    fn install_preserves_existing_table_handle() {
        let lua = Lua::new();
        let game = lua.create_table().unwrap();
        let existing = lua.create_table().unwrap();
        existing.raw_set("sentinel", 42).unwrap();
        game.raw_set("monster_attitude_functions", existing)
            .unwrap();
        install(&lua, &game).unwrap();
        let after: Table = game.raw_get("monster_attitude_functions").unwrap();
        assert_eq!(after.raw_get::<_, i32>("sentinel").unwrap(), 42);
    }
}
