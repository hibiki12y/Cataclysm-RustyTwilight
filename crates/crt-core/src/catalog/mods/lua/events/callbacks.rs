//! Only the original test kit can be requested at startup. Later callbacks
//! receive read-only projections and can ask one question or write messages.
use super::{
    checked, dispatch, registry::call, skills::line, storage::Tripoint, Handle, LiveWorld, Program,
    Session,
};
use anyhow::{ensure, Result};
use mlua::{AnyUserData, Error, Function, Lua, Table, UserData, UserDataMethods, Value};
use std::collections::BTreeSet;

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

/// Map a BN item/bionic callback hook name to its `game.*_functions` table.
pub(in crate::catalog::mods::lua) fn group_for_hook(hook: &str) -> Option<&'static str> {
    GROUPS
        .iter()
        .find(|(_, _, hooks)| hooks.contains(&hook))
        .map(|(group, _, _)| *group)
}

/// Install the five empty callback tables on `game` and in the Lua registry
/// for any mod (without restricting `ItypeId`/`BionicDataId`), preserving any
/// table already placed on `game`.
#[allow(dead_code)]
pub(in crate::catalog::mods::lua) fn install_tables(lua: &Lua) -> mlua::Result<()> {
    let game: Table = lua.globals().raw_get("game")?;
    for (name, _, _) in GROUPS {
        let t = match game.raw_get::<_, Value>(name)? {
            Value::Table(existing) => existing,
            _ => {
                let created = lua.create_table()?;
                game.raw_set(name, created.clone())?;
                created
            }
        };
        lua.set_named_registry_value(name, t)?;
    }
    Ok(())
}

/// Collect deterministic `<group>.<id>.<hook>` names for every callback entry
/// registered by a mod, suitable for including in a mod fingerprint.
#[allow(dead_code)]
pub(in crate::catalog::mods::lua) fn registered_hooks(lua: &Lua) -> mlua::Result<BTreeSet<String>> {
    let mut out = BTreeSet::new();
    for (group, _, hooks) in GROUPS {
        let Ok(targets) = lua.named_registry_value::<Table>(group) else {
            continue;
        };
        for pair in targets.pairs::<String, Value>() {
            let (id, val) = pair?;
            let Value::Table(handlers) = val else {
                continue;
            };
            for entry in handlers.pairs::<String, Value>() {
                let (hook, f) = entry?;
                if matches!(f, Value::Function(_)) && hooks.contains(&hook.as_str()) {
                    out.insert(format!("{group}.{id}.{hook}"));
                }
            }
        }
    }
    Ok(out)
}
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
    pub damage: (i32, i32),
}
impl Callback<'_> {
    fn run_with(
        &self,
        lua: &Lua,
        answer: bool,
        strict: bool,
        live: Option<&dyn LiveWorld>,
    ) -> mlua::Result<(Option<String>, bool, Vec<String>)> {
        let group = if strict {
            GROUPS
                .iter()
                .find(|(_, ids, hooks)| ids.contains(&self.id) && hooks.contains(&self.hook))
                .ok_or_else(|| Error::runtime("unknown event target"))?
                .0
        } else {
            let Some(group) = group_for_hook(self.hook) else {
                return Ok((None, true, Vec::new()));
            };
            group
        };
        let targets: Table = if strict {
            lua.named_registry_value(group)?
        } else {
            match lua.named_registry_value::<Value>(group)? {
                Value::Table(t) => t,
                _ => {
                    let game: Value = lua.globals().raw_get("game")?;
                    let Value::Table(g) = game else {
                        return Ok((None, true, Vec::new()));
                    };
                    match g.raw_get::<_, Value>(group)? {
                        Value::Table(t) => t,
                        _ => return Ok((None, true, Vec::new())),
                    }
                }
            }
        };
        let f: Function = if strict {
            let entry: Table = targets.raw_get(self.id)?;
            entry.raw_get(self.hook)?
        } else {
            let Value::Table(entry) = targets.raw_get::<_, Value>(self.id)? else {
                return Ok((None, true, Vec::new()));
            };
            match entry.raw_get::<_, Value>(self.hook)? {
                Value::Function(f) => f,
                _ => return Ok((None, true, Vec::new())),
            }
        };
        let log: Table = lua.named_registry_value("crt.log")?;
        super::clear_list(&log)?;
        let api: Table = lua.globals().raw_get("gapi")?;
        let user = lua.create_table()?;
        user.raw_set("name", "survivor")?;
        lua.set_named_registry_value("crt.user", user.clone())?;
        // The test kit has its own view of the survivor. Every other mod
        // gets the object.
        let live = live.filter(|_| !strict);
        if live.is_none() {
            api.raw_set(
                "get_avatar",
                lua.create_function(|lua, ()| lua.named_registry_value::<Table>("crt.user"))?,
            )?;
        }
        lua.set_named_registry_value("crt.confirm", answer)?;
        let params = lua.create_table()?;
        match live {
            Some(_) => params.raw_set("user", lua.create_userdata(Handle::avatar())?)?,
            None => params.raw_set("user", user)?,
        }
        if group == BIONIC {
            params.raw_set("bionic", Device(self.name.to_owned()))?;
        } else if live.is_some() {
            params.raw_set("item", Handle::item(self.id, self.name))?;
        } else {
            params.raw_set("item", Device(self.name.to_owned()))?;
        }
        params.raw_set("move_cost", crate::MOVES_PER_TURN)?;
        params.raw_set("pos", Tripoint(self.pos.0, self.pos.1, self.pos.2))?;
        params.raw_set("old_damage", self.damage.0)?;
        params.raw_set("new_damage", self.damage.1)?;
        let result = call(live, lua, &f, params)?;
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
    pub(crate) fn has_general_callbacks(&self) -> bool {
        self.programs
            .iter()
            .any(|p| !p.callback_test() && !p.callbacks.is_empty())
    }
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
    pub(crate) fn callback_in_wave(
        &mut self,
        c: Callback<'_>,
        answer: bool,
        all_mods: bool,
    ) -> Result<(Option<String>, bool)> {
        self.callback_live(c, answer, all_mods, None)
    }
    pub(crate) fn callback_live(
        &mut self,
        c: Callback<'_>,
        answer: bool,
        all_mods: bool,
        live: Option<&dyn LiveWorld>,
    ) -> Result<(Option<String>, bool)> {
        if self.busy {
            return Ok((None, true));
        }
        let mut question = None;
        let mut ok = true;
        let mut ran_any = false;
        let mut notes = Vec::new();
        let group = group_for_hook(c.hook);
        let key = group.map(|g| format!("{g}.{}.{}", c.id, c.hook));
        for p in self.programs.iter() {
            let strict = p.callback_test();
            if !strict && (!all_mods || !key.as_ref().is_some_and(|k| p.callbacks.contains(k))) {
                continue;
            }
            let lua = p.start()?;
            if !strict {
                checked(install_tables(&lua))?;
                let hooks = checked(registered_hooks(&lua))?;
                if !key.as_ref().is_some_and(|k| hooks.contains(k)) {
                    continue;
                }
            }
            let (q, allow, lines) = checked(c.run_with(&lua, answer, strict, live))?;
            ran_any = true;
            if question.is_none() {
                question = q;
            }
            ok &= allow;
            for s in lines {
                notes.push(format!("{}: {s}", p.id));
            }
        }
        ensure!(ran_any || all_mods, "item callbacks disabled");
        for note in notes {
            self.message(note);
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::mods::lua::events::registry::Calls;

    fn make_lua_with_tables(script: &str) -> Lua {
        let lua = crate::catalog::mods::lua::sandbox("custom_item_mod", true).unwrap();
        install_tables(&lua).unwrap();
        lua.load(script).exec().unwrap();
        lua
    }

    /// Why: `lua-hook-bus-items` opens the five item/bionic callback tables
    /// (`iwearable_functions`, `iwieldable_functions`, `iequippable_functions`,
    /// `istate_functions`, `bionic_functions`) for mods other than
    /// `callback_lua_test`, preserving `on_drop` veto semantics and collecting
    /// deterministic `<group>.<id>.<hook>` names for fingerprinting.
    #[test]
    fn non_test_mod_runs_item_and_bionic_table_callbacks() {
        let lua = make_lua_with_tables(
            r#"
            game.iwearable_functions["hat_test"] = {
                can_wear = function(params)
                    gapi.add_msg("check " .. params.item:name())
                    return false
                end,
                on_wear = function(params)
                    gapi.add_msg("wore " .. params.item:name())
                end,
            }
            game.istate_functions["rock"] = {
                on_drop = function(params)
                    gapi.add_msg("veto drop " .. params.item:name())
                    return true
                end,
            }
            "#,
        );
        let names = registered_hooks(&lua).unwrap();
        assert!(names.contains("iwearable_functions.hat_test.can_wear"));
        assert!(names.contains("iwearable_functions.hat_test.on_wear"));
        assert!(names.contains("istate_functions.rock.on_drop"));

        let wear_deny = Callback {
            id: "hat_test",
            name: "test hat",
            hook: "can_wear",
            pos: (1, 2, 0),
            damage: (0, 0),
        };
        let (_, allowed, msgs) = wear_deny.run_with(&lua, true, false, None).unwrap();
        assert!(!allowed);
        assert_eq!(msgs, vec!["[info] check test hat"]);

        let wear_ok = Callback {
            id: "hat_test",
            name: "test hat",
            hook: "on_wear",
            pos: (1, 2, 0),
            damage: (0, 0),
        };
        let (_, allowed, msgs) = wear_ok.run_with(&lua, false, false, None).unwrap();
        assert!(allowed);
        assert_eq!(msgs, vec!["[info] wore test hat"]);

        let drop_veto = Callback {
            id: "rock",
            name: "rock",
            hook: "on_drop",
            pos: (1, 2, 0),
            damage: (0, 0),
        };
        let (_, allowed, msgs) = drop_veto.run_with(&lua, false, false, None).unwrap();
        assert!(!allowed);
        assert_eq!(msgs, vec!["[info] veto drop rock"]);

        // Missing handler in non-strict mode is a clean no-op (allows action).
        let absent = Callback {
            id: "other_item",
            name: "other",
            hook: "on_wear",
            pos: (0, 0, 0),
            damage: (0, 0),
        };
        let (q, allowed, msgs) = absent.run_with(&lua, false, false, None).unwrap();
        assert!(q.is_none() && allowed && msgs.is_empty());

        // Exercise the full Program -> Session::callback_in_wave path.
        let mut prog = Program {
            id: "custom_item_mod".into(),
            expose_hooks: true,
            hooks: BTreeSet::new(),
            entries: std::collections::BTreeMap::new(),
            iuse: BTreeSet::new(),
            ai: BTreeSet::new(),
            callbacks: BTreeSet::new(),
            scripts: vec![(
                "main.lua",
                r#"
                game.iwearable_functions = game.iwearable_functions or {}
                game.iwearable_functions["hat_test"] = {
                    can_wear = function(params)
                        gapi.add_msg("check " .. params.item:name())
                        return false
                    end,
                }
                game.istate_functions = game.istate_functions or {}
                game.istate_functions["rock"] = {
                    on_drop = function(params)
                        gapi.add_msg("veto drop " .. params.item:name())
                        return true
                    end,
                }
                "#
                .into(),
            )],
        };
        let started = prog.start().unwrap();
        install_tables(&started).unwrap();
        let hooks = registered_hooks(&started).unwrap();
        assert!(hooks.contains("iwearable_functions.hat_test.can_wear"));
        assert!(hooks.contains("istate_functions.rock.on_drop"));
        prog.callbacks = hooks;

        let mut session = Session {
            busy: false,
            tables: Default::default(),
            traits: None,
            calls: Calls::default(),
            menu: None,
            appearance: std::sync::Arc::from([]),
            weather: std::sync::Arc::from([]),
            skills: std::sync::Arc::from([]),
            no_practice: false,
            programs: std::sync::Arc::from([prog]),
            storage: crate::catalog::mods::lua::events::Storage::default(),
            rpg: None,
            linked_devices: None,
            messages: std::collections::VecDeque::new(),
            last_weather: None,
            mapgen: std::sync::Arc::from([]),
        };
        assert!(session.has_general_callbacks());
        assert!(!session.has_callbacks());

        // Earlier wave (`all_mods = false`) keeps non-test mods disabled.
        assert!(session
            .callback_in_wave(
                Callback {
                    id: "hat_test",
                    name: "test hat",
                    hook: "can_wear",
                    pos: (0, 0, 0),
                    damage: (0, 0),
                },
                true,
                false,
            )
            .is_err());

        // Current wave (`all_mods = true`) fires `can_wear` and `on_drop` and
        // tags messages with the actual mod id.
        let (_, allowed_new) = session
            .callback_in_wave(
                Callback {
                    id: "hat_test",
                    name: "test hat",
                    hook: "can_wear",
                    pos: (0, 0, 0),
                    damage: (0, 0),
                },
                true,
                true,
            )
            .unwrap();
        assert!(!allowed_new);
        assert!(session
            .messages
            .iter()
            .any(|m| m == "custom_item_mod: [info] check test hat"));

        let (_, drop_allowed) = session
            .callback_in_wave(
                Callback {
                    id: "rock",
                    name: "rock",
                    hook: "on_drop",
                    pos: (0, 0, 0),
                    damage: (0, 0),
                },
                false,
                true,
            )
            .unwrap();
        assert!(!drop_allowed);
        assert!(session
            .messages
            .iter()
            .any(|m| m == "custom_item_mod: [info] veto drop rock"));
    }
}
