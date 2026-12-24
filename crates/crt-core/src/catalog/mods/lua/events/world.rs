//! World hooks: missions, weather transitions, explosions, and elevators.
//! Mirrors `src/catalua_hooks.cpp` parameter tables.

use anyhow::{Context, Result};
use mlua::{Lua, Table};

use super::{checked, dispatch, Program, Session, Storage};

fn pos_table(lua: &Lua, pos: (i32, i32, i32)) -> mlua::Result<Table<'_>> {
    let table = lua.create_table()?;
    table.raw_set("x", pos.0)?;
    table.raw_set("y", pos.1)?;
    table.raw_set("z", pos.2)?;
    Ok(table)
}

fn mission_table<'lua>(lua: &'lua Lua, mission_id: &str) -> mlua::Result<Table<'lua>> {
    let table = lua.create_table()?;
    table.raw_set("id", mission_id)?;
    Ok(table)
}

impl Session {
    /// Whether any loaded program registers `on_weather_changed` and the
    /// active wave hears it.
    pub(crate) fn has_weather_changed(&self) -> bool {
        self.calls.hears("on_weather_changed")
            && self
                .programs
                .iter()
                .any(|p| p.hooks.contains("on_weather_changed"))
    }

    fn run_world_hook(
        &mut self,
        name: &'static str,
        build: impl Fn(&Lua, &Table<'_>) -> mlua::Result<()>,
    ) -> Result<()> {
        if !self.calls.hears(name) {
            return Ok(());
        }
        let mut storage = self.storage.clone();
        let mut logs = Vec::new();
        for program in self.programs.iter() {
            if !program.hooks.contains(name) {
                continue;
            }
            let log = run_one(program, &mut storage, name, &build)?;
            logs.extend(
                log.into_iter()
                    .map(|line| format!("{}: {line}", program.id)),
            );
        }
        self.storage = storage;
        for line in logs {
            self.message(line);
        }
        Ok(())
    }

    /// Fire `on_mission_start` with `{ mission_type, mission }`.
    pub(crate) fn emit_mission_start(&mut self, mission_id: &str) -> Result<()> {
        self.run_world_hook("on_mission_start", |lua, params| {
            params.raw_set("mission_type", mission_id)?;
            params.raw_set("mission", mission_table(lua, mission_id)?)?;
            Ok(())
        })
    }

    /// Fire `on_mission_end` with `{ mission_type, mission, success }`.
    pub(crate) fn emit_mission_end(&mut self, mission_id: &str, success: bool) -> Result<()> {
        self.run_world_hook("on_mission_end", |lua, params| {
            params.raw_set("mission_type", mission_id)?;
            params.raw_set("mission", mission_table(lua, mission_id)?)?;
            params.raw_set("success", success)?;
            Ok(())
        })
    }

    /// Fire `on_weather_changed` only when `weather_id` differs from the
    /// previously observed weather id (never on the very first observation).
    pub(crate) fn emit_weather_changed(&mut self, weather_id: &str) -> Result<()> {
        let Some(previous) = self.last_weather.replace(weather_id.to_owned()) else {
            return Ok(());
        };
        if previous == weather_id {
            return Ok(());
        }
        self.run_world_hook("on_weather_changed", |_lua, params| {
            params.raw_set("weather_id", weather_id)?;
            params.raw_set("old_weather_id", previous.as_str())?;
            Ok(())
        })
    }

    /// Fire `on_explosion_start` with `{ pos, damage, radius, fire }`.
    pub(crate) fn emit_explosion_start(
        &mut self,
        pos: (i32, i32, i32),
        damage: i32,
        radius: i32,
        fire: bool,
    ) -> Result<()> {
        self.run_world_hook("on_explosion_start", |lua, params| {
            params.raw_set("pos", pos_table(lua, pos)?)?;
            params.raw_set("damage", damage)?;
            params.raw_set("radius", radius)?;
            params.raw_set("fire", fire)?;
            Ok(())
        })
    }

    /// Fire `on_elevator_try_use` with `{ pos, om_terrain }`. Returns `false`
    /// if any hook returns `allowed = false`.
    #[allow(dead_code)]
    pub(crate) fn emit_elevator_try_use(
        &mut self,
        pos: (i32, i32, i32),
        om_terrain: &str,
    ) -> Result<bool> {
        let name = "on_elevator_try_use";
        if !self.calls.hears(name) {
            return Ok(true);
        }
        let mut allowed = true;
        let mut storage = self.storage.clone();
        let mut logs = Vec::new();
        for program in self.programs.iter() {
            if !program.hooks.contains(name) {
                continue;
            }
            let lua = program.start()?;
            storage.apply(&program.id, &lua)?;
            let log: Table = checked(lua.named_registry_value("crt.log"))?;
            checked(log.clear())?;
            let params = checked(lua.create_table())?;
            checked(params.raw_set("pos", checked(pos_table(&lua, pos))?))?;
            checked(params.raw_set("om_terrain", om_terrain))?;
            checked(dispatch(&lua, name, params.clone()))?;
            if let Ok(Some(flag)) = params.raw_get::<_, Option<bool>>("allowed") {
                if !flag {
                    allowed = false;
                }
            }
            storage.capture(&program.id, &lua)?;
            let lines: Vec<String> = checked(log.sequence_values().collect())?;
            logs.extend(
                lines
                    .into_iter()
                    .map(|line| format!("{}: {line}", program.id)),
            );
        }
        self.storage = storage;
        for line in logs {
            self.message(line);
        }
        Ok(allowed)
    }
}

fn run_one(
    program: &Program,
    storage: &mut Storage,
    name: &'static str,
    build: &impl Fn(&Lua, &Table<'_>) -> mlua::Result<()>,
) -> Result<Vec<String>> {
    let lua = program.start()?;
    storage.apply(&program.id, &lua)?;
    let log: Table = checked(lua.named_registry_value("crt.log"))?;
    checked(log.clear())?;
    let params = checked(lua.create_table())?;
    checked(build(&lua, &params))?;
    checked(dispatch(&lua, name, params)).with_context(|| format!("{} {name}", program.id))?;
    storage.capture(&program.id, &lua)?;
    checked(log.sequence_values().collect())
}
