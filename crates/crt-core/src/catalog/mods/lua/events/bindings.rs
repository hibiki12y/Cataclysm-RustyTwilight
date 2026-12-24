use super::{storage::Tripoint, Event};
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
    Ok(())
}

struct MonsterType(String, Option<(i32, i32)>);
impl UserData for MonsterType {
    fn add_methods<'lua, M: UserDataMethods<'lua, Self>>(m: &mut M) {
        m.add_method("str", |_, id, ()| Ok(id.0.clone()));
        m.add_method("obj", |lua, id, ()| {
            let (difficulty, base) =
                id.1.ok_or_else(|| Error::runtime("monster type details unavailable"))?;
            let obj = lua.create_table()?;
            obj.raw_set("difficulty", difficulty)?;
            obj.raw_set("difficulty_base", base)?;
            Ok(obj)
        });
    }
}
pub(super) struct Monster(pub(super) String, pub(super) Option<(i32, i32)>);
impl UserData for Monster {
    fn add_methods<'lua, M: UserDataMethods<'lua, Self>>(m: &mut M) {
        m.add_method("get_type", |_, mon, ()| {
            Ok(MonsterType(mon.0.clone(), mon.1))
        });
        m.add_method("is_avatar", |_, _, ()| Ok(false));
        m.add_method("is_hallucination", |_, _, ()| Ok(false));
    }
}
pub(super) struct Avatar(pub(super) bool);
impl UserData for Avatar {
    fn add_methods<'lua, M: UserDataMethods<'lua, Self>>(m: &mut M) {
        m.add_method("is_avatar", |_, a, ()| Ok(a.0));
        m.add_method("as_character", |_, a, ()| Ok(Avatar(a.0)));
        m.add_method("get_value", |lua, a, key: String| {
            if !a.0 {
                return Err(Error::runtime("unsupported NPC values"));
            }
            super::skills::get_value(lua, &key)
        });
        m.add_method("set_value", |lua, a, (key, text): (String, String)| {
            if !a.0 || key.is_empty() || key.len() > 128 || text.len() > 2048 {
                return Err(Error::runtime("invalid character value"));
            }
            let table: Table = lua.named_registry_value("crt.values")?;
            table.raw_set(key, text)
        });
    }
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
            let mon = lua.create_userdata(Monster(id.to_owned(), None))?;
            params.raw_set("monster", mon.clone())?;
            params.raw_set("creature", mon)?;
        }
        Event::Npc(name, _) => {
            let npc = lua.create_table()?;
            npc.raw_set("name", name)?;
            params.raw_set("creature", npc.clone())?;
            params.raw_set("npc", npc)?;
        }
        Event::Killed(id, difficulty, base) => {
            params.raw_set("killer", Avatar(true))?;
            params.raw_set("mon", Monster(id.to_owned(), Some((difficulty, base))))?;
        }
        Event::NpcKilled => {
            params.raw_set("killer", Avatar(true))?;
            params.raw_set("char", Avatar(false))?;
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
            params.raw_set("player", Avatar(true))?;
            params.raw_set("pos", Tripoint(x, y, z))?;
            params.raw_set("om_terrain", om_terrain)?;
        }
        Event::Save(_) | Event::Load(_) => {}
        Event::Character(event) => super::character::parameters(lua, event, params)?,
    }
    Ok(None)
}
