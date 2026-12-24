//! Parameter bindings and result parsing for BN's character hooks (`L01:character`).
use super::{storage::Tripoint, Answer, Reply, Stop};
use mlua::{Error, Lua, Result, Table, UserData, UserDataMethods};

/// Parameters shared by `on_character_get_consume_values`,
/// `on_character_try_consume`, and `on_character_consume`.
#[derive(Clone, Copy, Debug)]
pub(crate) struct ConsumeParams<'a> {
    pub item_id: &'a str,
    pub item_name: &'a str,
    pub nutrition: i32,
    pub thirst: i32,
    pub fun: i32,
    pub fun_max: i32,
}

/// Optional overrides returned by `on_character_get_consume_values` or
/// `on_character_try_consume`.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct ConsumeOverrides {
    pub nutrition: Option<i32>,
    pub thirst: Option<i32>,
    pub fun: Option<i32>,
    pub fun_max: Option<i32>,
    pub skip_cannibalism: Option<bool>,
}

impl ConsumeOverrides {
    pub(crate) fn from_reply(reply: &Reply) -> Self {
        let mut out = Self::default();
        for (key, value) in &reply.values {
            match key.as_str() {
                "nutrition" => out.nutrition = as_i32(value),
                "thirst" => out.thirst = as_i32(value),
                "fun" => out.fun = as_i32(value),
                "fun_max" => out.fun_max = as_i32(value),
                "skip_cannibalism" => {
                    if let Answer::Boolean(flag) = value {
                        out.skip_cannibalism = Some(*flag);
                    }
                }
                _ => {}
            }
        }
        out
    }

    pub(crate) fn merge(self, other: Self) -> Self {
        Self {
            nutrition: other.nutrition.or(self.nutrition),
            thirst: other.thirst.or(self.thirst),
            fun: other.fun.or(self.fun),
            fun_max: other.fun_max.or(self.fun_max),
            skip_cannibalism: other.skip_cannibalism.or(self.skip_cannibalism),
        }
    }

    pub(crate) fn apply_to(self, params: ConsumeParams<'_>) -> ConsumeParams<'_> {
        ConsumeParams {
            nutrition: self.nutrition.unwrap_or(params.nutrition),
            thirst: self.thirst.unwrap_or(params.thirst),
            fun: self.fun.unwrap_or(params.fun),
            fun_max: self.fun_max.unwrap_or(params.fun_max),
            ..params
        }
    }
}

fn as_i32(value: &Answer) -> Option<i32> {
    match value {
        Answer::Integer(n) => i32::try_from(*n).ok(),
        Answer::Number(n)
            if n.is_finite()
                && n.fract() == 0.0
                && (f64::from(i32::MIN)..=f64::from(i32::MAX)).contains(n) =>
        {
            Some(*n as i32)
        }
        _ => None,
    }
}

/// Parameters shared by `on_player_try_move`, `on_npc_try_move`, and
/// `on_character_try_move`.
#[derive(Clone, Copy, Debug)]
pub(crate) struct MoveParams<'a> {
    pub is_player: bool,
    pub npc_name: Option<&'a str>,
    pub from: (i32, i32, i32),
    pub to: (i32, i32, i32),
    pub movement_mode: &'a str,
    pub via_ramp: bool,
    pub mounted: bool,
}

/// Parameters for `on_craft_result`.
#[derive(Clone, Copy, Debug)]
pub(crate) struct CraftResultParams<'a> {
    pub item_id: &'a str,
    pub item_name: &'a str,
    pub recipe_id: &'a str,
    pub batch_size: u16,
    pub hot_result: bool,
    pub dehydrated_result: bool,
    pub crafting_menu: bool,
}

/// One character hook event in BN's `hook_names`.
pub(super) fn is_character_hook(name: &str) -> bool {
    matches!(
        name,
        "on_character_consume"
            | "on_character_try_consume"
            | "on_character_get_consume_values"
            | "on_character_effect"
            | "on_character_effect_added"
            | "on_character_effect_removed"
            | "on_character_try_move"
            | "on_player_try_move"
            | "on_npc_try_move"
            | "on_character_try_wear"
            | "on_character_try_takeoff"
            | "on_character_item_wear"
            | "on_character_item_takeoff"
            | "on_character_wake_up"
            | "on_character_wield"
            | "on_character_unwield"
            | "on_construction_complete"
            | "on_construction_fail"
            | "on_control_npc"
            | "on_craft_result"
    )
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum CharacterEvent<'a> {
    GetConsumeValues(ConsumeParams<'a>),
    TryConsume(ConsumeParams<'a>),
    Consume(ConsumeParams<'a>),
    EffectAdded {
        id: &'a str,
        part: &'a str,
        intensity: u16,
    },
    EffectTick {
        id: &'a str,
        part: &'a str,
        intensity: u16,
    },
    EffectRemoved {
        id: &'a str,
        part: &'a str,
        intensity: u16,
    },
    PlayerTryMove(MoveParams<'a>),
    NpcTryMove(MoveParams<'a>),
    CharacterTryMove(MoveParams<'a>),
    TryWear {
        item_id: &'a str,
        item_name: &'a str,
    },
    TryTakeoff {
        item_id: &'a str,
        item_name: &'a str,
    },
    ItemWear {
        item_id: &'a str,
        item_name: &'a str,
    },
    ItemTakeoff {
        item_id: &'a str,
        item_name: &'a str,
    },
    WakeUp,
    Wield {
        item_id: &'a str,
        item_name: &'a str,
    },
    Unwield {
        item_id: &'a str,
        item_name: &'a str,
    },
    ConstructionComplete {
        pos: (i32, i32, i32),
        construction: &'a str,
    },
    ConstructionFail {
        pos: (i32, i32, i32),
        construction: &'a str,
    },
    ControlNpc {
        npc_name: &'a str,
    },
    CraftResult(CraftResultParams<'a>),
}

impl CharacterEvent<'_> {
    pub(super) fn names(self) -> &'static [&'static str] {
        match self {
            Self::GetConsumeValues(_) => &["on_character_get_consume_values"],
            Self::TryConsume(_) => &["on_character_try_consume"],
            Self::Consume(_) => &["on_character_consume"],
            Self::EffectAdded { .. } => &["on_character_effect_added"],
            Self::EffectTick { .. } => &["on_character_effect"],
            Self::EffectRemoved { .. } => &["on_character_effect_removed"],
            Self::PlayerTryMove(_) => &["on_player_try_move"],
            Self::NpcTryMove(_) => &["on_npc_try_move"],
            Self::CharacterTryMove(_) => &["on_character_try_move"],
            Self::TryWear { .. } => &["on_character_try_wear"],
            Self::TryTakeoff { .. } => &["on_character_try_takeoff"],
            Self::ItemWear { .. } => &["on_character_item_wear"],
            Self::ItemTakeoff { .. } => &["on_character_item_takeoff"],
            Self::WakeUp => &["on_character_wake_up"],
            Self::Wield { .. } => &["on_character_wield"],
            Self::Unwield { .. } => &["on_character_unwield"],
            Self::ConstructionComplete { .. } => &["on_construction_complete"],
            Self::ConstructionFail { .. } => &["on_construction_fail"],
            Self::ControlNpc { .. } => &["on_control_npc"],
            Self::CraftResult(_) => &["on_craft_result"],
        }
    }

    pub(crate) fn stop(self) -> Stop {
        match self {
            Self::GetConsumeValues(_)
            | Self::TryConsume(_)
            | Self::TryWear { .. }
            | Self::TryTakeoff { .. } => Stop::Early,
            _ => Stop::Never,
        }
    }
}

struct ItemView {
    id: String,
    name: String,
}

impl UserData for ItemView {
    fn add_methods<'lua, M: UserDataMethods<'lua, Self>>(m: &mut M) {
        m.add_method("typeId", |_, item, ()| Ok(IdView(item.id.clone())));
        m.add_method("get_type", |_, item, ()| Ok(IdView(item.id.clone())));
        m.add_method("tname", |_, item, ()| Ok(item.name.clone()));
    }
}

struct IdView(String);

impl UserData for IdView {
    fn add_methods<'lua, M: UserDataMethods<'lua, Self>>(m: &mut M) {
        m.add_method("str", |_, id, ()| Ok(id.0.clone()));
        m.add_meta_method(mlua::MetaMethod::ToString, |_, id, ()| Ok(id.0.clone()));
    }
}

struct EffectView {
    id: String,
    part: String,
    intensity: u16,
}

impl UserData for EffectView {
    fn add_methods<'lua, M: UserDataMethods<'lua, Self>>(m: &mut M) {
        m.add_method("get_id", |_, eff, ()| Ok(IdView(eff.id.clone())));
        m.add_method("get_bp", |_, eff, ()| Ok(IdView(eff.part.clone())));
        m.add_method("get_intensity", |_, eff, ()| Ok(eff.intensity));
    }
}

/// An id as BN scripts see it, with `str()`.
pub(super) fn id_view<'lua>(lua: &'lua Lua, id: &str) -> Result<mlua::AnyUserData<'lua>> {
    lua.create_userdata(IdView(id.to_owned()))
}

/// The person of a conversation, as BN scripts see them.
pub(super) fn talker<'lua>(lua: &'lua Lua, name: &str) -> Result<mlua::AnyUserData<'lua>> {
    lua.create_userdata(npc_view(name))
}

struct CharacterView {
    is_avatar: bool,
    name: String,
}

impl UserData for CharacterView {
    fn add_methods<'lua, M: UserDataMethods<'lua, Self>>(m: &mut M) {
        m.add_method("is_avatar", |_, who, ()| Ok(who.is_avatar));
        m.add_method("as_character", |_, who, ()| {
            Ok(CharacterView {
                is_avatar: who.is_avatar,
                name: who.name.clone(),
            })
        });
        m.add_method("get_name", |_, who, ()| Ok(who.name.clone()));
        m.add_method("assign_lua_activity", |lua, who, options: Table| {
            if !who.is_avatar {
                return Err(Error::runtime("unsupported NPC activity"));
            }
            super::tables::assign_activity(lua, options)
        });
        m.add_method("get_value", |lua, who, key: String| {
            if !who.is_avatar {
                return Err(Error::runtime("unsupported NPC values"));
            }
            super::skills::get_value(lua, &key)
        });
        m.add_method("set_value", |lua, who, (key, text): (String, String)| {
            if !who.is_avatar || key.is_empty() || key.len() > 128 || text.len() > 2048 {
                return Err(Error::runtime("invalid character value"));
            }
            let table: Table = lua.named_registry_value("crt.values")?;
            table.raw_set(key, text)
        });
    }
}

fn avatar_view() -> CharacterView {
    CharacterView {
        is_avatar: true,
        name: String::new(),
    }
}

fn npc_view(name: &str) -> CharacterView {
    CharacterView {
        is_avatar: false,
        name: name.to_owned(),
    }
}

fn item_view(id: &str, name: &str) -> ItemView {
    ItemView {
        id: id.to_owned(),
        name: name.to_owned(),
    }
}

fn set_consume<'lua>(lua: &'lua Lua, params: &Table<'lua>, data: ConsumeParams<'_>) -> Result<()> {
    params.raw_set("char", lua.create_userdata(avatar_view())?)?;
    params.raw_set(
        "item",
        lua.create_userdata(item_view(data.item_id, data.item_name))?,
    )?;
    params.raw_set("nutrition", data.nutrition)?;
    params.raw_set("thirst", data.thirst)?;
    params.raw_set("fun", data.fun)?;
    params.raw_set("fun_max", data.fun_max)?;
    Ok(())
}

fn set_move<'lua>(
    lua: &'lua Lua,
    params: &Table<'lua>,
    actor_key: &str,
    data: MoveParams<'_>,
) -> Result<()> {
    let who = if data.is_player {
        avatar_view()
    } else {
        npc_view(data.npc_name.unwrap_or_default())
    };
    params.raw_set(actor_key, lua.create_userdata(who)?)?;
    params.raw_set("from", Tripoint(data.from.0, data.from.1, data.from.2))?;
    params.raw_set("to", Tripoint(data.to.0, data.to.1, data.to.2))?;
    params.raw_set("movement_mode", data.movement_mode)?;
    params.raw_set("via_ramp", data.via_ramp)?;
    params.raw_set("mounted", data.mounted)?;
    Ok(())
}

pub(super) fn parameters<'lua>(
    lua: &'lua Lua,
    event: CharacterEvent<'_>,
    params: &Table<'lua>,
) -> Result<()> {
    match event {
        CharacterEvent::GetConsumeValues(data)
        | CharacterEvent::TryConsume(data)
        | CharacterEvent::Consume(data) => set_consume(lua, params, data)?,
        CharacterEvent::EffectAdded {
            id,
            part,
            intensity,
        } => {
            params.raw_set("char", lua.create_userdata(avatar_view())?)?;
            params.raw_set(
                "effect",
                lua.create_userdata(EffectView {
                    id: id.to_owned(),
                    part: part.to_owned(),
                    intensity,
                })?,
            )?;
        }
        CharacterEvent::EffectTick {
            id,
            part,
            intensity,
        }
        | CharacterEvent::EffectRemoved {
            id,
            part,
            intensity,
        } => {
            params.raw_set("character", lua.create_userdata(avatar_view())?)?;
            params.raw_set(
                "effect",
                lua.create_userdata(EffectView {
                    id: id.to_owned(),
                    part: part.to_owned(),
                    intensity,
                })?,
            )?;
        }
        CharacterEvent::PlayerTryMove(data) => set_move(lua, params, "player", data)?,
        CharacterEvent::NpcTryMove(data) => set_move(lua, params, "npc", data)?,
        CharacterEvent::CharacterTryMove(data) => set_move(lua, params, "char", data)?,
        CharacterEvent::TryWear { item_id, item_name }
        | CharacterEvent::TryTakeoff { item_id, item_name }
        | CharacterEvent::ItemWear { item_id, item_name }
        | CharacterEvent::ItemTakeoff { item_id, item_name }
        | CharacterEvent::Wield { item_id, item_name }
        | CharacterEvent::Unwield { item_id, item_name } => {
            params.raw_set("who", lua.create_userdata(avatar_view())?)?;
            params.raw_set("item", lua.create_userdata(item_view(item_id, item_name))?)?;
        }
        CharacterEvent::WakeUp => {
            params.raw_set("char", lua.create_userdata(avatar_view())?)?;
        }
        CharacterEvent::ConstructionComplete { pos, construction }
        | CharacterEvent::ConstructionFail { pos, construction } => {
            params.raw_set("char", lua.create_userdata(avatar_view())?)?;
            params.raw_set("pos", Tripoint(pos.0, pos.1, pos.2))?;
            params.raw_set("construction", IdView(construction.to_owned()))?;
        }
        CharacterEvent::ControlNpc { npc_name } => {
            params.raw_set("npc", lua.create_userdata(npc_view(npc_name))?)?;
        }
        CharacterEvent::CraftResult(data) => {
            params.raw_set("crafter", lua.create_userdata(avatar_view())?)?;
            params.raw_set(
                "item",
                lua.create_userdata(item_view(data.item_id, data.item_name))?,
            )?;
            params.raw_set("recipe", IdView(data.recipe_id.to_owned()))?;
            params.raw_set("batch_size", data.batch_size)?;
            params.raw_set("hot_result", data.hot_result)?;
            params.raw_set("dehydrated_result", data.dehydrated_result)?;
            params.raw_set("crafting_menu", data.crafting_menu)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::mods::lua::{
        events::{Calls, Event, Session, HOOKS},
        LuaRuntime, Program,
    };
    use crate::world::gates;
    use std::collections::{BTreeMap, BTreeSet};

    fn session(script: &str, active: bool) -> Session {
        let mut program = Program {
            id: "char_hooks_test".into(),
            hooks: BTreeSet::new(),
            entries: BTreeMap::new(),
            iuse: BTreeSet::new(),
            ai: BTreeSet::new(),
            callbacks: BTreeSet::new(),
            scripts: vec![("preload.lua", script.into())],
        };
        let lua = program.start().unwrap();
        program.register(&lua).unwrap();
        let runtime = LuaRuntime {
            catalog: 0,
            hash: 0,
            programs: vec![program],
            startup_log: vec![],
            skills: Vec::new().into(),
            appearance: Vec::new().into(),
            no_practice: false,
        };
        Session::new(&runtime, Calls::new(true, move |_| active))
            .unwrap()
            .unwrap()
    }

    fn said(session: &Session) -> Vec<&str> {
        session.messages().iter().map(String::as_str).collect()
    }

    /// Verify all 20 L01:character hooks are gated on `LUA_CHARACTER_HOOKS`
    /// and disabled in older rule waves.
    #[test]
    fn all_character_hooks_are_gated() {
        let expected = [
            "on_character_consume",
            "on_character_try_consume",
            "on_character_get_consume_values",
            "on_character_effect",
            "on_character_effect_added",
            "on_character_effect_removed",
            "on_character_try_move",
            "on_player_try_move",
            "on_npc_try_move",
            "on_character_try_wear",
            "on_character_try_takeoff",
            "on_character_item_wear",
            "on_character_item_takeoff",
            "on_character_wake_up",
            "on_character_wield",
            "on_character_unwield",
            "on_construction_complete",
            "on_construction_fail",
            "on_control_npc",
            "on_craft_result",
        ];
        let old = Calls::new(true, |_| false);
        let new = Calls::new(true, |wave| wave == gates::LUA_CHARACTER_HOOKS);
        for name in expected {
            assert!(HOOKS.iter().any(|h| h.name == name), "missing {name}");
            assert!(!old.hears(name), "{name} leaked into old wave");
            assert!(new.hears(name), "{name} missing in active wave");
        }
    }

    /// Verify consume value overrides propagate and returning false blocks consumption.
    #[test]
    fn consume_hooks_override_and_block() {
        let mut s = session(
            r#"
            game.add_hook('on_character_get_consume_values', function(p)
                gdebug.log_info('get:' .. p.item:typeId():str() .. ':' .. p.nutrition)
                return { nutrition = 999, thirst = -12, fun = 7, fun_max = 14 }
            end)
            game.add_hook('on_character_try_consume', function(p)
                gdebug.log_info('try:' .. p.nutrition .. ':' .. p.thirst)
                return p.item:typeId():str() ~= 'poison'
            end)
            game.add_hook('on_character_consume', function(p)
                gdebug.log_info('ate:' .. p.item:tname() .. ':' .. p.nutrition)
            end)
            "#,
            true,
        );
        let apple = ConsumeParams {
            item_id: "apple",
            item_name: "apple",
            nutrition: 100,
            thirst: -5,
            fun: 1,
            fun_max: 2,
        };
        let reply = s
            .ask(
                Event::Character(CharacterEvent::GetConsumeValues(apple)),
                Stop::Early,
            )
            .unwrap();
        let ov = ConsumeOverrides::from_reply(&reply);
        assert_eq!(ov.nutrition, Some(999));
        assert_eq!(ov.thirst, Some(-12));
        assert_eq!(ov.fun, Some(7));
        assert_eq!(ov.fun_max, Some(14));

        let ok = s
            .ask(
                Event::Character(CharacterEvent::TryConsume(ov.apply_to(apple))),
                Stop::Early,
            )
            .unwrap();
        assert!(ok.allowed);

        let poison = ConsumeParams {
            item_id: "poison",
            ..apple
        };
        let blocked = s
            .ask(
                Event::Character(CharacterEvent::TryConsume(poison)),
                Stop::Early,
            )
            .unwrap();
        assert!(!blocked.allowed);

        s.ask(
            Event::Character(CharacterEvent::Consume(ov.apply_to(apple))),
            Stop::Never,
        )
        .unwrap();
        assert_eq!(
            said(&s),
            [
                "char_hooks_test: get:apple:100",
                "char_hooks_test: try:999:-12",
                "char_hooks_test: try:100:-5",
                "char_hooks_test: ate:apple:999",
            ]
        );
    }

    /// Verify move, wear/takeoff, wield/unwield, wake_up, effect, craft, construction, and control_npc hooks.
    #[test]
    fn remaining_character_hooks_fire_with_bn_params() {
        let mut s = session(
            r#"
            game.add_hook('on_character_try_wear', function(p)
                gdebug.log_info('try_wear:' .. p.item:typeId():str())
                return false
            end)
            game.add_hook('on_character_try_takeoff', function(p)
                gdebug.log_info('try_takeoff:' .. p.item:typeId():str())
                return false
            end)
            game.add_hook('on_character_item_wear', function(p)
                gdebug.log_info('wear:' .. p.item:typeId():str())
            end)
            game.add_hook('on_character_item_takeoff', function(p)
                gdebug.log_info('takeoff:' .. p.item:typeId():str())
            end)
            game.add_hook('on_character_wield', function(p)
                gdebug.log_info('wield:' .. p.item:typeId():str())
            end)
            game.add_hook('on_character_unwield', function(p)
                gdebug.log_info('unwield:' .. p.item:typeId():str())
            end)
            game.add_hook('on_character_wake_up', function(p)
                gdebug.log_info('wake:' .. tostring(p.char:is_avatar()))
            end)
            game.add_hook('on_player_try_move', function(p)
                gdebug.log_info('pmove:' .. p.movement_mode .. ':' .. tostring(p.mounted))
                return false
            end)
            game.add_hook('on_npc_try_move', function(p)
                gdebug.log_info('nmove:' .. p.npc:get_name())
                return false
            end)
            game.add_hook('on_character_try_move', function(p)
                gdebug.log_info('cmove:' .. tostring(p.char:is_avatar()))
            end)
            game.add_hook('on_character_effect_added', function(p)
                gdebug.log_info('eadd:' .. p.effect:get_id():str() .. ':' .. p.effect:get_intensity())
            end)
            game.add_hook('on_character_effect', function(p)
                gdebug.log_info('etick:' .. p.effect:get_id():str() .. ':' .. p.effect:get_bp():str())
            end)
            game.add_hook('on_character_effect_removed', function(p)
                gdebug.log_info('erem:' .. p.effect:get_id():str())
            end)
            game.add_hook('on_craft_result', function(p)
                gdebug.log_info('craft:' .. p.item:typeId():str() .. ':' .. p.batch_size)
            end)
            game.add_hook('on_construction_complete', function(p)
                gdebug.log_info('build_ok:' .. p.construction:str())
            end)
            game.add_hook('on_construction_fail', function(p)
                gdebug.log_info('build_fail:' .. p.construction:str())
            end)
            game.add_hook('on_control_npc', function(p)
                gdebug.log_info('ctrl:' .. p.npc:get_name())
            end)
            "#,
            true,
        );
        assert!(
            !s.ask(
                Event::Character(CharacterEvent::TryWear {
                    item_id: "jacket",
                    item_name: "jacket"
                }),
                Stop::Early
            )
            .unwrap()
            .allowed
        );
        assert!(
            !s.ask(
                Event::Character(CharacterEvent::TryTakeoff {
                    item_id: "jacket",
                    item_name: "jacket"
                }),
                Stop::Early
            )
            .unwrap()
            .allowed
        );
        s.ask(
            Event::Character(CharacterEvent::ItemWear {
                item_id: "jacket",
                item_name: "jacket",
            }),
            Stop::Never,
        )
        .unwrap();
        s.ask(
            Event::Character(CharacterEvent::ItemTakeoff {
                item_id: "jacket",
                item_name: "jacket",
            }),
            Stop::Never,
        )
        .unwrap();
        s.ask(
            Event::Character(CharacterEvent::Wield {
                item_id: "bat",
                item_name: "bat",
            }),
            Stop::Never,
        )
        .unwrap();
        s.ask(
            Event::Character(CharacterEvent::Unwield {
                item_id: "bat",
                item_name: "bat",
            }),
            Stop::Never,
        )
        .unwrap();
        s.ask(Event::Character(CharacterEvent::WakeUp), Stop::Never)
            .unwrap();
        let pm = MoveParams {
            is_player: true,
            npc_name: None,
            from: (1, 2, 0),
            to: (2, 2, 0),
            movement_mode: "run",
            via_ramp: false,
            mounted: true,
        };
        assert!(
            !s.ask(
                Event::Character(CharacterEvent::PlayerTryMove(pm)),
                Stop::Never
            )
            .unwrap()
            .allowed
        );
        let nm = MoveParams {
            is_player: false,
            npc_name: Some("Alex"),
            ..pm
        };
        assert!(
            !s.ask(
                Event::Character(CharacterEvent::NpcTryMove(nm)),
                Stop::Never
            )
            .unwrap()
            .allowed
        );
        s.ask(
            Event::Character(CharacterEvent::CharacterTryMove(pm)),
            Stop::Never,
        )
        .unwrap();
        s.ask(
            Event::Character(CharacterEvent::EffectAdded {
                id: "drunk",
                part: "num_bp",
                intensity: 2,
            }),
            Stop::Never,
        )
        .unwrap();
        s.ask(
            Event::Character(CharacterEvent::EffectTick {
                id: "drunk",
                part: "torso",
                intensity: 2,
            }),
            Stop::Never,
        )
        .unwrap();
        s.ask(
            Event::Character(CharacterEvent::EffectRemoved {
                id: "drunk",
                part: "num_bp",
                intensity: 2,
            }),
            Stop::Never,
        )
        .unwrap();
        s.ask(
            Event::Character(CharacterEvent::CraftResult(CraftResultParams {
                item_id: "pointy_stick",
                item_name: "pointy stick",
                recipe_id: "pointy_stick",
                batch_size: 3,
                hot_result: false,
                dehydrated_result: false,
                crafting_menu: false,
            })),
            Stop::Never,
        )
        .unwrap();
        s.ask(
            Event::Character(CharacterEvent::ConstructionComplete {
                pos: (5, 6, 0),
                construction: "constr_chair",
            }),
            Stop::Never,
        )
        .unwrap();
        s.ask(
            Event::Character(CharacterEvent::ConstructionFail {
                pos: (5, 6, 0),
                construction: "constr_chair",
            }),
            Stop::Never,
        )
        .unwrap();
        s.ask(
            Event::Character(CharacterEvent::ControlNpc { npc_name: "Alex" }),
            Stop::Never,
        )
        .unwrap();
        assert_eq!(
            said(&s),
            [
                "char_hooks_test: try_wear:jacket",
                "char_hooks_test: try_takeoff:jacket",
                "char_hooks_test: wear:jacket",
                "char_hooks_test: takeoff:jacket",
                "char_hooks_test: wield:bat",
                "char_hooks_test: unwield:bat",
                "char_hooks_test: wake:true",
                "char_hooks_test: pmove:run:true",
                "char_hooks_test: nmove:Alex",
                "char_hooks_test: cmove:true",
                "char_hooks_test: eadd:drunk:2",
                "char_hooks_test: etick:drunk:torso",
                "char_hooks_test: erem:drunk",
                "char_hooks_test: craft:pointy_stick:3",
                "char_hooks_test: build_ok:constr_chair",
                "char_hooks_test: build_fail:constr_chair",
                "char_hooks_test: ctrl:Alex",
            ]
        );
    }
}
