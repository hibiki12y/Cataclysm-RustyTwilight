//! The package may resolve exactly one frozen module. Its small prototype
//! needs only get_mutation_id. Never give the script real metatable access.
use super::{
    classes::{rows, PRESTIGE},
    Program, RpgProgress, World, CLASSES, ID, ITEM, STATS,
};
use mlua::{
    AnyUserData, ChunkMode, Error, Function, Lua, Result, Table, UserData, UserDataMethods, Value,
};
use std::collections::{BTreeMap, BTreeSet};
#[derive(Clone)]
struct Key(String);
impl UserData for Key {
    fn add_methods<'lua, M: UserDataMethods<'lua, Self>>(m: &mut M) {
        m.add_method("str", |_, k, ()| Ok(k.0.clone()));
        m.add_method("obj", |_, k, ()| Ok(k.clone()));
        m.add_method("name", |lua, k, ()| {
            if k.0.starts_with("RPG_TRAIT_") {
                return trait_label(lua, &k.0).map(|(name, _)| name);
            }
            CLASSES
                .iter()
                .chain(&PRESTIGE)
                .find(|(id, _, _)| *id == k.0)
                .map(|(_, name, _)| name.to_string())
                .ok_or_else(|| Error::runtime("unsupported RPG class"))
        });
        m.add_method("desc", |lua, k, ()| {
            if k.0.starts_with("RPG_TRAIT_") {
                return trait_label(lua, &k.0).map(|(_, desc)| desc);
            }
            Ok(String::new())
        });
    }
}
fn trait_label(lua: &Lua, id: &str) -> Result<(String, String)> {
    let avatar: AnyUserData = lua.named_registry_value("crt.avatar")?;
    let user = avatar.borrow::<Player>()?;
    user.labels
        .get(id)
        .cloned()
        .ok_or_else(|| Error::runtime("unknown RPG trait"))
}

fn labels(
    lua: &Lua,
    world: Option<&World>,
    r: &RpgProgress,
) -> Result<BTreeMap<String, (String, String)>> {
    let mut labels = BTreeMap::new();
    let Some(world) = world.filter(|_| r.traits.is_some()) else {
        return Ok(labels);
    };
    let defs: Table = lua.named_registry_value("crt.rpg.defs")?;
    for pair in defs.pairs::<String, Table>() {
        let (id, row) = pair?;
        if row.raw_get::<_, String>("type")? != "trait" {
            continue;
        }
        let (name, desc) = world
            .map()
            .catalog()
            .mutation(&id)
            .and_then(|m| m.rpg_label.as_ref())
            .ok_or_else(|| Error::runtime("missing RPG trait definition"))?;
        if row.raw_get::<_, String>("id")? != id
            || !name.starts_with('[')
            || !name.ends_with(']')
            || desc.is_empty()
        {
            return Err(Error::runtime("invalid RPG trait label"));
        }
        labels.insert(id, (name.clone(), desc.clone()));
    }
    if !(1..=62).contains(&labels.len()) {
        return Err(Error::runtime("invalid RPG trait list"));
    }
    Ok(labels)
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
    for key in ["MutationBranchId", "ItypeId", "SkillId", "EffectTypeId"] {
        let t = lua.create_table()?;
        t.raw_set(
            "new",
            lua.create_function(move |_, s: String| {
                if s.len() > 96
                    || s.is_empty()
                    || !s.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')
                    || key == "ItypeId" && s != ITEM
                    || key == "EffectTypeId" && s != "damaged_soul"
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
    duration.raw_set(
        "from_hours",
        lua.create_function(|_, n: u32| {
            if n != 72 {
                return Err(Error::runtime("unsupported effect duration"));
            }
            Ok(super::SOUL_SECONDS)
        })?,
    )?;
    g.raw_set("TimeDuration", duration)?;
    let energy = lua.create_table()?;
    energy.raw_set(
        "from_joule",
        lua.create_function(|_, n: u32| {
            if n > 80_000 {
                return Err(Error::runtime("invalid RPG energy"));
            }
            Ok(n)
        })?,
    )?;
    g.raw_set("Energy", energy)?;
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
    for (id, _, i) in PRESTIGE {
        let row: Table = defs.raw_get(id)?;
        if row.raw_get::<_, String>("id")? != id
            || row.raw_get::<_, String>("type")? != "class"
            || !row.raw_get::<_, bool>("is_prestige")?
            || row.raw_get::<_, String>("base_class")? != CLASSES[i].0
        {
            return Err(Error::runtime("invalid prestige class"));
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
    pub(super) labels: BTreeMap<String, (String, String)>,
    pub(super) traits: BTreeSet<String>,
    pub(super) removed_traits: BTreeSet<String>,
    pub(super) bonus: [u8; 5],
    pub(super) grant: bool,
    pub(super) stamina: u32,
    pub(super) power_j: u32,
    pub(super) radiation: u16,
    pub(super) health: u8,
    pub(super) heal: u16,
    pub(super) extended: bool,
    pub(super) scaling_enabled: bool,
    pub(super) can_abandon: bool,
    pub(super) abandoned: bool,
    damaged_soul: bool,
    pub(super) removed: Option<String>,
    id: u32,
    ally: bool,
    pub(super) thirst: i32,
    pub(super) relief: i32,
    base: [u8; 4],
    has: bool,
    skills: BTreeMap<String, u8>,
}
impl UserData for Player {
    fn add_methods<'lua, M: UserDataMethods<'lua, Self>>(m: &mut M) {
        m.add_method("is_avatar", |_, p, ()| Ok(p.id == 0));
        m.add_method("is_npc", |_, p, ()| Ok(p.id != 0));
        m.add_method("is_player_ally", |_, p, ()| Ok(p.ally));
        m.add_method("getID", |_, p, ()| Ok(p.id));
        m.add_method("as_npc", |lua, p, ()| npc(lua, p.id));
        m.add_method("as_character", |lua, p, ()| {
            if p.id == 0 {
                lua.named_registry_value::<AnyUserData>("crt.avatar")
            } else {
                npc(lua, p.id)
            }
        });
        m.add_method("get_thirst", |_, p, ()| Ok(p.thirst));
        m.add_method_mut("mod_thirst", |_, p, n: i32| {
            if p.id != 0 || p.relief != 0 || !(-8..=0).contains(&n) {
                return Err(Error::runtime("invalid RPG thirst change"));
            }
            p.relief = n;
            Ok(())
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
            let id = &key.borrow::<Key>()?.0;
            Ok(p.class.as_ref() == Some(id) || p.traits.contains(id))
        });
        m.add_method_mut(
            "remove_mutation",
            |_, p, (key, force): (AnyUserData, bool)| {
                let id = &key.borrow::<Key>()?.0;
                if p.id == 0 && force && p.labels.contains_key(id) && p.traits.remove(id) {
                    p.removed_traits.insert(id.clone());
                    return Ok(());
                }
                if !p.extended
                    || p.id != 0
                    || !force
                    || p.removed.is_some()
                    || p.class.as_ref() != Some(&key.borrow::<Key>()?.0)
                {
                    return Err(Error::runtime("invalid RPG class removal"));
                }
                p.removed = p.class.take();
                Ok(())
            },
        );
        m.add_method_mut("add_effect", |_, p, (id, seconds): (AnyUserData, u32)| {
            if !p.can_abandon
                || p.abandoned
                || !((p.class.is_none() && p.removed.is_some())
                    || (p.traits.is_empty() && !p.removed_traits.is_empty()))
                || id.borrow::<Key>()?.0 != "damaged_soul"
                || seconds != super::SOUL_SECONDS
            {
                return Err(Error::runtime("invalid RPG class penalty"));
            }
            p.abandoned = true;
            p.damaged_soul = true;
            Ok(())
        });
        m.add_method_mut("set_mutation", |_, p, key: AnyUserData| {
            let id = &key.borrow::<Key>()?.0;
            if p.id == 0 && p.labels.contains_key(id) && p.traits.insert(id.clone()) {
                return Ok(());
            }
            if p.id != 0
                || p.class.is_some()
                || !rows(p.removed.as_deref(), p.extended)
                    .iter()
                    .any(|(k, _, _)| k == id)
            {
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
                let value = p.base[i] + p.bonus[i];
                Ok(if p.damaged_soul {
                    value.saturating_sub(4).max(1)
                } else {
                    value
                })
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
        m.add_method_mut("mod_power_level", |_, p, n: u32| {
            if p.id != 0 || p.power_j != 0 || n > 80_000 {
                return Err(Error::runtime("invalid RPG charge"));
            }
            p.power_j = n;
            Ok(())
        });
        m.add_method_mut("mod_rad", |_, p, n: i32| {
            if p.id != 0 || p.radiation != 0 || !(-20..=0).contains(&n) {
                return Err(Error::runtime("invalid radiation change"));
            }
            p.radiation = (-n) as u16;
            Ok(())
        });
        m.add_method_mut("mod_healthy_mod", |_, p, (n, cap): (f64, i32)| {
            if p.id != 0 || p.health != 0 || cap != 100 || !(0.0..=0.8).contains(&n) {
                return Err(Error::runtime("invalid health change"));
            }
            p.health = (100. * n).round() as u8;
            Ok(())
        });
        m.add_method_mut("healall", |_, p, n: u16| {
            if p.id != 0 || p.heal != 0 || n == 0 || !p.traits.contains("RPG_TRAIT_VAMPIRIC") {
                return Err(Error::runtime("invalid heal on kill"));
            }
            p.heal = n;
            Ok(())
        });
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
    super::super::clear_list(&log)?;
    lua.set_named_registry_value(
        "crt.avatar",
        Player {
            values: if new { BTreeMap::new() } else { r.fields() },
            class: r.class.clone(),
            labels: labels(lua, world, r)?,
            traits: r.selected_traits().map(str::to_owned).collect(),
            removed_traits: Default::default(),
            bonus: r.bonus,
            base: r.base,
            skills: world
                .and_then(World::training)
                .map(|t| t.skills.clone())
                .unwrap_or_default(),
            grant: false,
            has,
            stamina: 0,
            power_j: 0,
            radiation: 0,
            health: 0,
            heal: 0,
            extended: r.shared_kills.is_some(),
            scaling_enabled: r.level_scaling.is_some(),
            can_abandon: r.shared_kills.is_some()
                && world.is_some_and(|w| w.map().catalog().damaged_soul),
            abandoned: false,
            damaged_soul: r.damaged_soul_until.is_some(),
            removed: None,
            id: 0,
            ally: false,
            thirst: 0,
            relief: 0,
        },
    )?;
    let api: Table = lua.globals().raw_get("gapi")?;
    api.raw_set(
        "get_avatar",
        lua.create_function(|lua, ()| lua.named_registry_value::<AnyUserData>("crt.avatar"))?,
    )?;
    lua.set_named_registry_value("crt.rpg.party", lua.create_table()?)?;
    lua.set_named_registry_value("crt.rpg.npcs", lua.create_table()?)?;
    api.raw_set(
        "get_all_npcs",
        lua.create_function(|lua, ()| lua.named_registry_value::<Table>("crt.rpg.party"))?,
    )
}

pub(super) fn npc(lua: &Lua, id: u32) -> Result<AnyUserData<'_>> {
    let npcs: Table = lua.named_registry_value("crt.rpg.npcs")?;
    npcs.raw_get(id)
}

pub(super) fn project_npc<'a>(
    lua: &'a Lua,
    id: u32,
    ally: bool,
    has: bool,
    r: &RpgProgress,
) -> Result<AnyUserData<'a>> {
    let npcs: Table = lua.named_registry_value("crt.rpg.npcs")?;
    let party: Table = lua.named_registry_value("crt.rpg.party")?;
    let handle = lua.create_userdata(Player {
        id,
        ally,
        has,
        values: r.fields(),
        class: None,
        labels: Default::default(),
        traits: Default::default(),
        removed_traits: Default::default(),
        bonus: [0; 5],
        grant: false,
        stamina: 0,
        power_j: 0,
        radiation: 0,
        health: 0,
        heal: 0,
        extended: true,
        scaling_enabled: false,
        can_abandon: false,
        abandoned: false,
        damaged_soul: false,
        removed: None,
        base: [0; 4],
        skills: BTreeMap::new(),
        thirst: 0,
        relief: 0,
    })?;
    npcs.raw_set(id, handle.clone())?;
    party.raw_push(handle.clone())?;
    Ok(handle)
}
