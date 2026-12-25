use super::{handle, storage::Tripoint, Event, Handle};
use mlua::{AnyUserData, Error, Function, Lua, Result, Table, UserData, UserDataMethods};
use std::collections::{BTreeMap, BTreeSet};

pub(in crate::catalog::mods::lua) fn install(lua: &Lua) -> Result<()> {
    let globals = lua.globals();
    let tripoint = lua.create_table()?;
    tripoint.raw_set(
        "new",
        lua.create_function(|_, (x, y, z): (i32, i32, i32)| Ok(Tripoint(x, y, z)))?,
    )?;
    globals.raw_set("Tripoint", tripoint)?;
    let debug: Table = globals.raw_get("gdebug")?;
    let log: Function = debug.raw_get("log_info")?;
    globals.raw_set("print", log)?;
    let kinds = lua.create_table()?;
    for kind in ["mixed", "info", "warning", "good", "bad"] {
        kinds.raw_set(kind, kind)?;
    }
    globals.raw_set("MsgType", kinds)?;
    let api = lua.create_table()?;
    api.raw_set(
        "add_msg",
        lua.create_function(|lua, (kind, text): (String, Option<String>)| {
            let (kind, text) = if let Some(text) = text {
                (kind, text)
            } else {
                ("info".into(), kind)
            };
            if !matches!(kind.as_str(), "mixed" | "info" | "warning" | "good" | "bad")
                || text.len() > 512
                || text.chars().any(char::is_control)
            {
                return Err(Error::runtime("invalid Lua message"));
            }
            let log: Table = lua.named_registry_value("crt.log")?;
            if log.raw_len() >= 64 {
                return Err(Error::runtime("too many Lua messages"));
            }
            log.raw_push(format!("[{kind}] {text}"))
        })?,
    )?;
    globals.raw_set("gapi", api)?;
    handle::install(lua)
}

struct Vehicle(u32);
impl UserData for Vehicle {}
pub(super) struct Map {
    vehicles: BTreeSet<u32>,
    pub(super) replacements: BTreeMap<u32, String>,
}
impl UserData for Map {
    fn add_methods<'lua, M: UserDataMethods<'lua, Self>>(m: &mut M) {
        m.add_method("get_vehicles", |lua, map, ()| {
            lua.create_sequence_from(map.vehicles.iter().copied().map(Vehicle))
        });
        m.add_method_mut(
            "replace_vehicle",
            |_, map, (obj, id, options): (AnyUserData, String, Table)| {
                let actor = obj.borrow::<Vehicle>()?.0;
                let status: i32 = options.raw_get("status")?;
                let locks: mlua::Value = options.raw_get("locks")?;
                if status != 0
                    || !matches!(locks, mlua::Value::Boolean(false))
                    || !map.vehicles.contains(&actor)
                    || id.is_empty()
                    || id.len() > 128
                {
                    return Err(Error::runtime("invalid map vehicle replacement"));
                }
                for key in options.pairs::<String, mlua::Value>() {
                    if !matches!(key?.0.as_str(), "status" | "locks") {
                        return Err(Error::runtime("unsupported replacement option"));
                    }
                }
                map.replacements.insert(actor, id);
                Ok(Vehicle(actor))
            },
        );
    }
}

pub(super) fn parameters<'a>(
    lua: &'a Lua,
    event: Event<'_>,
    params: &Table<'a>,
) -> Result<Option<AnyUserData<'a>>> {
    match event {
        Event::Monster(id, _) => {
            let mon = lua.create_userdata(Handle::monster(id, None))?;
            params.raw_set("monster", mon.clone())?;
            params.raw_set("creature", mon)?;
        }
        Event::Npc(name, _) => {
            let npc = lua.create_userdata(Handle::npc(name))?;
            params.raw_set("creature", npc.clone())?;
            params.raw_set("npc", npc)?;
        }
        Event::Killed(id, difficulty, base) => {
            params.raw_set("killer", Handle::avatar())?;
            params.raw_set("mon", Handle::monster(id, Some((difficulty, base))))?;
        }
        Event::NpcKilled => {
            params.raw_set("killer", Handle::avatar())?;
            params.raw_set("char", Handle::npc(""))?;
        }
        Event::Map(ids) => {
            let map = lua.create_userdata(Map {
                vehicles: ids.iter().copied().collect(),
                replacements: BTreeMap::new(),
            })?;
            params.raw_set("map", map.clone())?;
            return Ok(Some(map));
        }
        Event::Creature(creature) => {
            super::creature::parameters(lua, creature, params)?;
        }
        Event::Elevator((x, y, z), om_terrain) => {
            params.raw_set("player", Handle::avatar())?;
            params.raw_set("pos", Tripoint(x, y, z))?;
            params.raw_set("om_terrain", om_terrain)?;
        }
        Event::Save(_) | Event::Load(_) => {}
        Event::Character(event) => super::character::parameters(lua, event, params)?,
    }
    Ok(None)
}
