//! Only the original test kit can be requested at startup. Later callbacks
//! receive read-only projections and can ask one question or write messages.
use super::{checked, dispatch, skills::line, storage::Tripoint, Program, Session};
use anyhow::{ensure, Context, Result};
use mlua::{AnyUserData, Error, Function, Lua, Table, UserData, UserDataMethods, Value};

pub(super) const ID: &str = "callback_lua_test";
const GENERATOR: &str = "bio_perpetual_test";
const TASTE: &str = "bio_taste_blocker";
const WEAR: &str = "iwearable_functions";
const WIELD: &str = "iwieldable_functions";
const GEAR: &str = "iequippable_functions";
const STATE: &str = "istate_functions";
const BIONIC: &str = "bionic_functions";
const GROUPS: [(&str, &[&str], &[&str]); 5] = [
    (
        WEAR,
        &["hat_hard"],
        &["can_wear", "on_wear", "can_takeoff", "on_takeoff"],
    ),
    (
        WIELD,
        &["stick_long"],
        &["can_wield", "on_wield", "can_unwield", "on_unwield"],
    ),
    (GEAR, &["stick_long", "hat_hard"], &["on_durability_change"]),
    (STATE, &["stick_long"], &["on_tick", "on_pickup", "on_drop"]),
    (
        BIONIC,
        &[GENERATOR, TASTE],
        &["on_activate", "on_deactivate", "on_installed", "on_removed"],
    ),
];
impl Program {
    pub(in crate::catalog::mods::lua) fn callback_test(&self) -> bool {
        self.id == ID
    }
}
struct Id(String);
impl UserData for Id {}
pub(in crate::catalog::mods::lua) fn install(lua: &Lua) -> mlua::Result<()> {
    let game: Table = lua.globals().raw_get("game")?;
    for (name, _, _) in GROUPS {
        let t = lua.create_table()?;
        lua.set_named_registry_value(name, t.clone())?;
        game.raw_set(name, t)?;
    }
    for (name, allowed) in [
        ("BionicDataId", [GENERATOR, TASTE]),
        ("ItypeId", ["stick_long", "hat_hard"]),
    ] {
        let ty = lua.create_table()?;
        ty.raw_set(
            "new",
            lua.create_function(move |_, id: String| {
                if !allowed.contains(&id.as_str()) {
                    return Err(Error::runtime("unapproved callback id"));
                }
                Ok(Id(id))
            })?,
        )?;
        lua.globals().raw_set(name, ty)?;
    }
    Ok(())
}
pub(in crate::catalog::mods::lua) fn validate(lua: &Lua, p: &Program) -> Result<()> {
    ensure!(
        p.hooks.len() == 1
            && p.hooks.contains("on_game_started")
            && p.ai.is_empty()
            && p.iuse.is_empty(),
        "invalid callback hooks"
    );
    for (group, ids, names) in GROUPS {
        let t: Table = checked(lua.named_registry_value(group))?;
        let mut count = 0;
        for pair in t.pairs::<String, Table>() {
            let (id, handlers) = checked(pair)?;
            ensure!(ids.contains(&id.as_str()), "unapproved callback assignment");
            count += 1;
            let mut n = 0;
            for entry in handlers.pairs::<String, Function>() {
                ensure!(
                    names.contains(&checked(entry)?.0.as_str()),
                    "unsupported callback"
                );
                n += 1;
            }
            ensure!(n == names.len(), "missing callback");
        }
        ensure!(count == ids.len(), "incomplete callback registration");
    }
    Ok(())
}
#[derive(Default)]
struct Grant(usize);
impl Grant {
    fn take(&mut self, op: &str, id: AnyUserData) -> mlua::Result<()> {
        let expected = [
            ("item", "stick_long"),
            ("item", "hat_hard"),
            ("install", GENERATOR),
            ("activate", GENERATOR),
            ("toggle", GENERATOR),
            ("install", TASTE),
            ("activate", TASTE),
        ];
        if expected.get(self.0).copied() != Some((op, id.borrow::<Id>()?.0.as_str())) {
            return Err(Error::runtime("unapproved callback grant"));
        }
        self.0 += 1;
        Ok(())
    }
}
impl UserData for Grant {
    fn add_methods<'lua, M: UserDataMethods<'lua, Self>>(m: &mut M) {
        m.add_method_mut("create_item", |_, g, (id, n): (AnyUserData, u32)| {
            if n != 1 {
                return Err(Error::runtime("invalid grant count"));
            }
            g.take("item", id)
        });
        m.add_method_mut("add_bionic", |_, g, id: AnyUserData| g.take("install", id));
        m.add_method("has_bionic", |_, g, id: AnyUserData| {
            Ok(match id.borrow::<Id>()?.0.as_str() {
                GENERATOR => g.0 >= 3,
                TASTE => g.0 >= 6,
                _ => false,
            })
        });
        m.add_method_mut("activate_bionic", |_, g, id: AnyUserData| {
            g.take("activate", id)?;
            Ok(true)
        });
        m.add_method_mut("toggle_safe_fuel_mod", |_, g, id: AnyUserData| {
            g.take("toggle", id)
        });
    }
}
struct Device(String);
impl UserData for Device {
    fn add_methods<'lua, M: UserDataMethods<'lua, Self>>(m: &mut M) {
        m.add_method("info", |_, v, ()| Ok(Self(v.0.clone())));
        m.add_method("name", |_, v, ()| Ok(v.0.clone()));
        m.add_method("tname", |_, v, _: (i32, bool, i32)| Ok(v.0.clone()));
    }
}
pub(crate) struct Callback<'a> {
    pub id: &'a str,
    pub name: &'a str,
    pub hook: &'static str,
    pub pos: (i32, i32, i32),
    pub damage: (u32, u32),
}
impl Callback<'_> {
    fn run(&self, lua: &Lua, answer: bool) -> mlua::Result<(Option<String>, bool, Vec<String>)> {
        let group = GROUPS
            .iter()
            .find(|(_, ids, hooks)| ids.contains(&self.id) && hooks.contains(&self.hook))
            .ok_or_else(|| Error::runtime("unknown event target"))?
            .0;
        let targets: Table = lua.named_registry_value(group)?;
        let entry: Table = targets.raw_get(self.id)?;
        let f: Function = entry.raw_get(self.hook)?;
        let log: Table = lua.named_registry_value("crt.log")?;
        log.clear()?;
        let api: Table = lua.globals().raw_get("gapi")?;
        let user = lua.create_table()?;
        user.raw_set("name", "survivor")?;
        lua.set_named_registry_value("crt.user", user.clone())?;
        api.raw_set(
            "get_avatar",
            lua.create_function(|lua, ()| lua.named_registry_value::<Table>("crt.user"))?,
        )?;
        lua.set_named_registry_value("crt.confirm", answer)?;
        let params = lua.create_table()?;
        params.raw_set("user", user)?;
        params.raw_set(
            if group == BIONIC { "bionic" } else { "item" },
            Device(self.name.to_owned()),
        )?;
        params.raw_set("move_cost", crate::MOVES_PER_TURN)?;
        params.raw_set("pos", Tripoint(self.pos.0, self.pos.1, self.pos.2))?;
        params.raw_set("old_damage", self.damage.0)?;
        params.raw_set("new_damage", self.damage.1)?;
        let result = f.call::<_, Value>(params)?;
        let question = lua
            .named_registry_value::<Option<String>>("crt.question")?
            .map(line)
            .transpose()?;
        let can = match (self.hook, result) {
            // item::on_drop treats true as a veto. Equipment checks use
            // the opposite convention.
            ("on_drop", Value::Boolean(prevented)) => !prevented,
            (name, Value::Boolean(allowed)) if name.starts_with("can_") => allowed,
            (name, Value::Nil) if !name.starts_with("can_") && name != "on_drop" => true,
            _ => return Err(Error::runtime("invalid callback result")),
        };
        let messages = log
            .sequence_values::<String>()
            .collect::<mlua::Result<_>>()?;
        Ok((question, can, messages))
    }
}
impl Session {
    pub(crate) fn has_callbacks(&self) -> bool {
        self.programs.iter().any(Program::callback_test)
    }
    pub(crate) fn callback_start(&self) -> Result<bool> {
        let Some(p) = self.programs.iter().find(|p| p.callback_test()) else {
            return Ok(false);
        };
        let lua = p.start()?;
        let api: Table = checked(lua.globals().raw_get("gapi"))?;
        let grant = checked(lua.create_userdata(Grant::default()))?;
        checked(lua.set_named_registry_value("crt.grants", grant.clone()))?;
        checked(api.raw_set(
            "get_avatar",
            checked(
                lua.create_function(|lua, ()| {
                    lua.named_registry_value::<AnyUserData>("crt.grants")
                }),
            )?,
        ))?;
        checked(dispatch(
            &lua,
            "on_game_started",
            checked(lua.create_table())?,
        ))?;
        ensure!(
            checked(grant.take::<Grant>())?.0 == 7,
            "incomplete callback grant"
        );
        Ok(true)
    }
    pub(crate) fn callback(
        &mut self,
        c: Callback<'_>,
        answer: bool,
    ) -> Result<(Option<String>, bool)> {
        let p = self
            .programs
            .iter()
            .find(|p| p.callback_test())
            .context("item callbacks disabled")?;
        let lua = p.start()?;
        let (question, ok, lines) = checked(c.run(&lua, answer))?;
        for s in lines {
            self.message(format!("{ID}: {s}"));
        }
        Ok((question, ok))
    }
}
impl Session {
    pub(crate) fn repeat_tick(&mut self, count: u64) {
        if let Some(text) = self
            .messages
            .back()
            .filter(|s| s.starts_with(ID) && s.contains(" ticks at "))
            .cloned()
        {
            for _ in 1..count {
                self.message(text.clone())
            }
        }
    }
}
