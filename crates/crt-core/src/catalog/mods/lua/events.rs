//! Recreate script closures from trusted source for each event. Only a small,
//! typed projection of mod_storage lives across turns, saves and world clones.
mod ai;
mod bindings;
pub(super) use ai::{install_ai, validate_ai};
pub(crate) use ai::{AiDefinition, AiState, AiTurn};
pub(super) mod callbacks;
pub(crate) use callbacks::Callback;
mod character;
pub(crate) use character::{
    CharacterEvent, ConsumeOverrides, ConsumeParams, CraftResultParams, MoveParams,
};
pub(super) mod civilians;
pub(crate) use civilians::CivilianTurn;
mod creature;
pub(in crate::catalog::mods::lua) use creature::monster_ids;
pub(crate) use creature::CreatureEvent;
pub(super) mod drones;
pub(crate) use drones::{DroneBirth, DroneOrder};
mod devices;
mod ebook;
mod handle;
mod item_use;
mod mapgen;
pub(super) mod registry;
mod remote;
pub(super) mod rpg;
pub(crate) use devices::{DeviceEffect, DeviceUse};
pub(crate) use handle::{Energy, Handle, Id, MonsterType, Turns, Who};
pub(crate) use item_use::HAIRCUT;
pub(super) use item_use::{appearance, item_actions, Appearance};
pub use rpg::RpgProgress;
mod dialogue;
pub use dialogue::{LuaConversation, LuaMenu};
mod examine;
pub(crate) use examine::MonsterRef;
pub use examine::{ExamineEntry, ExamineOutcome};
mod skills;
mod storage;
pub(super) use skills::prepare_ui;
pub use skills::SkillDisplay;
mod tables;
pub(super) use tables::install as install_tables;
pub(crate) use tables::{Called, LuaActivity};
pub(super) mod traps;
mod weather;
mod world;
use registry::Hook;
pub(crate) use registry::{Answer, Calls, Reply, Row, Stop};
pub(crate) use traps::{TrapCall, TrapResponse};

use super::{checked, dispatch, LuaRuntime, Program};
use anyhow::{ensure, Context, Result};
pub(super) use bindings::install;
use mlua::Function;
use mlua::{Lua, Table};
use registry::call;
pub(crate) use registry::LiveWorld;
pub(in crate::catalog::mods::lua) use registry::{clear_list, clear_table};
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    sync::Arc,
};
pub(crate) use storage::{Storage, Tripoint};

/// Every hook name of BN. A package that adds a call changes its row from
/// `waiting` to `since` with its own gate.
pub(super) const HOOKS: &[Hook] = &[
    // Called in every campaign.
    Hook::now("on_character_reset_stats"),
    Hook::now("on_weather_updated"),
    Hook::now("on_game_save"),
    Hook::now("on_game_load"),
    Hook::now("on_creature_spawn"),
    Hook::now("on_creature_loaded"),
    Hook::now("on_monster_spawn"),
    Hook::now("on_monster_loaded"),
    Hook::now("on_npc_spawn"),
    Hook::now("on_npc_loaded"),
    Hook::now("on_game_started"),
    Hook::now("on_try_npc_interaction"),
    Hook::now("on_npc_interaction"),
    Hook::now("on_dialogue_start"),
    Hook::now("on_dialogue_option"),
    Hook::now("on_dialogue_end"),
    Hook::now("on_mon_death"),
    Hook::now("on_character_death"),
    Hook::now("on_character_display_skill_action"),
    Hook::now("on_character_display_skill_info"),
    Hook::now("on_mapgen_postprocess"),
    // lua-character-hooks
    Hook::since(
        "on_character_consume",
        crate::world::gates::LUA_CHARACTER_HOOKS,
    ),
    Hook::since(
        "on_character_try_consume",
        crate::world::gates::LUA_CHARACTER_HOOKS,
    ),
    Hook::since(
        "on_character_get_consume_values",
        crate::world::gates::LUA_CHARACTER_HOOKS,
    ),
    Hook::since(
        "on_character_effect",
        crate::world::gates::LUA_CHARACTER_HOOKS,
    ),
    Hook::since(
        "on_character_effect_added",
        crate::world::gates::LUA_CHARACTER_HOOKS,
    ),
    Hook::since(
        "on_character_effect_removed",
        crate::world::gates::LUA_CHARACTER_HOOKS,
    ),
    Hook::since(
        "on_character_try_move",
        crate::world::gates::LUA_CHARACTER_HOOKS,
    ),
    Hook::since(
        "on_player_try_move",
        crate::world::gates::LUA_CHARACTER_HOOKS,
    ),
    Hook::since("on_npc_try_move", crate::world::gates::LUA_CHARACTER_HOOKS),
    Hook::since(
        "on_character_try_wear",
        crate::world::gates::LUA_CHARACTER_HOOKS,
    ),
    Hook::since(
        "on_character_try_takeoff",
        crate::world::gates::LUA_CHARACTER_HOOKS,
    ),
    Hook::since(
        "on_character_item_wear",
        crate::world::gates::LUA_CHARACTER_HOOKS,
    ),
    Hook::since(
        "on_character_item_takeoff",
        crate::world::gates::LUA_CHARACTER_HOOKS,
    ),
    Hook::since(
        "on_character_wake_up",
        crate::world::gates::LUA_CHARACTER_HOOKS,
    ),
    Hook::since(
        "on_character_wield",
        crate::world::gates::LUA_CHARACTER_HOOKS,
    ),
    Hook::since(
        "on_character_unwield",
        crate::world::gates::LUA_CHARACTER_HOOKS,
    ),
    Hook::since(
        "on_construction_complete",
        crate::world::gates::LUA_CHARACTER_HOOKS,
    ),
    Hook::since(
        "on_construction_fail",
        crate::world::gates::LUA_CHARACTER_HOOKS,
    ),
    Hook::since("on_control_npc", crate::world::gates::LUA_CHARACTER_HOOKS),
    Hook::since("on_craft_result", crate::world::gates::LUA_CHARACTER_HOOKS),
    // lua-creature-hooks
    Hook::since(
        "on_creature_attacked_by_character",
        crate::world::gates::LUA_CREATURE_HOOKS,
    ),
    Hook::since(
        "on_creature_blocked",
        crate::world::gates::LUA_CREATURE_HOOKS,
    ),
    Hook::since(
        "on_creature_do_turn",
        crate::world::gates::LUA_CREATURE_HOOKS,
    ),
    Hook::since(
        "on_creature_dodged",
        crate::world::gates::LUA_CREATURE_HOOKS,
    ),
    Hook::since(
        "on_creature_melee_attacked",
        crate::world::gates::LUA_CREATURE_HOOKS,
    ),
    Hook::since(
        "on_creature_performed_technique",
        crate::world::gates::LUA_CREATURE_HOOKS,
    ),
    Hook::since("on_mon_effect", crate::world::gates::LUA_CREATURE_HOOKS),
    Hook::since(
        "on_mon_effect_added",
        crate::world::gates::LUA_CREATURE_HOOKS,
    ),
    Hook::since(
        "on_mon_effect_removed",
        crate::world::gates::LUA_CREATURE_HOOKS,
    ),
    Hook::since(
        "on_monster_do_turn",
        crate::world::gates::LUA_CREATURE_HOOKS,
    ),
    Hook::since("on_monster_tame", crate::world::gates::LUA_CREATURE_HOOKS),
    Hook::since(
        "on_monster_try_evolve",
        crate::world::gates::LUA_CREATURE_HOOKS,
    ),
    Hook::since(
        "on_monster_try_move",
        crate::world::gates::LUA_CREATURE_HOOKS,
    ),
    Hook::since("on_npc_do_turn", crate::world::gates::LUA_CREATURE_HOOKS),
    Hook::since("on_shoot", crate::world::gates::LUA_CREATURE_HOOKS),
    Hook::since("on_throw", crate::world::gates::LUA_CREATURE_HOOKS),
    Hook::since("on_spell_try_cast", crate::world::gates::LUA_CREATURE_HOOKS),
    Hook::since("on_spell_cast", crate::world::gates::LUA_CREATURE_HOOKS),
    // lua-world-hooks
    Hook::since("on_elevator_try_use", crate::world::gates::LUA_WORLD_HOOKS),
    Hook::since("on_explosion_start", crate::world::gates::LUA_WORLD_HOOKS),
    Hook::since("on_mission_start", crate::world::gates::LUA_WORLD_HOOKS),
    Hook::since("on_mission_end", crate::world::gates::LUA_WORLD_HOOKS),
    Hook::since("on_weather_changed", crate::world::gates::LUA_WORLD_HOOKS),
    // robot-menu-hooks
    Hook::since(
        "on_monster_get_examine_menu_entries",
        crate::world::gates::ROBOT_MENU_HOOKS,
    ),
    Hook::since(
        "on_monster_examine_menu_entry",
        crate::world::gates::ROBOT_MENU_HOOKS,
    ),
    Hook::since(
        "on_try_monster_interaction",
        crate::world::gates::ROBOT_MENU_HOOKS,
    ),
    // lua-data-tables-mapgen
    Hook::since(
        "on_make_mapgen_factory_list",
        crate::world::gates::LUA_DATA_TABLES_MAPGEN,
    ),
];

#[derive(Copy, Clone)]
pub(crate) enum Event<'a> {
    Save(u64),
    Load(u64),
    Monster(&'a str, bool),
    Npc(&'a str, bool),
    Killed(&'a str, i32, i32),
    NpcKilled,
    Map(&'a [u32]),
    Character(CharacterEvent<'a>),
    Creature(CreatureEvent<'a>),
    /// The square of the control and the mapgen id there.
    Elevator((i32, i32, i32), &'a str),
}

impl Event<'_> {
    fn names(self) -> &'static [&'static str] {
        match self {
            Self::Save(_) => &["on_game_save"],
            Self::Load(_) => &["on_game_load"],
            Self::Monster(_, false) => &["on_creature_spawn", "on_monster_spawn"],
            Self::Monster(_, true) => &["on_creature_loaded", "on_monster_loaded"],
            Self::Npc(_, false) => &["on_creature_spawn", "on_npc_spawn"],
            Self::Npc(_, true) => &["on_creature_loaded", "on_npc_loaded"],
            Self::Killed(..) => &["on_mon_death"],
            Self::NpcKilled => &["on_character_death"],
            Self::Map(_) => &["on_mapgen_postprocess"],
            Self::Character(event) => event.names(),
            Self::Creature(c) => c.names(),
            Self::Elevator(..) => &["on_elevator_try_use"],
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Session {
    programs: Arc<[Program]>,
    weather: Arc<[Program]>,
    last_weather: Option<String>,
    storage: Storage,
    pub(crate) rpg: Option<RpgProgress>,
    linked_devices: Option<devices::Origins>,
    messages: VecDeque<String>,
    pub(crate) skills: Arc<[String]>,
    pub(crate) no_practice: bool,
    menu: Option<LuaMenu>,
    appearance: Arc<[Appearance]>,
    pub(crate) calls: Calls,
    /// A script of this campaign runs now: what it changes sets off no hook.
    pub(crate) busy: bool,
    /// The entries of the BN data tables that an action calls.
    tables: tables::Entries,
    /// The traits and the powered traits at the last look, for the callbacks
    /// of `game.mutation_functions`. Never saved.
    pub(crate) traits: Option<(BTreeSet<String>, BTreeSet<String>)>,
    /// What the list of mapgen functions said when the session started.
    mapgen: Arc<[String]>,
    /// Bitmask of `HOOKS` indices that are both wave-enabled and registered
    /// by at least one active program (excluding special adapters).
    heard_mask: u128,
}

const _: () = assert!(HOOKS.len() <= u128::BITS as usize);

impl Session {
    pub(crate) fn new(runtime: &LuaRuntime, calls: Calls) -> Result<Option<Self>> {
        let mut programs = vec![];
        let mut weather = vec![];
        let mut storage = Storage::default();
        let mut menu = None;
        let mut entries = BTreeSet::new();
        for p in &runtime.programs {
            let mut p = p.clone();
            let mut started = None;
            if !calls.shared() && !p.trap_module() {
                p.expose_hooks = false;
                let lua = p.start()?;
                p.hooks.clear();
                p.entries.clear();
                checked(p.register(&lua))?;
                started = Some(lua);
            }
            if p.hooks.contains("on_weather_updated") {
                weather.push(p.clone());
            }
            if p.trap_module() {
                programs.push(p);
                continue;
            }
            let found = if calls.tables() && !p.rpg() && !p.drone_mod() {
                tables::registered(&p.start()?)?
            } else {
                vec![]
            };
            let listed = !found.is_empty();
            entries.extend(found);
            if !listed
                && p.ai.is_empty()
                && p.iuse.is_empty()
                && !p.hooks.iter().any(|h| {
                    !matches!(
                        h.as_str(),
                        "on_character_reset_stats" | "on_weather_updated"
                    )
                })
            {
                continue;
            }
            let lua = match started {
                Some(lua) => lua,
                None => p.start()?,
            };
            if p.hooks.contains("on_game_started") && !p.callback_test() && !p.rpg() {
                ensure!(menu.is_none(), "multiple startup menus are unsupported");
                menu = Some(dialogue::startup(&lua, &p.id, None)?);
                storage.set_choice(None)?;
            }
            if p.drone_mod() {
                storage.init_drones();
            }
            if p.device_mod() {
                storage.init_network(&p.id);
                devices::Network::default().check_storage(&lua, &p.id)?;
            } else {
                if p.civilians() {
                    civilians::defaults(&lua)?;
                }
                if p.ebook() {
                    ebook::verify_cache(&lua)?;
                }
                storage.capture(&p.id, &lua)?;
            }
            programs.push(p.clone());
        }
        let has_skills = programs.iter().any(|p| {
            p.hooks.contains("on_character_display_skill_action")
                || p.hooks.contains("on_character_display_skill_info")
        });
        let skills: Arc<[String]> = if has_skills {
            runtime.skills.clone()
        } else {
            Vec::new().into()
        };
        let no_practice = runtime.no_practice && has_skills;
        if has_skills
            || !entries.is_empty()
            || calls.live() && !programs.is_empty()
            || programs.iter().any(|p| {
                p.hooks
                    .iter()
                    .any(|h| calls.hears(h) && character::is_character_hook(h))
            })
        {
            storage.init_character();
        }
        let mut heard_mask = 0_u128;
        for p in &programs {
            if p.house_remote() || p.civilians() || p.rpg() {
                continue;
            }
            for hook in &p.hooks {
                if calls.hears(hook) {
                    heard_mask |= registry::hook_bit(hook);
                }
            }
        }
        let mapgen: Arc<[String]> = mapgen::factory_list(&runtime.programs, &calls).into();
        let used = !programs.is_empty() || !weather.is_empty() || !mapgen.is_empty();
        Ok(used.then(|| Self {
            calls,
            busy: false,
            tables: Arc::new(entries),
            traits: None,
            menu,
            appearance: runtime.appearance.clone(),
            weather: weather.into(),
            last_weather: None,
            skills,
            no_practice,
            programs: programs.into(),
            storage,
            rpg: None,
            linked_devices: None,
            messages: mapgen.iter().cloned().collect(),
            mapgen,
            heard_mask,
        }))
    }
    #[cfg(test)]
    pub(crate) fn for_test(id: &str, script: &str, calls: Calls) -> Option<Self> {
        let mut program = Program {
            id: id.into(),
            expose_hooks: true,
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
        Self::new(&runtime, calls).unwrap()
    }
    pub(crate) fn has_haircut(&self) -> bool {
        !self.appearance.is_empty()
    }
    pub(crate) fn has_storage(&self) -> bool {
        !self.programs.is_empty()
    }
    pub(crate) fn save(&self, now: u64) -> Result<Storage> {
        let mut next = self.clone();
        next.emit(Event::Save(now))?;
        if let Some(progress) = &next.rpg {
            next.storage.write_progress(progress)?;
        }
        Ok(next.storage)
    }
    pub(crate) fn load(&mut self, saved: &Storage, now: u64) -> Result<()> {
        saved.check(&self.storage)?;
        if let Some(menu) = &self.menu {
            if let Some(choice) = saved.choice()? {
                menu.validate(choice)?;
            }
        }
        self.messages = self.mapgen.iter().cloned().collect();
        self.storage = saved.clone();
        self.emit(Event::Load(now))?;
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
    /// A death or replacement is already committed when these hooks run.
    /// Keep the outcome, report hook failures and discard rejected edits.
    pub(crate) fn notify_committed(&mut self, event: Event<'_>) {
        if let Err(e) = self.emit(event) {
            self.report_error(e);
        }
    }
    pub(crate) fn report_error(&mut self, e: anyhow::Error) {
        self.message(format!(
            "Lua: {}",
            format!("{e:#}")
                .chars()
                .take(512)
                .filter(|c| !c.is_control())
                .collect::<String>()
        ));
    }
    #[inline]
    pub(crate) fn hears_name(&self, name: &str) -> bool {
        !self.busy && (self.heard_mask & registry::hook_bit(name)) != 0
    }
    #[inline]
    pub(crate) fn accepts(&self, event: Event<'_>) -> bool {
        !self.busy && event.names().iter().any(|&h| self.hears_name(h))
    }
    pub(crate) fn emit(&mut self, event: Event<'_>) -> Result<BTreeMap<u32, String>> {
        self.emit_live(event, None)
    }
    pub(crate) fn emit_live(
        &mut self,
        event: Event<'_>,
        live: Option<&dyn LiveWorld>,
    ) -> Result<BTreeMap<u32, String>> {
        if !self.accepts(event) {
            return Ok(BTreeMap::new());
        }
        if self.calls.shared() {
            return Ok(self.chain(event, Stop::Never, live)?.1);
        }
        let tolerant = matches!(event, Event::Save(_) | Event::Load(_));
        let mut storage = self.storage.clone();
        let mut messages = vec![];
        let mut errors = vec![];
        let mut vehicles = BTreeMap::new();
        for p in self.programs.iter() {
            if p.house_remote()
                || p.civilians()
                || p.rpg()
                || !event.names().iter().any(|&h| p.hooks.contains(h))
            {
                continue;
            }
            let context = || format!("{} {:?}", p.id, event.names());
            if p.ebook() {
                let Event::Load(now) = event else {
                    if tolerant {
                        errors.push(anyhow::anyhow!("unexpected tablet hook").context(context()));
                        continue;
                    }
                    anyhow::bail!("unexpected tablet hook")
                };
                if let Err(e) = ebook::load(p, now) {
                    if tolerant {
                        errors.push(e.context(context()));
                    } else {
                        return Err(e);
                    }
                }
                continue;
            }
            if p.device_mod() {
                if tolerant {
                    let mut next = storage.clone();
                    let mut lines = vec![];
                    match devices::passive(&mut next, p, event, &mut lines) {
                        Ok(()) => {
                            storage = next;
                            messages.extend(lines);
                        }
                        Err(e) => errors.push(e.context(context())),
                    }
                } else {
                    devices::passive(&mut storage, p, event, &mut messages)?;
                }
                continue;
            }
            let death = if live.is_some() {
                storage.has_character()
            } else {
                matches!(event, Event::Killed(..) | Event::NpcKilled) && !self.skills.is_empty()
            };
            let choice = (self.menu.as_ref().is_some_and(|m| m.id == p.id))
                .then(|| storage.choice())
                .transpose();
            let started = choice.and_then(|choice| {
                let lua = p.start()?;
                storage.apply(&p.id, &lua)?;
                if let Some(choice) = choice {
                    checked(lua.set_named_registry_value("crt.choice", choice.unwrap_or(-1)))?;
                }
                if death {
                    storage.apply_character(&lua)?;
                }
                Ok(lua)
            });
            let lua = match started {
                Ok(lua) => lua,
                Err(e) if tolerant => {
                    errors.push(e.context(context()));
                    continue;
                }
                Err(e) => return Err(e),
            };
            let out = match checked(run(&lua, event, live, tolerant)) {
                Ok(out) => out,
                Err(e) if tolerant => {
                    errors.push(e.context(context()));
                    continue;
                }
                Err(e) => return Err(e).with_context(context),
            };
            if tolerant && !out.errors.is_empty() {
                messages.extend(out.log.into_iter().map(|line| format!("{}: {line}", p.id)));
                errors.extend(out.errors.into_iter().map(|e| e.context(context())));
                continue;
            }
            let captured = {
                let mut next = storage.clone();
                next.capture(&p.id, &lua)
                    .and_then(|()| {
                        if death {
                            next.capture_character(&lua)
                        } else {
                            Ok(())
                        }
                    })
                    .map(|()| next)
            };
            match captured {
                Ok(next) => {
                    storage = next;
                    vehicles.extend(out.vehicles);
                    messages.extend(out.log.into_iter().map(|line| format!("{}: {line}", p.id)));
                }
                Err(e) if tolerant => errors.push(e.context(context())),
                Err(e) => return Err(e),
            }
        }
        self.storage = storage;
        for text in messages {
            self.message(text);
        }
        for err in errors {
            self.report_error(err);
        }
        Ok(vehicles)
    }
}

struct RunOutput {
    vehicles: BTreeMap<u32, String>,
    log: Vec<String>,
    errors: Vec<anyhow::Error>,
}

fn run(
    lua: &Lua,
    event: Event<'_>,
    live: Option<&dyn LiveWorld>,
    tolerant: bool,
) -> mlua::Result<RunOutput> {
    let log: Table = lua.named_registry_value("crt.log")?;
    clear_list(&log)?;
    let params = lua.create_table()?;
    let map = bindings::parameters(lua, event, &params)?;
    let mut errors = vec![];
    for name in event.names() {
        let Some(hooks) = registry::run_list(lua, name)? else {
            if let Err(e) = registry::sync(lua) {
                if tolerant {
                    errors.push(anyhow::anyhow!("{e}"));
                } else {
                    return Err(e);
                }
            }
            continue;
        };
        // A hook that adds hooks does not change this run.
        let hooks = hooks
            .sequence_values::<Function>()
            .collect::<mlua::Result<Vec<_>>>()?;
        for hook in hooks {
            if let Err(e) = call(live, lua, &hook, params.clone()) {
                if tolerant {
                    errors.push(anyhow::anyhow!("{e}"));
                } else {
                    return Err(e);
                }
            }
        }
        if let Err(e) = registry::sync(lua) {
            if tolerant {
                errors.push(anyhow::anyhow!("{e}"));
            } else {
                return Err(e);
            }
        }
    }
    let vehicles = if let Some(map) = map {
        map.take::<bindings::Map>()?.replacements
    } else {
        BTreeMap::new()
    };
    let messages = log
        .sequence_values::<String>()
        .collect::<mlua::Result<_>>()?;
    Ok(RunOutput {
        vehicles,
        log: messages,
        errors,
    })
}
