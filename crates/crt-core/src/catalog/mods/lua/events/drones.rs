//! Frozen example modules with one in-memory remote transaction. The script
//! only sees the debug robots in range and at most one valid spawn request.
mod turn;
use super::{
    checked, devices::messages, item_use, storage::Tripoint, AiState, LuaMenu, Program, Session,
};
use crate::{Point, World};
use anyhow::{ensure, Context, Result};
use mlua::{AnyUserData, ChunkMode, Error, Function, Lua, Table, UserData, UserDataMethods};
use std::collections::BTreeMap;
pub(crate) use turn::DroneOrder;

pub(in crate::catalog::mods::lua) const ID: &str = "lua_ai_attitude_debug";
pub(super) const ACTIONS: [&str; 2] = ["LUA_AI_DEBUG_REMOTE", "LUA_AI_DEBUG_SELECTOR"];
const DRONE: &str = "mon_lua_ai_debug";
const MODES: [&str; 3] = ["attack", "follow", "ignore"];
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct DroneBirth {
    pub slot: usize,
    pub time: u64,
    pub remote: u64,
    pub at: Point,
}
impl Program {
    pub(in crate::catalog::mods::lua) fn drone_mod(&self) -> bool {
        self.id == ID
    }
}
/// The original preload calls require("main"). Load dependencies from frozen
/// bytes in topological order and expose no filesystem-backed searchers.
pub(in crate::catalog::mods::lua) fn start(lua: &Lua, p: &Program) -> Result<()> {
    ensure!(p.scripts.len() == 4, "unexpected debug script list");
    let globals = lua.globals();
    let modules = checked(lua.create_table())?;
    checked(lua.set_named_registry_value("crt.modules", modules.clone()))?;
    checked(globals.raw_set(
        "require",
        checked(lua.create_function(|lua, id: String| {
            let modules: Table = lua.named_registry_value("crt.modules")?;
            modules.raw_get::<_, Table>(id)
        }))?,
    ))?;
    let attitudes: Table = checked(globals.raw_get("MonsterAttitude"))?;
    checked(attitudes.raw_set("MATT_FOLLOW", "MATT_FOLLOW"))?;
    for (ty, expected) in [("EffectTypeId", "hit_by_player"), ("MonsterTypeId", DRONE)] {
        let t = checked(lua.create_table())?;
        checked(t.raw_set(
            "new",
            checked(lua.create_function(move |_, id: String| {
                if id != expected {
                    return Err(Error::runtime("invalid debug id"));
                }
                Ok(id)
            }))?,
        ))?;
        checked(globals.raw_set(ty, t))?;
    }
    let coord: Table = checked(globals.raw_get("Tripoint"))?;
    for name in ["TripointBubMs", "TripointAbsMs"] {
        checked(globals.raw_set(name, coord.clone()))?;
    }
    for (file, key) in [
        ("lib/utils.lua", "lib.utils"),
        ("ai_behaviors.lua", "ai_behaviors"),
        ("main.lua", "main"),
        ("preload.lua", ""),
    ] {
        let src = &p
            .scripts
            .iter()
            .find(|(path, _)| *path == file)
            .context("missing Lua AI script")?
            .1;
        let chunk = lua
            .load(src)
            .set_mode(ChunkMode::Text)
            .set_name(format!("{ID}/{file}"));
        if key.is_empty() {
            checked(chunk.exec())?;
        } else {
            checked(modules.raw_set(key, checked(chunk.eval::<Table>())?))?;
        }
    }
    Ok(())
}
fn anchor(s: &str) -> Option<(Point, i8)> {
    let mut v = s.split(',');
    let x = v.next()?.parse().ok()?;
    let y = v.next()?.parse().ok()?;
    let z = v.next()?.parse().ok()?;
    (v.next().is_none() && s == format!("{x},{y},{z}")).then_some((Point { x, y }, z))
}
impl AiState {
    pub(crate) fn validate_dance_anchor(&self, map: &crate::Map) -> Result<()> {
        if let Some(value) = self.value("lua_dance_anchor_abs") {
            let (pt, z) = anchor(value).context("invalid dance anchor")?;
            ensure!(
                map.at(pt).is_some() && z == map.elevation(),
                "dance anchor outside zone"
            );
        }
        Ok(())
    }
}
pub(super) fn validate_actor(fields: &BTreeMap<String, String>, action: &str) -> Result<()> {
    for (name, s) in fields {
        let ok = match action {
            "lua_ai_debug_seek" => match name.as_str() {
                "lua_ai_mode" => MODES.contains(&s.as_str()),
                "lua_ai_fetch_target"
                | "lua_ai_fetch_item"
                | "lua_ai_drop_target"
                | "lua_ai_attack_target"
                | "lua_ai_mine_center" => s.is_empty(),
                "lua_ai_remote" => s == "0",
                "lua_ai_mine_idx" => matches!(s.as_str(), "" | "1"),
                _ => false,
            },
            "lua_ai_dance" => match name.as_str() {
                "lua_dance_index" => {
                    matches!(s.as_str(), "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8")
                }
                "lua_dance_angry" => s == "1",
                "lua_dance_anchor_abs" => anchor(s).is_some(),
                _ => false,
            },
            _ => true,
        };
        ensure!(ok, "invalid debug actor state")
    }
    Ok(())
}
#[derive(Clone, Copy)]
struct Avatar(Tripoint);
impl UserData for Avatar {
    fn add_methods<'lua, M: UserDataMethods<'lua, Self>>(m: &mut M) {
        m.add_method("get_pos_ms", |_, v, ()| Ok(v.0));
        m.add_method("is_avatar", |_, _, ()| Ok(true));
        m.add_method("is_npc", |_, _, ()| Ok(false));
    }
}
fn api(lua: &Lua, origin: Tripoint) -> mlua::Result<Table<'_>> {
    let t: Table = lua.globals().raw_get("gapi")?;
    lua.set_named_registry_value("crt.avatar", Avatar(origin))?;
    t.raw_set(
        "get_avatar",
        lua.create_function(|lua, ()| lua.named_registry_value::<AnyUserData>("crt.avatar"))?,
    )?;
    t.raw_set(
        "get_map",
        lua.create_function(|lua, ()| lua.named_registry_value::<AnyUserData>("crt.map"))?,
    )?;
    let log: Table = lua.named_registry_value("crt.log")?;
    super::clear_list(&log)?;
    Ok(t)
}
struct Id;
impl UserData for Id {
    fn add_methods<'lua, M: UserDataMethods<'lua, Self>>(m: &mut M) {
        m.add_method("str", |_, _, ()| Ok(DRONE));
    }
}
struct Robot(AiState);
impl UserData for Robot {
    fn add_methods<'lua, M: UserDataMethods<'lua, Self>>(m: &mut M) {
        m.add_method("get_type", |_, _, ()| Ok(Id));
        m.add_method("name", |_, _, _: i32| Ok("Lua debug drone"));
        m.add_method_mut("set_value", |_, v, (k, s): (String, String)| {
            if k.len() > 64 || s.len() > 32 || v.0.values.len() > 16 {
                return Err(Error::runtime("excess debug values"));
            }
            v.0.values.insert(k, s);
            Ok(())
        });
    }
}
struct Area(Tripoint, Vec<Tripoint>);
impl UserData for Area {
    fn add_methods<'lua, M: UserDataMethods<'lua, Self>>(m: &mut M) {
        m.add_method("points_in_radius", |lua, v, (p, r): (AnyUserData, i32)| {
            if r != 15 || *p.borrow::<Tripoint>()? != v.0 {
                return Err(Error::runtime("invalid debug range"));
            }
            lua.create_sequence_from(v.1.iter().copied())
        });
    }
}
pub(crate) struct DroneEdit {
    pub menu: Option<LuaMenu>,
    pub nearby: Vec<(usize, AiState)>,
    pub spawn: Option<AiState>,
}
impl Session {
    pub(crate) fn has_drones(&self) -> bool {
        self.programs.iter().any(Program::drone_mod)
    }
    pub(crate) fn drone_use(
        &mut self,
        w: &World,
        action: &str,
        choices: &[i32],
        open: bool,
    ) -> Result<DroneEdit> {
        ensure!(
            choices.len() <= 1 && choices.iter().all(|n| (1..=3).contains(n)),
            "unsupported drone mode"
        );
        let p = self
            .programs
            .iter()
            .find(|p| p.drone_mod())
            .context("debug drones disabled")?;
        let lua = p.start()?;
        self.storage.apply(ID, &lua)?;
        checked(item_use::install_menu(&lua, choices))?;
        let origin = Tripoint::new(w.player(), w.map().elevation());
        let g = checked(api(&lua, origin))?;
        let mut positions = vec![];
        let robots = checked(lua.create_table())?;
        let mut handles = vec![];
        for (index, m) in w
            .monsters()
            .iter()
            .enumerate()
            .filter(|(_, m)| m.kind.id() == DRONE)
        {
            let pt = Tripoint::new(m.position, w.map().elevation());
            if pt.distance(origin) > 15 {
                continue;
            }
            let bot = checked(lua.create_userdata(Robot(AiState::default())))?;
            checked(robots.raw_set(i64::from(pt.0) * 65536 + i64::from(pt.1), bot.clone()))?;
            positions.push(pt);
            handles.push((index, bot));
            ensure!(positions.len() <= 128, "excess nearby drones");
        }
        checked(lua.set_named_registry_value("crt.robots", robots))?;
        checked(lua.set_named_registry_value("crt.map", Area(origin, positions)))?;
        checked(g.raw_set(
            "look_around",
            checked(lua.create_function(|_, ()| Ok(mlua::Value::Nil)))?,
        ))?;
        checked(g.raw_set(
            "get_monster_at",
            checked(lua.create_function(|lua, (p, _): (AnyUserData, bool)| {
                let p = p.borrow::<Tripoint>()?;
                let robots: Table = lua.named_registry_value("crt.robots")?;
                robots.raw_get::<_, Option<AnyUserData>>(i64::from(p.0) * 65536 + i64::from(p.1))
            }))?,
        ))?;
        let request = action == ACTIONS[0] && open;
        checked(g.raw_set(
            "place_monster_around",
            checked(
                lua.create_function(move |lua, (id, pt, r): (String, AnyUserData, u8)| {
                    if id != DRONE
                        || *pt.borrow::<Tripoint>()? != origin
                        || r != 1
                        || lua
                            .named_registry_value::<Option<AnyUserData>>("crt.spawn")?
                            .is_some()
                    {
                        return Err(Error::runtime("invalid debug spawn"));
                    }
                    if !request {
                        return Ok(None);
                    }
                    let bot = lua.create_userdata(Robot(AiState::default()))?;
                    lua.set_named_registry_value("crt.spawn", bot.clone())?;
                    Ok(Some(bot))
                }),
            )?,
        ))?;
        let actions: Table = checked(lua.named_registry_value("crt.iuse"))?;
        let f: Function = checked(actions.raw_get(action))?;
        ensure!(checked(f.call::<_, i32>(()))? == 0, "invalid drone cost");
        let asked: Table = checked(lua.named_registry_value("crt.asked"))?;
        ensure!(asked.raw_len() == 1, "missing drone menu");
        if choices.is_empty() {
            let dialog: AnyUserData = checked(asked.raw_get(1))?;
            let mut menu = checked(dialog.borrow::<item_use::List>())?.0.clone();
            menu.id = ID.into();
            menu.options.retain(|id, _| (1..=3).contains(id));
            ensure!(menu.options.len() == 3, "missing control mode");
            return Ok(DroneEdit {
                menu: Some(menu),
                nearby: vec![],
                spawn: None,
            });
        }
        let mode = MODES[choices[0] as usize - 1];
        let read = |bot: AnyUserData| -> Result<AiState> {
            let state = checked(bot.take::<Robot>())?.0;
            validate_actor(&state.values, "lua_ai_debug_seek")?;
            ensure!(
                state.value("lua_ai_mode") == Some(mode),
                "unexpected drone mode"
            );
            Ok(state)
        };
        let spawn = checked(lua.named_registry_value::<Option<AnyUserData>>("crt.spawn"))?
            .map(read)
            .transpose()?;
        ensure!(request == spawn.is_some(), "unexpected spawn result");
        let nearby = handles
            .into_iter()
            .map(|(i, bot)| Ok((i, read(bot)?)))
            .collect::<Result<_>>()?;
        self.storage.capture(ID, &lua)?;
        self.storage.debug_mode(mode)?;
        for s in messages(&lua, ID)? {
            self.message(s)
        }
        Ok(DroneEdit {
            menu: None,
            nearby,
            spawn,
        })
    }
}
