//! The package may resolve exactly one frozen module. Its small prototype
//! needs only get_mutation_id. Never give the script real metatable access.
use super::{Program, RpgProgress, World, CLASSES, ID, ITEM, STATS};
use mlua::{
    AnyUserData, ChunkMode, Error, Function, Lua, Result, Table, UserData, UserDataMethods, Value,
};
use std::collections::BTreeMap;
#[derive(Clone)]
struct Key(String);
impl UserData for Key {
    fn add_methods<'lua, M: UserDataMethods<'lua, Self>>(m: &mut M) {
        m.add_method("str", |_, k, ()| Ok(k.0.clone()));
        m.add_method("obj", |_, k, ()| Ok(k.clone()));
        m.add_method("name", |_, k, ()| {
            CLASSES
                .iter()
                .find(|(id, _, _)| *id == k.0)
                .map(|(_, name, _)| *name)
                .ok_or_else(|| Error::runtime("unsupported RPG class"))
        });
        m.add_method("desc", |_, _, ()| Ok(""));
    }
}
pub(super) fn install(lua: &Lua, p: &Program) -> Result<()> {
    let g = lua.globals();
    let api: Table = g.raw_get("gapi")?;
    let locale = lua.create_table()?;
    locale.raw_set(
        "gettext",
        lua.create_function(|_, s: String| super::super::skills::text(s))?,
    )?;
    locale.raw_set(
        "vgettext",
        lua.create_function(|_, (one, many, n): (String, String, i32)| {
            super::super::skills::text(if n == 1 { one } else { many })
        })?,
    )?;
    g.raw_set("locale", locale)?;
    for key in ["MutationBranchId", "ItypeId", "SkillId"] {
        let t = lua.create_table()?;
        t.raw_set(
            "new",
            lua.create_function(move |_, s: String| {
                if s.len() > 96
                    || s.is_empty()
                    || !s.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')
                    || key == "ItypeId" && s != ITEM
                    || key == "MutationBranchId" && !s.starts_with("RPG_")
                {
                    return Err(Error::runtime("invalid RPG id"));
                }
                Ok(Key(s))
            })?,
        )?;
        g.raw_set(key, t)?;
    }
    let duration = lua.create_table()?;
    duration.raw_set(
        "from_minutes",
        lua.create_function(|_, n: i32| {
            if n == 5 {
                Ok(300)
            } else {
                Err(Error::runtime("unsupported RPG interval"))
            }
        })?,
    )?;
    g.raw_set("TimeDuration", duration)?;
    api.raw_set(
        "add_on_every_x_hook",
        lua.create_function(|lua, (n, f): (i32, Function)| {
            if n != 300
                || lua
                    .named_registry_value::<Option<Function>>("crt.rpg.timer")?
                    .is_some()
            {
                return Err(Error::runtime("invalid RPG timer"));
            }
            lua.set_named_registry_value("crt.rpg.timer", f)
        })?,
    )?;
    let source = |name: &str| {
        p.scripts
            .iter()
            .find(|(path, _)| *path == name)
            .map(|(_, s)| s.as_str())
            .ok_or_else(|| Error::runtime("missing RPG module"))
    };
    let load = |name: &str| {
        Ok::<_, Error>(
            lua.load(source(name)?)
                .set_name(format!("{ID}/{name}"))
                .set_mode(ChunkMode::Text),
        )
    };
    load("preload.lua")?.exec()?;
    g.raw_set(
        "setmetatable",
        lua.create_function(|_, (obj, proto): (Table, Table)| {
            let index: Table = proto.raw_get("__index")?;
            if index != proto || obj.clone().pairs::<Value, Value>().next().is_some() {
                return Err(Error::runtime("invalid RPG prototype"));
            }
            obj.raw_set(
                "get_mutation_id",
                proto.raw_get::<_, Function>("get_mutation_id")?,
            )?;
            Ok(obj)
        })?,
    )?;
    let module = load("rpg_mutations.lua")?.eval::<Table>()?;
    g.raw_set("setmetatable", Value::Nil)?;
    let defs: Table = module.raw_get("MUTATIONS")?;
    for (id, _, _) in CLASSES {
        let row: Table = defs.raw_get(id)?;
        if row.raw_get::<_, String>("id")? != id
            || row.raw_get::<_, String>("type")? != "class"
            || row.raw_get::<_, bool>("is_prestige")?
        {
            return Err(Error::runtime("invalid base class"));
        }
    }
    lua.set_named_registry_value("crt.rpg.defs", defs)?;
    lua.set_named_registry_value("crt.rpg.module", module)?;
    g.raw_set(
        "require",
        lua.create_function(|lua, id: String| {
            if id != "rpg_mutations" {
                return Err(Error::runtime("unknown RPG module"));
            }
            lua.named_registry_value::<Table>("crt.rpg.module")
        })?,
    )?;
    load("main.lua")?.exec()?;
    g.raw_set("require", Value::Nil)?;
    Ok(())
}

pub(super) struct Victim(pub(super) u16);
impl UserData for Victim {
    fn add_methods<'lua, M: UserDataMethods<'lua, Self>>(m: &mut M) {
        m.add_method("get_hp_max", |_, v, ()| Ok(v.0));
    }
}
pub(super) struct Player {
    pub(super) values: BTreeMap<String, String>,
    pub(super) class: Option<String>,
    pub(super) bonus: [u8; 5],
    pub(super) grant: bool,
    pub(super) stamina: u32,
    base: [u8; 4],
    has: bool,
    skills: BTreeMap<String, u8>,
}
impl UserData for Player {
    fn add_methods<'lua, M: UserDataMethods<'lua, Self>>(m: &mut M) {
        m.add_method("is_avatar", |_, _, ()| Ok(true));
        m.add_method("as_character", |lua, _, ()| {
            lua.named_registry_value::<AnyUserData>("crt.avatar")
        });
        m.add_method("get_name", |_, _, ()| Ok("survivor"));
        m.add_method("reset", |_, _, ()| Ok(()));
        m.add_method("get_value", |_, p, k: String| {
            Ok(p.values.get(&k).cloned().unwrap_or_default())
        });
        m.add_method_mut("set_value", |_, p, (k, s): (String, String)| {
            if !k.starts_with("rpg_")
                || k.len() > 32
                || s.len() > 40
                || p.values.len() >= 11 && !p.values.contains_key(&k)
            {
                return Err(Error::runtime("invalid RPG field"));
            }
            p.values.insert(k, s);
            Ok(())
        });
        m.add_method(
            "has_item_with_id",
            |_, p, (key, all): (AnyUserData, bool)| {
                if key.borrow::<Key>()?.0 != ITEM || !all {
                    return Err(Error::runtime("invalid interface query"));
                }
                Ok(p.has)
            },
        );
        m.add_method_mut("add_item_with_id", |_, p, (key, n): (AnyUserData, u8)| {
            if p.has || p.grant || n != 1 || key.borrow::<Key>()?.0 != ITEM {
                return Err(Error::runtime("invalid interface grant"));
            }
            p.grant = true;
            Ok(())
        });
        m.add_method("has_trait", |_, p, key: AnyUserData| {
            Ok(p.class.as_ref() == Some(&key.borrow::<Key>()?.0))
        });
        m.add_method_mut("set_mutation", |_, p, key: AnyUserData| {
            let id = &key.borrow::<Key>()?.0;
            if p.class.is_some() || !CLASSES.iter().any(|(k, _, _)| k == id) {
                return Err(Error::runtime("invalid RPG class"));
            }
            p.class = Some(id.clone());
            Ok(())
        });
        m.add_method("get_skill_level", |_, p, key: AnyUserData| {
            Ok(*p.skills.get(&key.borrow::<Key>()?.0).unwrap_or(&0))
        });
        for (i, name) in STATS.into_iter().enumerate() {
            m.add_method(format!("get_{name}"), move |_, p, ()| {
                Ok(p.base[i] + p.bonus[i])
            });
            m.add_method(format!("get_{name}_base"), move |_, p, ()| Ok(p.base[i]));
        }
        for (i, name) in STATS.into_iter().chain(["speed"]).enumerate() {
            m.add_method_mut(format!("mod_{name}_bonus"), move |_, p, n: u8| {
                p.bonus[i] = p.bonus[i]
                    .checked_add(n)
                    .filter(|&b| b <= 60)
                    .ok_or_else(|| Error::runtime("invalid RPG bonus"))?;
                Ok(())
            });
        }
        m.add_method_mut("mod_stamina", |_, p, n: u32| {
            if p.stamina != 0 || n > 6000 {
                return Err(Error::runtime("invalid stamina bonus"));
            }
            p.stamina = n;
            Ok(())
        });
    }
}
pub(super) fn avatar(
    lua: &Lua,
    r: &RpgProgress,
    world: Option<&World>,
    new: bool,
    has: bool,
) -> Result<()> {
    let log: Table = lua.named_registry_value("crt.log")?;
    log.clear()?;
    lua.set_named_registry_value(
        "crt.avatar",
        Player {
            values: if new { BTreeMap::new() } else { r.fields() },
            class: r.class.clone(),
            bonus: r.bonus,
            base: r.base,
            skills: world
                .and_then(World::training)
                .map(|t| t.skills.clone())
                .unwrap_or_default(),
            grant: false,
            has,
            stamina: 0,
        },
    )?;
    let api: Table = lua.globals().raw_get("gapi")?;
    api.raw_set(
        "get_avatar",
        lua.create_function(|lua, ()| lua.named_registry_value::<AnyUserData>("crt.avatar"))?,
    )?;
    api.raw_set(
        "get_all_npcs",
        lua.create_function(|lua, ()| lua.create_table())?,
    )
}
