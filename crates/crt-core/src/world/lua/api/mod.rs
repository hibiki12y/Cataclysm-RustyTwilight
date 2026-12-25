//! The objects of the world as Lua scripts see them: BN's `Creature`,
//! `Character`, `Npc`, `Monster` and `Item`.
//!
//! # How a script reaches the world
//!
//! A script holds a [`Handle`]: who the object is, never a copy of its state.
//! While a hook or callback runs, [`Live`] lends the world to the VM with a
//! scoped function, so that a method reads the present state and sees what the
//! same script changed before. The first method that writes copies the world.
//! When the event fails, the copy comes back and the event left no trace,
//! the same unit that BN's stored values already have. Randomness comes from
//! the seeded helpers of the world, so a replay gives the same result.
//! Hooks do not nest: what a script changes sets off no further hook (BN
//! does). The wave `gates::LUA_LIVE_API` opens all of this; older saves keep
//! the handles that only name their object.
//!
//! Every script that the world starts gets the world: the hooks of the bus,
//! the entries of the BN data tables and the item callbacks of general mods.
//! Loading, saving and the arrival in another zone run without it (their
//! handles answer only what names the object), so that a load replays to the
//! same state.
//!
//! # Adding a method (the lanes that follow)
//!
//! 1. Pick the BN class that declares it (`bn_methods.txt`). A file in this
//!    directory holds the methods of one class or one theme of a class; a new
//!    file exports `METHODS` and gets one row in [`CLASSES`].
//! 2. Write `fn name<'lua>(c: &mut Cx<'_, '_, 'lua>, a: Args<'lua>) ->
//!    Ret<'lua>` and list it with [`read`] or [`write`]. A method that changes
//!    the world **must** use `write`, or a failed script keeps its change.
//!    Get arguments with `c.args`, answer with `c.ret`.
//! 3. Change the world through the rule that the game itself uses (damage,
//!    doses, item moves). Never assign state past it. An object kind that the
//!    rule does not cover is `c.unsupported()`, never a silent no-op.
//! 4. Never hold the world while you call back into Lua (a predicate argument
//!    would need a second borrow). Such methods stay unsupported.
//! 5. Delete the line from `unsupported.txt`. A method that lives elsewhere
//!    (a plain type, a library) goes in [`ELSEWHERE`]. The test
//!    `every_bn_method_is_accounted_for` fails when a BN method is in neither
//!    place or in both. After BN's `lua_annotations.lua` changes, run that
//!    test with `CRT_LUA_API_UPDATE=1` to write `bn_methods.txt` again.
//! 6. Test with real bound objects (AGENTS.md): see `tests.rs`, which loads a
//!    mod script, starts a campaign and lets the game raise the hook.

mod character;
mod creature;
mod item;
#[cfg(test)]
mod tests;

use crate::mods::{Handle, LiveWorld, Session, Who};
use crate::world::{gates, World};
use mlua::{AnyUserData, FromLuaMulti, Function, IntoLua, Lua, MultiValue, Value};
use std::cell::{Cell, RefCell};

pub(in crate::world) type Args<'lua> = MultiValue<'lua>;
pub(in crate::world) type Ret<'lua> = mlua::Result<Value<'lua>>;
type Run = for<'c, 'w, 'lua> fn(&mut Cx<'c, 'w, 'lua>, Args<'lua>) -> Ret<'lua>;

/// One method of a BN class.
pub(super) struct Method {
    name: &'static str,
    /// It changes the world.
    write: bool,
    run: Run,
}

pub(super) const fn read(name: &'static str, run: Run) -> Method {
    Method {
        name,
        write: false,
        run,
    }
}

pub(super) const fn write(name: &'static str, run: Run) -> Method {
    Method {
        name,
        write: true,
        run,
    }
}

/// The methods of each BN class. A class may have several rows.
const CLASSES: &[(&str, &[Method])] = &[
    ("Creature", creature::METHODS),
    ("Character", character::METHODS),
    ("Monster", creature::MONSTER),
    ("Item", item::METHODS),
];

/// Methods of BN that CRT has outside this table: the plain types, libraries
/// and the handles of other rules.
#[cfg(test)]
const ELSEWHERE: &[(&str, &[&str])] = &[
    ("Character", &["assign_lua_activity"]),
    (
        "Tripoint",
        &[
            "new",
            "x",
            "y",
            "z",
            "raw",
            "to_ms",
            "to_omt",
            "project_combine",
            "rl_dist",
        ],
    ),
    ("TripointAbsMs", &["x", "y", "z"]),
    ("gapi", &["add_msg", "get_avatar"]),
    ("gdebug", &["log_info"]),
    (
        "TimeDuration",
        &[
            "to_turns",
            "to_seconds",
            "to_minutes",
            "to_hours",
            "to_days",
            "to_weeks",
        ],
    ),
    ("Energy", &["to_joule", "to_kilojoule"]),
];

/// BN's methods that CRT does not run, `Class.method` on each line.
const UNSUPPORTED: &str = include_str!("unsupported.txt");

fn unsupported_method(class: &str, name: &str) -> bool {
    UNSUPPORTED.lines().any(|line| {
        line.split_once('.')
            .is_some_and(|(c, n)| c == class && n == name)
    })
}

pub(super) fn missing(class: &str, name: &str) -> mlua::Error {
    mlua::Error::runtime(format!(
        "CRT does not support the Lua method {class}:{name}"
    ))
}

/// The method that an object of these classes has, and its number.
fn lookup(classes: &[&str], name: &str) -> Option<i64> {
    classes.iter().find_map(|class| {
        CLASSES
            .iter()
            .enumerate()
            .filter(|(_, (c, _))| c == class)
            .find_map(|(t, (_, methods))| {
                let m = methods.iter().position(|m| m.name == name)?;
                Some((t * 1000 + m) as i64)
            })
    })
}

fn method(id: i64) -> Option<(&'static str, &'static Method)> {
    let (class, methods) = CLASSES.get(usize::try_from(id / 1000).ok()?)?;
    Some((class, methods.get(usize::try_from(id % 1000).ok()?)?))
}

/// The objects that an event is about, for the handles that do not say.
#[derive(Clone, Copy, Debug, Default)]
pub(in crate::world) struct Subject {
    pub monster: Option<usize>,
    pub npc: Option<u32>,
    pub item: Option<u64>,
}

impl Subject {
    pub(in crate::world) fn monster(slot: impl Into<Option<usize>>) -> Self {
        Self {
            monster: slot.into(),
            ..Self::default()
        }
    }
    pub(in crate::world) fn npc(id: u32) -> Self {
        Self {
            npc: Some(id),
            ..Self::default()
        }
    }
    pub(in crate::world) fn item(id: impl Into<Option<u64>>) -> Self {
        Self {
            item: id.into(),
            ..Self::default()
        }
    }
}

/// The world while a script runs.
struct Live<'w, 'a> {
    world: RefCell<&'w mut World<'a>>,
    subject: Subject,
    backup: RefCell<Option<Box<World<'a>>>>,
    failed: Cell<bool>,
}

impl LiveWorld for Live<'_, '_> {
    fn call<'lua>(&self, lua: &'lua Lua, f: &Function<'lua>, argument: Value<'lua>) -> Ret<'lua> {
        let result = lua.scope(|scope| {
            let find = scope.create_function(|lua, (this, name): (AnyUserData, String)| {
                find(lua, &this, &name)
            })?;
            let invoke = scope.create_function(|lua, args: MultiValue| self.invoke(lua, args))?;
            lua.set_named_registry_value("crt.live", find)?;
            lua.set_named_registry_value("crt.invoke", invoke)?;
            let result = f.call::<_, Value>(argument);
            lua.unset_named_registry_value("crt.live")?;
            lua.unset_named_registry_value("crt.invoke")?;
            result
        });
        if result.is_err() {
            self.fail();
        }
        result
    }
    fn fail(&self) {
        self.failed.set(true);
    }
}

/// `__index` of a handle while the world is at hand.
fn find<'lua>(lua: &'lua Lua, this: &AnyUserData<'lua>, name: &str) -> Ret<'lua> {
    let handle = this.borrow::<Handle>()?.clone();
    let classes = handle.who.classes();
    if let Some(id) = lookup(classes, name) {
        let function = lua.create_function(move |lua, mut args: MultiValue| {
            args.push_front(Value::Integer(id));
            lua.named_registry_value::<Function>("crt.invoke")?
                .call::<_, Value>(args)
        })?;
        return Ok(Value::Function(function));
    }
    if let Some(class) = classes.iter().find(|c| unsupported_method(c, name)) {
        return Err(missing(class, name));
    }
    handle.card(lua, name)
}

impl<'a> Live<'_, 'a> {
    fn invoke<'lua>(&self, lua: &'lua Lua, mut args: MultiValue<'lua>) -> Ret<'lua> {
        let id = match args.pop_front() {
            Some(Value::Integer(id)) => id,
            _ => return Err(mlua::Error::runtime("unknown method")),
        };
        let (class, m) = method(id).ok_or_else(|| mlua::Error::runtime("unknown method"))?;
        let this = match args.pop_front() {
            Some(Value::UserData(u)) => u.borrow::<Handle>().ok().map(|h| h.clone()),
            _ => None,
        };
        let handle = this
            .filter(|h| h.who.classes().contains(&class))
            .ok_or_else(|| {
                mlua::Error::runtime(format!("call {class}:{} with ':' on its object", m.name))
            })?;
        let mut world = self
            .world
            .try_borrow_mut()
            .map_err(|_| mlua::Error::runtime("a method cannot run inside another"))?;
        let world: &mut World<'a> = &mut world;
        if m.write && self.backup.borrow().is_none() {
            *self.backup.borrow_mut() = Some(Box::new(world.clone()));
        }
        let mut cx = Cx {
            lua,
            world,
            who: handle.who,
            handle,
            subject: self.subject,
            name: m.name,
        };
        (m.run)(&mut cx, args)
    }
}

/// What a method works with.
pub(in crate::world) struct Cx<'c, 'w, 'lua> {
    pub lua: &'lua Lua,
    pub world: &'c mut World<'w>,
    pub who: Who,
    pub handle: Handle,
    subject: Subject,
    name: &'static str,
}

impl<'lua> Cx<'_, '_, 'lua> {
    pub(super) fn args<T: FromLuaMulti<'lua>>(&self, args: Args<'lua>) -> mlua::Result<T> {
        T::from_lua_multi(args, self.lua)
    }
    pub(super) fn ret(&self, value: impl IntoLua<'lua>) -> Ret<'lua> {
        value.into_lua(self.lua)
    }
    pub(super) fn nil(&self) -> Ret<'lua> {
        Ok(Value::Nil)
    }
    pub(super) fn object(&self, handle: Handle) -> Ret<'lua> {
        self.ret(self.lua.create_userdata(handle)?)
    }
    fn class(&self) -> &'static str {
        self.who.classes()[0]
    }
    /// The object is of a kind that the rule of this method does not cover.
    pub(super) fn unsupported(&self) -> mlua::Error {
        missing(self.class(), self.name)
    }
    pub(super) fn error(&self, what: impl std::fmt::Display) -> mlua::Error {
        mlua::Error::runtime(format!("{}:{}: {what}", self.class(), self.name))
    }
    /// The survivor, for the methods that no other character has.
    pub(super) fn avatar(&self) -> mlua::Result<()> {
        match self.who {
            Who::Avatar => Ok(()),
            _ => Err(self.unsupported()),
        }
    }
    /// The index of the monster, if it is still in this zone.
    pub(super) fn find_monster(&self) -> Option<usize> {
        let Who::Monster(slot) = self.who else {
            return None;
        };
        let index = self.world.monster_index(slot.or(self.subject.monster)?)?;
        let kind = self.world.zombies[index].kind.id();
        (self.handle.kind.is_empty() || self.handle.kind == kind).then_some(index)
    }
    pub(super) fn monster(&self) -> mlua::Result<usize> {
        self.find_monster()
            .ok_or_else(|| self.error("the monster is gone"))
    }
    /// The id of the NPC, by its handle, the event or its name.
    pub(super) fn npc(&self) -> mlua::Result<u32> {
        let Who::Npc(id) = self.who else {
            return Err(self.unsupported());
        };
        id.or(self.subject.npc)
            .or_else(|| {
                let zone = self.world.active_zone();
                self.world
                    .npcs()
                    .find(|n| n.zone == zone && n.name == self.handle.name)
                    .map(|n| n.id)
            })
            .filter(|&id| self.world.npc(id).is_some())
            .ok_or_else(|| self.error("the game does not say which NPC"))
    }
    /// The physical id of the item.
    pub(super) fn item(&self) -> mlua::Result<u64> {
        let Who::Item(id) = self.who else {
            return Err(self.unsupported());
        };
        id.or(self.subject.item)
            .filter(|&id| self.world.instance(id).is_some())
            .ok_or_else(|| self.error("the game does not have this item"))
    }
}

impl<'a> World<'a> {
    /// Run scripts of the session with the world at hand. Before the wave of
    /// live objects the session runs alone, as it did.
    pub(in crate::world) fn lua_run<T>(
        &mut self,
        subject: Subject,
        run: impl FnOnce(&mut Session, Option<&dyn LiveWorld>) -> T,
    ) -> Option<T> {
        let live = self.in_wave(gates::LUA_LIVE_API);
        let session = self.lua_session.as_mut()?;
        if !live || session.busy {
            return Some(run(session, None));
        }
        let mut next = session.clone();
        session.busy = true;
        let live = Live {
            world: RefCell::new(self),
            subject,
            backup: RefCell::new(None),
            failed: Cell::new(false),
        };
        let result = run(&mut next, Some(&live));
        let Live { backup, failed, .. } = live;
        if let Some(backup) = backup.into_inner().filter(|_| failed.get()) {
            *self = *backup;
        }
        next.busy = false;
        self.lua_session = Some(next);
        Some(result)
    }
}
