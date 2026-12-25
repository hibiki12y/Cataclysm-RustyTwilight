//! The Lua values that stand for objects of the world and for the plain BN
//! types that scripts pass around. The rules that answer a method live in
//! `world/lua/api`, whose module documentation is the guide for adding one.

use mlua::{
    AnyUserData, Function, Lua, MetaMethod, MultiValue, Table, UserData, UserDataMethods, Value,
};

/// Which object a handle stands for. `None` inside a variant means "the one
/// that the event is about", which only the world knows.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Who {
    Avatar,
    Npc(Option<u32>),
    Monster(Option<usize>),
    Item(Option<u64>),
}

impl Who {
    /// The BN classes of the object, the most derived first.
    pub(crate) fn classes(self) -> &'static [&'static str] {
        match self {
            Self::Avatar => &["Avatar", "Player", "Character", "Creature"],
            Self::Npc(_) => &["Npc", "Player", "Character", "Creature"],
            Self::Monster(_) => &["Monster", "Creature"],
            Self::Item(_) => &["Item"],
        }
    }
}

/// An object of the world as a script holds it: who it is, and what stays
/// true about it when no world is at hand.
#[derive(Clone, Debug)]
pub(crate) struct Handle {
    pub who: Who,
    /// The name of an NPC or item. Empty when the event does not say.
    pub name: String,
    /// The type id of a monster or item.
    pub kind: String,
    /// BN `difficulty` and `difficulty_base` of a monster type.
    pub difficulty: Option<(i32, i32)>,
}

impl Handle {
    pub(crate) fn new(who: Who) -> Self {
        Self {
            who,
            name: String::new(),
            kind: String::new(),
            difficulty: None,
        }
    }
    pub(crate) fn avatar() -> Self {
        Self::new(Who::Avatar)
    }
    pub(crate) fn npc(name: &str) -> Self {
        Self {
            name: name.to_owned(),
            ..Self::new(Who::Npc(None))
        }
    }
    pub(crate) fn monster(kind: &str, difficulty: Option<(i32, i32)>) -> Self {
        Self {
            kind: kind.to_owned(),
            difficulty,
            ..Self::new(Who::Monster(None))
        }
    }
    pub(crate) fn item(kind: &str, name: &str) -> Self {
        Self {
            kind: kind.to_owned(),
            name: name.to_owned(),
            ..Self::new(Who::Item(None))
        }
    }

    /// What a handle answers when no world is at hand, as before the wave of
    /// live objects. A name that it cannot answer reads as nil.
    pub(crate) fn card<'lua>(&self, lua: &'lua Lua, name: &str) -> mlua::Result<Value<'lua>> {
        let character = !matches!(self.who, Who::Monster(_) | Who::Item(_));
        let avatar = self.who == Who::Avatar;
        let item = matches!(self.who, Who::Item(_));
        let text = self.name.clone();
        let kind = self.kind.clone();
        let difficulty = self.difficulty;
        let function = match name {
            "name" if matches!(self.who, Who::Npc(_)) => {
                return Ok(Value::String(lua.create_string(&self.name)?))
            }
            "is_avatar" if !item => lua.create_function(move |_, _: MultiValue| Ok(avatar))?,
            "is_hallucination" if !item => lua.create_function(|_, _: MultiValue| Ok(false))?,
            "get_name" if character => {
                lua.create_function(move |_, _: MultiValue| Ok(text.clone()))?
            }
            "as_character" if character => {
                let same = self.clone();
                lua.create_function(move |lua, _: MultiValue| lua.create_userdata(same.clone()))?
            }
            "get_type" if matches!(self.who, Who::Monster(_)) => {
                lua.create_function(move |lua, _: MultiValue| {
                    lua.create_userdata(MonsterType(kind.clone(), difficulty))
                })?
            }
            "get_type" | "typeId" if item => lua.create_function(move |lua, _: MultiValue| {
                lua.create_userdata(Id::new(kind.clone()))
            })?,
            "tname" if item => lua.create_function(move |_, _: MultiValue| Ok(text.clone()))?,
            "assign_lua_activity" if character => {
                lua.create_function(move |lua, (_, options): (AnyUserData, Table)| {
                    if !avatar {
                        return Err(mlua::Error::runtime("unsupported NPC activity"));
                    }
                    super::tables::assign_activity(lua, options)
                })?
            }
            "get_value" if character => {
                lua.create_function(move |lua, (_, key): (AnyUserData, String)| {
                    if !avatar {
                        return Err(mlua::Error::runtime("unsupported NPC values"));
                    }
                    super::skills::get_value(lua, &key)
                })?
            }
            "set_value" if character => {
                lua.create_function(move |lua, (_, key, text): (AnyUserData, String, String)| {
                    if !avatar || key.is_empty() || key.len() > 128 || text.len() > 2048 {
                        return Err(mlua::Error::runtime("invalid character value"));
                    }
                    let table: Table = lua.named_registry_value("crt.values")?;
                    table.raw_set(key, text)
                })?
            }
            _ => return Ok(Value::Nil),
        };
        Ok(Value::Function(function))
    }
}

impl UserData for Handle {
    fn add_methods<'lua, M: UserDataMethods<'lua, Self>>(m: &mut M) {
        m.add_meta_method(MetaMethod::Index, |lua, this, name: String| match lua
            .named_registry_value::<Option<Function>>("crt.live")?
        {
            Some(live) => live.call::<_, Value>((lua.create_userdata(this.clone())?, name)),
            None => this.card(lua, &name),
        });
        m.add_meta_method(MetaMethod::Eq, |_, a, b: AnyUserData| {
            let b = b.borrow::<Handle>()?;
            Ok(a.who == b.who && a.kind == b.kind && a.name == b.name)
        });
    }
}

/// `Monster:get_type()`.
#[derive(Clone)]
pub(crate) struct MonsterType(pub(crate) String, pub(crate) Option<(i32, i32)>);
impl UserData for MonsterType {
    fn add_methods<'lua, M: UserDataMethods<'lua, Self>>(m: &mut M) {
        m.add_method("str", |_, id, ()| Ok(id.0.clone()));
        m.add_method("obj", |lua, id, ()| {
            let (difficulty, base) =
                id.1.ok_or_else(|| mlua::Error::runtime("monster type details unavailable"))?;
            let obj = lua.create_table()?;
            obj.raw_set("difficulty", difficulty)?;
            obj.raw_set("difficulty_base", base)?;
            Ok(obj)
        });
        m.add_meta_method(MetaMethod::ToString, |_, id, ()| Ok(id.0.clone()));
        m.add_meta_method(MetaMethod::Eq, |_, a, b: AnyUserData| {
            Ok(a.0 == b.borrow::<MonsterType>()?.0)
        });
    }
}

/// Any BN `*_id`: the string it was made from.
#[derive(Clone)]
pub(crate) struct Id(pub(crate) String);
impl Id {
    pub(crate) fn new(id: impl Into<String>) -> Self {
        Self(id.into())
    }
}
impl UserData for Id {
    fn add_methods<'lua, M: UserDataMethods<'lua, Self>>(m: &mut M) {
        m.add_method("str", |_, id, ()| Ok(id.0.clone()));
        m.add_meta_method(MetaMethod::ToString, |_, id, ()| Ok(id.0.clone()));
        m.add_meta_method(MetaMethod::Eq, |_, a, b: AnyUserData| {
            Ok(a.0 == b.borrow::<Id>()?.0)
        });
    }
}

/// BN `TimeDuration`, in whole turns (seconds).
#[derive(Clone, Copy)]
pub(crate) struct Turns(pub(crate) i64);
impl UserData for Turns {
    fn add_methods<'lua, M: UserDataMethods<'lua, Self>>(m: &mut M) {
        for (name, unit) in DURATIONS {
            m.add_method(name.replace("from_", "to_"), move |_, t, ()| Ok(t.0 / unit));
        }
        m.add_meta_method(MetaMethod::Eq, |_, a, b: AnyUserData| {
            Ok(a.0 == b.borrow::<Turns>()?.0)
        });
    }
}

const DURATIONS: [(&str, i64); 6] = [
    ("from_turns", 1),
    ("from_seconds", 1),
    ("from_minutes", 60),
    ("from_hours", 3600),
    ("from_days", 86_400),
    ("from_weeks", 604_800),
];

/// BN `units::energy`, in joules.
#[derive(Clone, Copy)]
pub(crate) struct Energy(pub(crate) i64);
impl UserData for Energy {
    fn add_methods<'lua, M: UserDataMethods<'lua, Self>>(m: &mut M) {
        m.add_method("to_joule", |_, e, ()| Ok(e.0));
        m.add_method("to_kilojoule", |_, e, ()| Ok(e.0 / 1000));
        m.add_meta_method(MetaMethod::Eq, |_, a, b: AnyUserData| {
            Ok(a.0 == b.borrow::<Energy>()?.0)
        });
    }
}

/// The classes of BN ids that a script may make with `new`.
const ID_CLASSES: [&str; 15] = [
    "BionicDataId",
    "BodyPartTypeId",
    "EffectTypeId",
    "FactionId",
    "FieldTypeId",
    "ItypeId",
    "JsonFlagId",
    "MaterialTypeId",
    "MonsterTypeId",
    "MoraleTypeDataId",
    "MutationBranchId",
    "SkillId",
    "SpeciesTypeId",
    "TrapId",
    "VitaminId",
];

/// The type constructors and `gapi.get_avatar` that every script has. A rule
/// that limits a bundled mod replaces its own global afterwards.
pub(in crate::catalog::mods::lua) fn install(lua: &Lua) -> mlua::Result<()> {
    let globals = lua.globals();
    for class in ID_CLASSES {
        let table = lua.create_table()?;
        table.raw_set(
            "new",
            lua.create_function(|lua, id: String| {
                if id.len() > 128 {
                    return Err(mlua::Error::runtime("invalid id"));
                }
                lua.create_userdata(Id(id))
            })?,
        )?;
        globals.raw_set(class, table)?;
    }
    let duration = lua.create_table()?;
    for (name, unit) in DURATIONS {
        duration.raw_set(
            name,
            lua.create_function(move |_, n: i64| Ok(Turns(n.saturating_mul(unit))))?,
        )?;
    }
    globals.raw_set("TimeDuration", duration)?;
    let energy = lua.create_table()?;
    for (name, unit) in [("from_joule", 1), ("from_kilojoule", 1000)] {
        energy.raw_set(
            name,
            lua.create_function(move |_, n: i64| Ok(Energy(n.saturating_mul(unit))))?,
        )?;
    }
    globals.raw_set("Energy", energy)?;
    // BN enums read as their own names.
    let flags = lua.create_table()?;
    let meta = lua.create_table()?;
    meta.raw_set(
        "__index",
        lua.create_function(|_, (_, name): (Table, String)| Ok(name))?,
    )?;
    flags.set_metatable(Some(meta));
    globals.raw_set("MonsterFlag", flags)?;
    let gapi: Table = globals.raw_get("gapi")?;
    gapi.raw_set(
        "get_avatar",
        lua.create_function(|lua, ()| lua.create_userdata(Handle::avatar()))?,
    )
}
