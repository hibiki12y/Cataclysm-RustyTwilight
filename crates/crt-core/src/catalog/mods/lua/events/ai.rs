//! Run only registered stationary training actors with zero-damage melee.
//! The AI sees a single turn and cannot obtain a mutable world or actor.
use super::{checked, Session};
use crate::{Catalog, MonsterDefinition, Point};
use anyhow::{ensure, Context};
use mlua::{AnyUserData, Error, Function, Lua, Result, Table, UserData, UserDataMethods};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, Eq, PartialEq)]
struct Attack {
    cooldown: u64,
    message: String,
}
impl Attack {
    fn read(v: &Value) -> Option<(String, Self)> {
        let id = v["id"].as_str()?;
        let cooldown = v["cooldown"].as_u64()?;
        let hits = v["damage_max_instance"].as_array()?;
        let message = v["no_dmg_msg_u"].as_str()?;
        if v["type"] != "melee"
            || v["move_cost"] != 100
            || !(1..=3600).contains(&cooldown)
            || hits.len() != 1
            || hits[0]["amount"] != 0
            || hits[0]["damage_type"] != "bash"
            || id.is_empty()
            || id.len() > 128
            || message.len() > 256
            || message.chars().any(char::is_control)
            || !v.as_object()?.keys().all(|k| {
                matches!(
                    k.as_str(),
                    "id" | "type"
                        | "move_cost"
                        | "cooldown"
                        | "damage_max_instance"
                        | "miss_msg_u"
                        | "no_dmg_msg_u"
                )
            })
        {
            return None;
        }
        Some((
            id.to_owned(),
            Self {
                cooldown: cooldown * 100,
                message: message.into(),
            },
        ))
    }
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(crate) struct AiDefinition {
    action: String,
    attitude: Option<String>,
    attacks: BTreeMap<String, Attack>,
    unsupported: bool,
}
impl AiDefinition {
    pub(crate) fn apply(&mut self, row: &Value) {
        if let Some(id) = row["lua_ai"].as_str() {
            self.action = id.into();
        }
        if let Some(id) = row["lua_attitude"].as_str() {
            self.attitude = Some(id.into());
        }
        if self.action.is_empty() {
            return;
        }
        if let Some(attacks) = row["special_attacks"].as_array() {
            self.attacks.clear();
            self.unsupported = false;
            for v in attacks {
                let Some((id, attack)) = Attack::read(v) else {
                    self.unsupported = true;
                    continue;
                };
                if self.attacks.insert(id, attack).is_some() {
                    self.unsupported = true;
                }
            }
        }
        if !row["extend"]["special_attacks"].is_null()
            || !row["delete"]["special_attacks"].is_null()
        {
            self.unsupported = true;
        }
    }
}

pub(in crate::catalog::mods::lua) fn install_ai(lua: &Lua, game: &Table) -> Result<()> {
    for field in ["monster_ai_functions", "monster_attitude_functions"] {
        let table = lua.create_table()?;
        lua.set_named_registry_value(field, table.clone())?;
        game.raw_set(field, table)?;
    }
    let attitudes = lua.create_table()?;
    for name in ["MATT_ATTACK", "MATT_IGNORE"] {
        attitudes.raw_set(name, name)?;
    }
    lua.globals().raw_set("MonsterAttitude", attitudes)
}
pub(in crate::catalog::mods::lua) fn validate_ai(
    lua: &Lua,
    data: &Catalog,
    claimed: &mut BTreeSet<String>,
    debug: bool,
) -> anyhow::Result<BTreeSet<String>> {
    let ids = |key| -> anyhow::Result<BTreeSet<String>> {
        let table: Table = checked(lua.named_registry_value(key))?;
        let mut result = BTreeSet::new();
        for pair in table.pairs::<String, Function>() {
            let (id, _) = checked(pair)?;
            ensure!(
                !id.is_empty()
                    && id.len() <= 128
                    && !id.chars().any(char::is_control)
                    && result.len() < 32,
                "invalid Lua AI registration"
            );
            result.insert(id);
        }
        Ok(result)
    };
    let actions = ids("monster_ai_functions")?;
    let mut attitudes = ids("monster_attitude_functions")?;
    for name in &actions {
        ensure!(
            claimed.insert(name.clone()),
            "conflicting Lua AI registration"
        );
        let mut found = false;
        for def in data
            .monster_definitions()
            .filter(|d| &d.lua_ai.action == name)
        {
            found = true;
            let ai = &def.lua_ai;
            if debug {
                ensure!(
                    matches!(
                        (def.id.as_str(), name.as_str(), ai.attitude.as_deref()),
                        (
                            "mon_lua_ai_debug",
                            "lua_ai_debug_seek",
                            Some("lua_attitude_debug_mode")
                        ) | ("mon_lua_dancer", "lua_ai_dance", Some("lua_attitude_dance"))
                    ) && def.speed == 110
                        && !ai.unsupported
                        && ai.attacks.is_empty(),
                    "invalid Lua debug robot"
                );
                let attitude = ai.attitude.as_ref().expect("validated");
                ensure!(attitudes.remove(attitude), "missing debug attitude");
                continue;
            }
            ensure!(
                def.flags.contains("IMMOBILE")
                    && def.speed == 100
                    && def.melee_dice == 0
                    && !ai.unsupported
                    && (1..=16).contains(&ai.attacks.len()),
                "unsupported Lua training actor {}",
                def.id
            );
            if let Some(a) = &ai.attitude {
                let t: Table = checked(lua.named_registry_value("monster_attitude_functions"))?;
                checked(t.raw_get::<_, Function>(a.as_str()))?;
                attitudes.remove(a);
            }
        }
        ensure!(found, "Lua AI has no matching actor: {name}");
    }
    ensure!(attitudes.is_empty(), "unbound Lua monster attitude");
    Ok(actions)
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, Eq, PartialEq)]
#[serde(deny_unknown_fields)]
pub(crate) struct AiState {
    pub(super) values: BTreeMap<String, String>,
    ready: BTreeMap<String, u64>,
    disabled: BTreeSet<String>,
}
impl AiState {
    pub(crate) fn validate(&self, def: &AiDefinition, now: u64) -> anyhow::Result<()> {
        super::drones::validate_actor(&self.values, &def.action)?;
        ensure!(
            self.values.len() <= 16
                && self.values.iter().all(|(k, v)| !k.is_empty()
                    && k.len() <= 128
                    && v.len() <= 256
                    && !k.chars().chain(v.chars()).any(char::is_control)),
            "invalid Lua monster values"
        );
        ensure!(
            self.disabled.iter().all(|id| def.attacks.contains_key(id))
                && self.ready.iter().all(|(id, deadline)| def
                    .attacks
                    .get(id)
                    .is_some_and(|a| *deadline <= now.saturating_add(a.cooldown))),
            "invalid Lua monster attack state"
        );
        Ok(())
    }
    pub(crate) fn value(&self, key: &str) -> Option<&str> {
        self.values.get(key).map(String::as_str)
    }
    pub(crate) fn ready_at(&self, id: &str) -> Option<u64> {
        self.ready.get(id).copied()
    }
}
#[derive(Clone, Copy)]
struct Player(Point);
fn position(lua: &Lua, p: Point) -> Result<Table<'_>> {
    let pos = lua.create_table()?;
    pos.raw_set("x", p.x)?;
    pos.raw_set("y", p.y)?;
    pos.raw_set("z", 0)?;
    Ok(pos)
}
impl UserData for Player {
    fn add_methods<'lua, M: UserDataMethods<'lua, Self>>(m: &mut M) {
        m.add_method("is_avatar", |_, _, ()| Ok(true));
        m.add_method("get_pos_ms", |lua, p, ()| position(lua, p.0));
    }
}
pub(crate) struct AiTurn {
    pub(crate) now: u64,
    pub(crate) position: Point,
    pub(crate) target: Point,
    pub(crate) hp: u16,
    pub(crate) state: AiState,
}
struct Actor {
    turn: AiTurn,
    def: AiDefinition,
    hp_max: u16,
    targeting: bool,
    hostile: bool,
    moves: i32,
    used: Option<String>,
}
impl Actor {
    fn ready(&self, id: &str) -> bool {
        self.def.attacks.contains_key(id)
            && !self.turn.state.disabled.contains(id)
            && self.turn.state.ready_at(id).unwrap_or(0) <= self.turn.now
    }
    fn attack(&mut self, id: &str) -> bool {
        let a = self.turn.position;
        let p = self.turn.target;
        if !self.targeting
            || !self.hostile
            || self.moves < 100
            || !self.ready(id)
            || a.x.abs_diff(p.x).max(a.y.abs_diff(p.y)) != 1
        {
            return false;
        }
        self.moves -= 100;
        self.turn.state.ready.insert(
            id.into(),
            self.turn.now.saturating_add(self.def.attacks[id].cooldown),
        );
        self.used = Some(id.into());
        true
    }
}
impl UserData for Actor {
    fn add_methods<'lua, M: UserDataMethods<'lua, Self>>(m: &mut M) {
        m.add_method("get_hp", |_, a, ()| Ok(a.turn.hp));
        m.add_method("get_hp_max", |_, a, ()| Ok(a.hp_max));
        m.add_method("get_moves", |_, a, ()| Ok(a.moves));
        m.add_method("get_pos_ms", |lua, a, ()| position(lua, a.turn.position));
        m.add_method("get_value", |_, a, key: String| {
            Ok(a.turn.state.value(&key).unwrap_or_default().to_owned())
        });
        m.add_method_mut("set_value", |_, a, (key, value): (String, String)| {
            a.turn.state.values.insert(key, value);
            a.turn
                .state
                .validate(&a.def, a.turn.now)
                .map_err(Error::runtime)
        });
        m.add_method_mut("mod_moves", |_, a, delta: i32| {
            if !(-a.moves..=0).contains(&delta) {
                return Err(Error::runtime("invalid training move cost"));
            }
            a.moves += delta;
            Ok(())
        });
        m.add_method("has_special_attack", |_, a, id: String| {
            Ok(a.def.attacks.contains_key(&id))
        });
        m.add_method("special_attack_ready", |_, a, id: String| Ok(a.ready(&id)));
        m.add_method_mut("set_target", |_, a, p: AnyUserData| {
            a.targeting = p.borrow::<Player>()?.0 == a.turn.target;
            Ok(())
        });
        m.add_method_mut("use_special_attack", |_, a, id: String| Ok(a.attack(&id)));
        m.add_method("get_special_attack_ids", |lua, a, ()| {
            lua.create_sequence_from(a.def.attacks.keys().cloned())
        });
        m.add_method_mut(
            "set_special_attack_enabled",
            |_, a, (id, enabled): (String, bool)| {
                if !a.def.attacks.contains_key(&id) {
                    return Err(Error::runtime("unknown Lua attack"));
                }
                if enabled {
                    a.turn.state.disabled.remove(&id);
                } else {
                    a.turn.state.disabled.insert(id);
                }
                Ok(())
            },
        );
    }
}
fn run(lua: &Lua, def: &MonsterDefinition, turn: AiTurn) -> Result<Actor> {
    let avatar = lua.create_userdata(Player(turn.target))?;
    lua.set_named_registry_value("crt.target", avatar.clone())?;
    let api: Table = lua.globals().raw_get("gapi")?;
    api.raw_set(
        "get_avatar",
        lua.create_function(|lua, ()| lua.named_registry_value::<AnyUserData>("crt.target"))?,
    )?;
    let actor = lua.create_userdata(Actor {
        turn,
        def: def.lua_ai.clone(),
        hp_max: def.hp,
        targeting: false,
        hostile: true,
        moves: 100,
        used: None,
    })?;
    if let Some(name) = &def.lua_ai.attitude {
        let attitudes: Table = lua.named_registry_value("monster_attitude_functions")?;
        let f: Function = attitudes.raw_get(name.as_str())?;
        actor.borrow_mut::<Actor>()?.hostile =
            match f.call::<_, String>((actor.clone(), avatar))?.as_str() {
                "MATT_ATTACK" => true,
                "MATT_IGNORE" => false,
                _ => return Err(Error::runtime("unsupported monster attitude")),
            };
    }
    let functions: Table = lua.named_registry_value("monster_ai_functions")?;
    let f: Function = functions.raw_get(def.lua_ai.action.as_str())?;
    let handled: bool = f.call(actor.clone())?;
    let mut result = actor.take::<Actor>()?;
    if handled {
        if result.moves != 0 {
            return Err(Error::runtime("Lua AI did not spend its action"));
        }
    } else {
        if result.moves != 100 {
            return Err(Error::runtime("Lua AI spent the stock action"));
        }
        // A stationary actor can only make a ready selected attack or wait.
        result.targeting = true;
        let candidate = result
            .def
            .attacks
            .keys()
            .find(|id| result.ready(id))
            .cloned();
        if let Some(name) = candidate {
            result.attack(&name);
        }
    }
    Ok(result)
}
impl Session {
    pub(crate) fn handles_ai(&self, def: &MonsterDefinition) -> bool {
        !def.lua_ai.action.is_empty()
            && self
                .programs
                .iter()
                .any(|p| p.ai.contains(&def.lua_ai.action))
    }
    pub(crate) fn ai_turn(
        &mut self,
        def: &MonsterDefinition,
        turn: AiTurn,
    ) -> anyhow::Result<AiState> {
        let p = self
            .programs
            .iter()
            .find(|p| p.ai.contains(&def.lua_ai.action))
            .context("unbound Lua monster action")?;
        let lua = p.start()?;
        self.storage.apply(&p.id, &lua)?;
        let log: Table = checked(lua.named_registry_value("crt.log"))?;
        checked(super::clear_list(&log))?;
        let actor = checked(run(&lua, def, turn))?;
        actor.turn.state.validate(&def.lua_ai, actor.turn.now)?;
        let mut messages = checked(log.sequence_values::<String>().collect::<Result<Vec<_>>>())?;
        if let Some(id) = &actor.used {
            messages.push(def.lua_ai.attacks[id].message.replace("%s", &def.name));
        }
        let mut storage = self.storage.clone();
        storage.capture(&p.id, &lua)?;
        let name = p.id.clone();
        for msg in messages {
            self.message(format!("{name}: {msg}"));
        }
        self.storage = storage;
        Ok(actor.turn.state)
    }
}
