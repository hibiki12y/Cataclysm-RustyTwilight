//! BN Lua data tables (`src/catalua.cpp:342-381`): registers every table on
//! `game` and calls the entry of an action with BN's arguments, in a fresh
//! budgeted VM, so that a runaway script fails only that callback.

use super::{
    character, checked, registry::call, storage::Tripoint, CharacterEvent, CraftResultParams,
    LiveWorld, Session, Turns,
};
use anyhow::{ensure, Context, Result};
use mlua::{Function, Lua, Table, UserData, UserDataMethods, Value};
use std::{collections::BTreeSet, sync::Arc};

/// The tables that an action of the game calls.
const CALLED: &[&str] = &[
    "activity_functions",
    "dialogue_functions",
    "examine_functions",
    "mutation_functions",
    "recipe_functions",
    "spell_functions",
];

/// The longest Lua activity: one day.
const MAX_ACTIVITY_TURNS: i64 = 86_400;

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

/// The table entries that the mods of a campaign registered.
pub(super) type Entries = Arc<BTreeSet<(&'static str, String)>>;

/// What one mod registered in the tables that the game calls.
pub(super) fn registered(lua: &Lua) -> Result<Vec<(&'static str, String)>> {
    let mut found = vec![];
    for &name in CALLED {
        let table: Table = checked(lua.named_registry_value(&registry_key(name)))?;
        for pair in table.pairs::<Value, Value>() {
            if let (Value::String(key), _) = checked(pair)? {
                let key = checked(key.to_str())?;
                ensure!(
                    !key.is_empty() && key.len() <= 128 && found.len() < 1024,
                    "invalid Lua {name} key"
                );
                found.push((name, key.to_owned()));
            }
        }
    }
    Ok(found)
}

/// BN `assign_lua_activity`, as far as CRT runs it.
#[derive(Clone, Debug, Default)]
pub(crate) struct LuaActivity {
    pub(crate) id: String,
    pub(crate) name: String,
    pub(crate) turns: u32,
    pub(crate) on_turn: String,
    pub(crate) on_finish: String,
    pub(crate) interruptable: bool,
    pos: Option<Tripoint>,
    data: Vec<(String, Datum)>,
}

#[derive(Clone, Debug)]
enum Datum {
    Boolean(bool),
    Integer(i64),
    Number(f64),
    Text(String),
}

struct ActivityType(String);
impl UserData for ActivityType {
    fn add_methods<'lua, M: UserDataMethods<'lua, Self>>(m: &mut M) {
        m.add_method("str", |_, id, ()| Ok(id.0.clone()));
    }
}

/// The globals that the options of an activity are made with.
fn install_activity(lua: &Lua) -> mlua::Result<()> {
    lua.set_named_registry_value("crt.activities", lua.create_table()?)?;
    let kind = lua.create_table()?;
    kind.raw_set(
        "new",
        lua.create_function(|_, id: String| Ok(ActivityType(id)))?,
    )?;
    lua.globals().raw_set("ActivityTypeId", kind)
}

/// Keep the request of `who:assign_lua_activity`. The world runs it when the
/// callback has returned. Only a table callback has a place to keep it.
pub(super) fn assign_activity(lua: &Lua, options: Table) -> mlua::Result<()> {
    let queue: Table = lua.named_registry_value("crt.activities")?;
    if queue.raw_len() >= 4 {
        return Err(mlua::Error::runtime("too many Lua activities"));
    }
    queue.raw_push(options)
}

fn read_activity(options: Table) -> Result<LuaActivity> {
    let text = |key: &str| -> Result<String> {
        let value: Option<String> = checked(options.raw_get(key))?;
        let value = value.unwrap_or_default();
        ensure!(value.len() <= 128, "invalid Lua activity {key}");
        Ok(value)
    };
    let kind: mlua::AnyUserData = checked(options.raw_get("type")).context("activity type")?;
    let id = checked(kind.borrow::<ActivityType>())?.0.clone();
    let duration: mlua::AnyUserData =
        checked(options.raw_get("duration")).context("activity duration")?;
    let turns = checked(duration.borrow::<Turns>())?.0;
    ensure!(
        (0..=MAX_ACTIVITY_TURNS).contains(&turns) && id.len() <= 128,
        "invalid Lua activity duration"
    );
    let pos = match checked(options.raw_get::<_, Value>("pos"))? {
        Value::Nil => None,
        Value::UserData(p) => Some(*checked(p.borrow::<Tripoint>())?),
        _ => anyhow::bail!("invalid Lua activity pos"),
    };
    let mut data = vec![];
    if let Some(table) = checked(options.raw_get::<_, Option<Table>>("data"))? {
        for pair in table.pairs::<String, Value>() {
            let (key, value) = checked(pair)?;
            ensure!(
                data.len() < 64 && key.len() <= 128,
                "too much activity data"
            );
            let value = match value {
                Value::Boolean(b) => Datum::Boolean(b),
                Value::Integer(n) => Datum::Integer(n),
                Value::Number(n) => Datum::Number(n),
                Value::String(s) if s.as_bytes().len() <= 2048 => {
                    Datum::Text(checked(s.to_str())?.to_owned())
                }
                _ => anyhow::bail!("unsupported Lua activity data at {key}"),
            };
            data.push((key, value));
        }
    }
    data.sort_by(|a, b| a.0.cmp(&b.0));
    let interruptable: Option<bool> = checked(options.raw_get("interruptable"))?;
    Ok(LuaActivity {
        name: text("name")?,
        on_turn: text("on_turn")?,
        on_finish: text("on_finish")?,
        interruptable: interruptable.unwrap_or(true),
        turns: turns as u32,
        id,
        pos,
        data,
    })
}

/// What a callback left behind.
#[derive(Debug, Default)]
pub(crate) struct Called {
    /// Whether the callback returned something that is false in Lua.
    pub(crate) falsy: bool,
    pub(crate) text: Option<String>,
    pub(crate) activities: Vec<LuaActivity>,
}

fn view<'lua>(lua: &'lua Lua) -> mlua::Result<mlua::AnyUserData<'lua>> {
    let event = CharacterEvent::WakeUp;
    let params = lua.create_table()?;
    character::parameters(lua, event, &params)?;
    params.raw_get("char")
}

impl Session {
    pub(crate) fn has_table(&self, table: &str) -> bool {
        self.tables.iter().any(|(t, _)| *t == table)
    }

    pub(crate) fn has_entry(&self, table: &str, key: &str) -> bool {
        self.tables.iter().any(|(t, k)| *t == table && k == key)
    }

    /// Call `game[table][key]`, or its member `field`. BN has one Lua state,
    /// so the mod that wrote a key last owns it. `None` when no mod has the
    /// entry, or when it failed. An error changes nothing else.
    fn call_entry(
        &mut self,
        table: &'static str,
        key: &str,
        field: Option<&str>,
        live: Option<&dyn LiveWorld>,
        build: impl Fn(&Lua, &Table<'_>) -> mlua::Result<()>,
    ) -> Option<Called> {
        if self.busy || !self.has_entry(table, key) {
            return None;
        }
        match self.run_entry(table, key, field, live, build) {
            Ok(called) => called,
            Err(e) => {
                if let Some(live) = live {
                    live.fail();
                }
                self.report_error(e.context(format!("{table}.{key}")));
                None
            }
        }
    }

    fn run_entry(
        &mut self,
        table: &str,
        key: &str,
        field: Option<&str>,
        live: Option<&dyn LiveWorld>,
        build: impl Fn(&Lua, &Table<'_>) -> mlua::Result<()>,
    ) -> Result<Option<Called>> {
        let programs = self.programs.clone();
        for program in programs.iter().rev() {
            if program.rpg() || program.drone_mod() || program.trap_module() {
                continue;
            }
            let lua = program.start()?;
            let entries: Table = checked(lua.named_registry_value(&registry_key(table)))?;
            let entry: Value = checked(entries.raw_get(key))?;
            if matches!(entry, Value::Nil) {
                continue;
            }
            let function: Option<Function> = match (field, entry) {
                (None, Value::Function(f)) => Some(f),
                (Some(field), Value::Table(t)) => checked(t.raw_get(field))?,
                _ => anyhow::bail!("wrong shape of a Lua entry"),
            };
            let Some(function) = function else {
                return Ok(None);
            };
            let mut storage = self.storage.clone();
            storage.apply(&program.id, &lua)?;
            let shared = storage.has_character();
            if shared {
                storage.apply_character(&lua)?;
            }
            checked(install_activity(&lua))?;
            let log: Table = checked(lua.named_registry_value("crt.log"))?;
            checked(super::clear_list(&log))?;
            let params = checked(lua.create_table())?;
            checked(build(&lua, &params))?;
            let value: Value = checked(call(live, &lua, &function, params))?;
            let queue: Table = checked(lua.named_registry_value("crt.activities"))?;
            let activities = queue
                .sequence_values::<Table>()
                .map(|t| read_activity(checked(t)?))
                .collect::<Result<Vec<_>>>()?;
            let lines = checked(
                log.sequence_values::<String>()
                    .collect::<mlua::Result<Vec<_>>>(),
            )?;
            storage.capture(&program.id, &lua)?;
            if shared {
                storage.capture_character(&lua)?;
            }
            let called = Called {
                falsy: matches!(value, Value::Nil | Value::Boolean(false)),
                text: match value {
                    Value::String(s) => Some(checked(s.to_str())?.to_owned()),
                    _ => None,
                },
                activities,
            };
            self.storage = storage;
            let id = program.id.clone();
            for line in lines {
                self.message(format!("{id}: {line}"));
            }
            return Ok(Some(called));
        }
        Ok(None)
    }

    pub(crate) fn call_examine(
        &mut self,
        key: &str,
        pos: (i32, i32, i32),
        terrain: &str,
        furniture: Option<&str>,
        live: Option<&dyn LiveWorld>,
    ) -> Option<Called> {
        self.call_entry("examine_functions", key, None, live, |lua, params| {
            params.raw_set("user", view(lua)?)?;
            params.raw_set("pos", Tripoint(pos.0, pos.1, pos.2))?;
            params.raw_set("terrain", character::id_view(lua, terrain)?)?;
            if let Some(furniture) = furniture {
                params.raw_set("furniture", character::id_view(lua, furniture)?)?;
            }
            Ok(())
        })
    }

    /// BN `run_lua_activity_callback`.
    pub(crate) fn call_activity(
        &mut self,
        key: &str,
        act: &LuaActivity,
        turns_left: u32,
        live: Option<&dyn LiveWorld>,
    ) -> Option<Called> {
        self.call_entry("activity_functions", key, None, live, |lua, params| {
            params.raw_set("user", view(lua)?)?;
            let activity = lua.create_table()?;
            activity.raw_set("id", act.id.as_str())?;
            activity.raw_set("moves_total", u64::from(act.turns) * 100)?;
            activity.raw_set("moves_left", u64::from(turns_left) * 100)?;
            params.raw_set("activity", activity)?;
            params.raw_set("name", act.name.as_str())?;
            let data = lua.create_table()?;
            for (key, value) in &act.data {
                match value {
                    Datum::Boolean(b) => data.raw_set(key.as_str(), *b)?,
                    Datum::Integer(n) => data.raw_set(key.as_str(), *n)?,
                    Datum::Number(n) => data.raw_set(key.as_str(), *n)?,
                    Datum::Text(s) => data.raw_set(key.as_str(), s.as_str())?,
                }
            }
            params.raw_set("data", data)?;
            if let Some(pos) = act.pos {
                params.raw_set("pos", pos)?;
            }
            Ok(())
        })
    }

    /// BN `lua_recipe_actor::call_on_craft`.
    pub(crate) fn call_recipe(
        &mut self,
        data: CraftResultParams<'_>,
        live: Option<&dyn LiveWorld>,
    ) -> Option<Called> {
        self.call_entry(
            "recipe_functions",
            data.recipe_id,
            Some("on_craft"),
            live,
            |lua, params| character::parameters(lua, CharacterEvent::CraftResult(data), params),
        )
    }

    /// BN `lua_ispell_actor`: `on_try_cast`, or `on_cast` with a target.
    pub(crate) fn call_spell(
        &mut self,
        spell: &str,
        target: Option<(i32, i32, i32)>,
        live: Option<&dyn LiveWorld>,
    ) -> Option<Called> {
        let field = if target.is_some() {
            "on_cast"
        } else {
            "on_try_cast"
        };
        self.call_entry(
            "spell_functions",
            spell,
            Some(field),
            live,
            |lua, params| {
                params.raw_set("char", view(lua)?)?;
                let s = lua.create_table()?;
                s.raw_set("id", spell)?;
                params.raw_set("spell", s)?;
                if let Some(p) = target {
                    params.raw_set("target_pos", Tripoint(p.0, p.1, p.2))?;
                }
                Ok(())
            },
        )
    }

    /// BN `lua_mutation_callback_actor`.
    pub(crate) fn call_mutation(
        &mut self,
        id: &str,
        field: &str,
        live: Option<&dyn LiveWorld>,
    ) -> Option<Called> {
        self.call_entry(
            "mutation_functions",
            id,
            Some(field),
            live,
            |lua, params| {
                params.raw_set("user", view(lua)?)?;
                params.raw_set("trait_id", character::id_view(lua, id)?)
            },
        )
    }

    /// BN `run_dialogue_callback`: keyed by the topic that the chosen line
    /// leads to. A returned string names another topic.
    pub(crate) fn call_dialogue(
        &mut self,
        topic: &str,
        npc: &str,
        live: Option<&dyn LiveWorld>,
    ) -> Option<Called> {
        self.call_entry("dialogue_functions", topic, None, live, |lua, params| {
            params.raw_set("npc", character::talker(lua, npc)?)?;
            params.raw_set("next_topic", topic)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::mods::lua::events::Calls;

    fn session(script: &str, tables: bool) -> Session {
        let calls = Calls::new(true, move |_| tables);
        Session::for_test("tbl_test", script, calls).expect("a session")
    }

    /// Verify that every table of BN exists on `game`, so a mod that fills
    /// any of them loads.
    #[test]
    fn all_bn_tables_exist() {
        let mut script = String::new();
        for name in BN_TABLES {
            script.push_str(&format!("assert(type(game.{name}) == 'table', '{name}')\n"));
        }
        script.push_str("assert(game.nonexistent_table == nil)\n");
        script.push_str("game.add_hook('on_game_load', function() end)\n");
        session(&script, true);
    }

    /// What: a callback gets a table, keeps its return value and stops at the
    /// instruction budget. How: call one good and one endless entry.
    #[test]
    fn entries_get_parameters_and_contain_budget_overrun() {
        let script = r#"
game.spell_functions.spl = {
    on_try_cast = function(p)
        gdebug.log_info(p.spell.id)
        return false
    end,
    on_cast = function() while true do end end,
}
"#;
        let mut s = session(script, true);
        assert!(s.has_table("spell_functions"));
        assert!(s.call_spell("other", None, None).is_none());
        assert!(s.call_spell("spl", None, None).expect("ran").falsy);
        assert!(s.call_spell("spl", Some((1, 2, 0)), None).is_none());
        assert!(s.call_spell("spl", None, None).is_some());
        let said: Vec<_> = s.messages().iter().map(String::as_str).collect();
        assert_eq!(said[0], "tbl_test: spl");
        assert!(said[1].starts_with("Lua: spell_functions.spl"), "{said:?}");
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
