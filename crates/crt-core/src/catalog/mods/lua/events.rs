//! Recreate script closures from trusted source for each event. Only a small,
//! typed projection of mod_storage lives across turns, saves and world clones.
mod bindings;
mod storage;

use super::{checked, dispatch, LuaRuntime, Program};
use anyhow::{ensure, Context, Result};
pub(super) use bindings::install;
use mlua::{Lua, Table};
use std::{
    collections::{BTreeMap, VecDeque},
    sync::Arc,
};
pub(crate) use storage::Storage;

pub(super) const HOOKS: &[&str] = &[
    "on_character_reset_stats",
    "on_weather_updated",
    "on_game_save",
    "on_game_load",
    "on_creature_spawn",
    "on_creature_loaded",
    "on_monster_spawn",
    "on_monster_loaded",
    "on_npc_spawn",
    "on_npc_loaded",
    "on_mon_death",
    "on_mapgen_postprocess",
];

#[derive(Copy, Clone)]
pub(crate) enum Event<'a> {
    Save,
    Load,
    Monster(&'a str, bool),
    Npc(&'a str, bool),
    Killed(&'a str),
    Map(&'a [u32]),
}

impl Event<'_> {
    fn names(self) -> &'static [&'static str] {
        match self {
            Self::Save => &["on_game_save"],
            Self::Load => &["on_game_load"],
            Self::Monster(_, false) => &["on_creature_spawn", "on_monster_spawn"],
            Self::Monster(_, true) => &["on_creature_loaded", "on_monster_loaded"],
            Self::Npc(_, false) => &["on_creature_spawn", "on_npc_spawn"],
            Self::Npc(_, true) => &["on_creature_loaded", "on_npc_loaded"],
            Self::Killed(_) => &["on_mon_death"],
            Self::Map(_) => &["on_mapgen_postprocess"],
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Session {
    programs: Arc<[Program]>,
    storage: Storage,
    messages: VecDeque<String>,
}

impl Session {
    pub(crate) fn new(runtime: &LuaRuntime) -> Result<Option<Self>> {
        let mut programs = vec![];
        let mut storage = Storage::default();
        for p in &runtime.programs {
            if !p.hooks.iter().any(|h| {
                !matches!(
                    h.as_str(),
                    "on_character_reset_stats" | "on_weather_updated"
                )
            }) {
                continue;
            }
            let lua = p.start()?;
            storage.capture(&p.id, &lua)?;
            programs.push(p.clone());
        }
        Ok((!programs.is_empty()).then(|| Self {
            programs: programs.into(),
            storage,
            messages: VecDeque::new(),
        }))
    }
    pub(crate) fn save(&self) -> Result<Storage> {
        let mut next = self.clone();
        next.emit(Event::Save)?;
        Ok(next.storage)
    }
    pub(crate) fn load(&mut self, saved: &Storage) -> Result<()> {
        saved.check(&self.storage)?;
        self.messages.clear();
        self.storage = saved.clone();
        self.emit(Event::Load)?;
        Ok(())
    }
    pub(crate) fn messages(&self) -> &VecDeque<String> {
        &self.messages
    }
    fn message(&mut self, line: String) {
        if self.messages.len() == 128 {
            self.messages.pop_front();
        }
        self.messages.push_back(line);
    }
    /// A monster has already left the simulation when its death hook runs.
    /// Keep the kill, report hook failures, and discard the rejected edits.
    pub(crate) fn notify_death(&mut self, id: &str) {
        if let Err(e) = self.emit(Event::Killed(id)) {
            self.message(format!(
                "Lua: {}",
                e.to_string()
                    .chars()
                    .take(512)
                    .filter(|c| !c.is_control())
                    .collect::<String>()
            ));
        }
    }
    pub(crate) fn accepts(&self, event: Event<'_>) -> bool {
        self.programs
            .iter()
            .any(|p| event.names().iter().any(|&h| p.hooks.contains(h)))
    }
    pub(crate) fn emit(&mut self, event: Event<'_>) -> Result<BTreeMap<u32, String>> {
        if !self.accepts(event) {
            return Ok(BTreeMap::new());
        }
        let mut storage = self.storage.clone();
        let mut messages = vec![];
        let mut vehicles = BTreeMap::new();
        for p in self.programs.iter() {
            if !event.names().iter().any(|&h| p.hooks.contains(h)) {
                continue;
            }
            let lua = p.start()?;
            storage.apply(&p.id, &lua)?;
            let (changes, log) = checked(run(&lua, event))
                .with_context(|| format!("{} {:?}", p.id, event.names()))?;
            storage.capture(&p.id, &lua)?;
            vehicles.extend(changes);
            messages.extend(log.into_iter().map(|line| format!("{}: {line}", p.id)));
        }
        self.storage = storage;
        for text in messages {
            self.message(text);
        }
        Ok(vehicles)
    }
}

fn run(lua: &Lua, event: Event<'_>) -> mlua::Result<(BTreeMap<u32, String>, Vec<String>)> {
    let log: Table = lua.named_registry_value("crt.log")?;
    log.clear()?;
    let params = lua.create_table()?;
    let map = bindings::parameters(lua, event, &params)?;
    for name in event.names() {
        dispatch(lua, name, params.clone())?;
    }
    let replacements = if let Some(map) = map {
        map.take::<bindings::Map>()?.replacements
    } else {
        BTreeMap::new()
    };
    let messages = log
        .sequence_values::<String>()
        .collect::<mlua::Result<_>>()?;
    Ok((replacements, messages))
}
