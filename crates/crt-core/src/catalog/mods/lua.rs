//! Opt-in BN Lua API v2 subset. Only explicitly selected UTF-8 entry points
//! execute. Every evaluation starts from a fresh VM with no filesystem,
//! process, native module, dynamic loader or coroutine access.
pub(crate) mod events;
use super::{ModInfo, ScriptsChanged};
use crate::{fingerprint::Fingerprint, world::STATS, Catalog};
use anyhow::{ensure, Context, Result};
use events::registry;
use mlua::{
    ChunkMode, Error, Function, HookTriggers, Lua, LuaOptions, StdLib, Table, UserData,
    UserDataMethods, Value,
};
use std::{
    cell::Cell,
    collections::{BTreeMap, BTreeSet},
    io::Read,
};

const SCRIPT_SIZE: usize = 1024 * 1024;
const MAX_MODS: usize = 32;
const MAX_HOOKS: usize = 32;
const MAX_SPEED_BONUS: i16 = 1000;

#[derive(Clone, Debug)]
struct Program {
    hooks: BTreeSet<String>,
    /// Priority and origin of each function, for the order over all mods.
    entries: BTreeMap<String, Vec<registry::Entry>>,
    iuse: BTreeSet<String>,
    ai: BTreeSet<String>,
    callbacks: BTreeSet<String>,
    id: String,
    expose_hooks: bool,
    scripts: Vec<(&'static str, String)>,
}

/// Frozen sources keep the exact program used to derive the stat rules.
/// VM state and hook closures never enter a world or a checkpoint.
#[derive(Debug)]
pub struct LuaRuntime {
    catalog: u64,
    hash: u64,
    programs: Vec<Program>,
    startup_log: Vec<String>,
    skills: std::sync::Arc<[String]>,
    appearance: std::sync::Arc<[events::Appearance]>,
    no_practice: bool,
}

fn checked<T>(res: mlua::Result<T>) -> Result<T> {
    res.map_err(|e| anyhow::anyhow!("{e}"))
}

impl Catalog {
    /// Loading catalogs never executes Lua. Authorize a subset of active
    /// packages separately, even if the core declares its own entry points.
    pub fn start_lua(&self, ids: &[&str]) -> Result<LuaRuntime> {
        self.start_lua_checked(ids, None)
    }

    /// Compare the freshly read sources before evaluating any entry point.
    /// Execute the same frozen bytes after a successful comparison.
    pub fn start_lua_checked(&self, ids: &[&str], expected: Option<u64>) -> Result<LuaRuntime> {
        self.start_selected_lua(ids, expected, false)
    }

    /// The only supported BN core entry point is the standalone trap module.
    /// It still requires an explicit "bn" in the caller's approved mod set.
    pub fn start_lua_checked_for_traps(
        &self,
        ids: &[&str],
        expected: Option<u64>,
    ) -> Result<LuaRuntime> {
        self.start_selected_lua(ids, expected, true)
    }

    fn start_selected_lua(
        &self,
        ids: &[&str],
        expected: Option<u64>,
        allow_traps: bool,
    ) -> Result<LuaRuntime> {
        let catalog = self
            .mod_hash()
            .context("Lua requires a resolved mod plan")?;
        let mut remaining: BTreeSet<_> = ids.iter().copied().collect();
        ensure!(
            remaining.len() == ids.len() && (1..=MAX_MODS).contains(&ids.len()),
            "invalid Lua mod selection"
        );
        let mut programs = vec![];
        let mut hash = Fingerprint::new();
        for info in &self.mod_sources {
            if !remaining.remove(info.id.as_str()) {
                continue;
            }
            let program = Program::read(info, allow_traps)?;
            hash.record(&program.id)?;
            hash.record(&program.scripts)?;
            if program.callback_test() {
                hash.record(&(
                    self.callback_stick()
                        .context("missing callback stick attack")?,
                    self.test_generation()?,
                ))?;
            }
            programs.push(program);
        }
        ensure!(remaining.is_empty(), "Lua mod is not active: {remaining:?}");
        let hash = hash.finish();
        if expected.is_some_and(|value| value != hash) {
            return Err(ScriptsChanged.into());
        }
        let mut startup_log = vec![];
        let mut claimed = BTreeSet::new();
        for program in &mut programs {
            let lua = program.start()?;
            if program.trap_module() {
                continue;
            }
            program.iuse = events::item_actions(&lua)?;
            program.ai = events::validate_ai(&lua, self, &mut claimed, program.drone_mod())?;
            checked(program.register(&lua))?;
            if !program.callback_test() {
                program.callbacks = checked(events::callbacks::registered_hooks(&lua))?;
            }
            ensure!(
                !program
                    .hooks
                    .iter()
                    .any(|h| !(program.rpg() && h == "on_dialogue_end")
                        && matches!(
                            h.as_str(),
                            "on_try_npc_interaction"
                                | "on_npc_interaction"
                                | "on_dialogue_start"
                                | "on_dialogue_option"
                                | "on_dialogue_end"
                        )),
                "NPC callbacks must be registered through a Lua startup menu"
            );
            program.check_device_mod()?;
            if program.callback_test() {
                events::callbacks::validate(&lua, program)?;
            }
            if program.civilians() {
                events::civilians::validate(&lua, program)?;
            }
            let log: Table = checked(lua.named_registry_value("crt.log"))?;
            for line in log.sequence_values::<String>() {
                startup_log.push(format!("{}: {}", program.id, checked(line)?));
            }
        }
        let skills = if programs.iter().any(|p| {
            p.hooks.contains("on_character_display_skill_action")
                || p.hooks.contains("on_character_display_skill_info")
        }) {
            self.character_catalog()?
                .skills
                .into_keys()
                .collect::<Vec<_>>()
        } else {
            vec![]
        };
        let appearance = events::appearance(self, &programs)?;
        Ok(LuaRuntime {
            appearance: appearance.into(),
            no_practice: self.no_practice && !skills.is_empty(),
            skills: skills.into(),
            catalog,
            hash,
            programs,
            startup_log,
        })
    }
}

impl Program {
    fn read(info: &ModInfo, allow_traps: bool) -> Result<Self> {
        let traps = allow_traps && info.core && info.id == "bn";
        ensure!(
            (!info.core || traps) && info.lua_api_version == Some(2),
            "unsupported Lua API for {}",
            info.id
        );
        let mut scripts = vec![];
        let auxiliary = match info.id.as_str() {
            "civilians" => Some("options.lua"),
            events::drones::ID => Some("ai_behaviors.lua"),
            events::rpg::ID => Some("rpg_mutations.lua"),
            _ => None,
        };
        for name in ["preload.lua", "main.lua", "finalize.lua"]
            .into_iter()
            .chain(auxiliary)
            .chain((info.id == events::drones::ID).then_some("lib/utils.lua"))
            .filter(|_| !traps)
            .chain(traps.then_some("lua/traps.lua"))
        {
            let path = info.root.join(name);
            if name == "lib/utils.lua" {
                let lib = info.root.join("lib");
                ensure!(
                    lib.symlink_metadata()?.is_dir() && lib.canonicalize()? == lib,
                    "invalid Lua module directory"
                );
            }
            let attr = match path.symlink_metadata() {
                Ok(attr) => attr,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
                Err(e) => return Err(e.into()),
            };
            ensure!(
                attr.is_file() && path.canonicalize()? == path,
                "invalid Lua entry point {}",
                path.display()
            );
            let mut text = String::new();
            std::fs::File::open(&path)?
                .take(SCRIPT_SIZE as u64 + 1)
                .read_to_string(&mut text)?;
            ensure!(
                text.len() <= SCRIPT_SIZE,
                "oversize Lua entry point: {}",
                path.display()
            );
            scripts.push((name, text));
        }
        ensure!(!scripts.is_empty(), "no Lua entry points for {}", info.id);
        Ok(Self {
            id: info.id.clone(),
            expose_hooks: true,
            hooks: BTreeSet::new(),
            entries: BTreeMap::new(),
            iuse: BTreeSet::new(),
            ai: BTreeSet::new(),
            callbacks: BTreeSet::new(),
            scripts,
        })
    }
    /// Keep what the startup scripts registered.
    fn register(&mut self, lua: &Lua) -> mlua::Result<()> {
        for hook in events::HOOKS {
            let entries = registry::entries(lua, hook.name)?;
            if !entries.is_empty() {
                self.hooks.insert(hook.name.into());
                self.entries.insert(hook.name.into(), entries);
            }
        }
        Ok(())
    }
    fn start(&self) -> Result<Lua> {
        self.start_with(self.expose_hooks)
    }
    fn start_with(&self, expose_hooks: bool) -> Result<Lua> {
        let lua = checked(sandbox(&self.id, expose_hooks))?;
        if self.trap_module() {
            checked(events::traps::start(&lua, &self.scripts[0].1))?;
            return Ok(lua);
        }
        if self.rpg() {
            events::rpg::start(&lua, self)?;
            checked(registry::sync(&lua))?;
            return Ok(lua);
        }
        if self.drone_mod() {
            events::drones::start(&lua, self)?;
            checked(registry::sync(&lua))?;
            return Ok(lua);
        }
        if self.callback_test() {
            checked(events::callbacks::install(&lua))?;
        } else {
            checked(events::callbacks::install_tables(&lua))?;
        }
        {
            let game: Table = checked(lua.globals().raw_get("game"))?;
            checked(events::monster_ids(&lua))?;
            let _ = game;
        }
        if self.civilians() {
            checked(events::civilians::preload(&lua))?;
        }
        for (name, text) in &self.scripts {
            if *name == "options.lua" {
                continue;
            }
            if *name == "main.lua" {
                if self.civilians() {
                    let (_, src) = self
                        .scripts
                        .iter()
                        .find(|(name, _)| *name == "options.lua")
                        .context("missing frozen civilians/options.lua")?;
                    let options = checked(
                        lua.load(src)
                            .set_mode(ChunkMode::Text)
                            .set_name("civilians/options.lua")
                            .eval::<Table>(),
                    )?;
                    checked(events::civilians::options(&lua, options))?;
                }
                checked(events::prepare_ui(&lua))?;
                events::item_actions(&lua)?;
            }
            checked(lua.set_named_registry_value("crt.hook_phase", registry::phase(name)))?;
            checked(
                lua.load(text)
                    .set_mode(ChunkMode::Text)
                    .set_name(format!("{}/{}", self.id, name))
                    .exec()
                    .and_then(|()| registry::sync(&lua)),
            )
            .with_context(|| format!("{}/{}", self.id, name))?;
        }
        Ok(lua)
    }
}

/// A mod that may fill `game.mapgen_functions`. Each call of one of its
/// functions starts its scripts in a fresh VM.
#[derive(Debug)]
pub(crate) struct MapgenProgram(Program);

impl MapgenProgram {
    pub(crate) fn id(&self) -> &str {
        &self.0.id
    }

    pub(crate) fn start(&self) -> Result<Lua> {
        self.0.start()
    }

    /// The names that the mod's scripts gave a function.
    pub(crate) fn functions(&self) -> Result<Vec<String>> {
        let lua = self.0.start()?;
        let game: Table = checked(lua.globals().raw_get("game"))?;
        let Value::Table(functions) = checked(game.raw_get("mapgen_functions"))? else {
            return Ok(Vec::new());
        };
        let mut names = Vec::new();
        for pair in functions.pairs::<Value, Value>() {
            if let (Value::String(name), Value::Function(_)) = checked(pair)? {
                names.push(name.to_string_lossy().into_owned());
            }
        }
        Ok(names)
    }
}

impl LuaRuntime {
    pub(crate) fn mapgen_programs(&self) -> Vec<MapgenProgram> {
        let own = |p: &&Program| !p.trap_module() && !p.rpg() && !p.drone_mod();
        let programs = self.programs.iter().filter(own);
        programs.map(|p| MapgenProgram(p.clone())).collect()
    }

    pub(crate) fn catalog_hash(&self) -> u64 {
        self.catalog
    }
    pub fn requires_vehicles(&self) -> bool {
        self.programs.iter().any(|p| {
            !p.house_remote() && !p.civilians() && p.hooks.contains("on_mapgen_postprocess")
        })
    }
    pub fn hash(&self) -> u64 {
        self.hash
    }
    pub fn startup_log(&self) -> &[String] {
        &self.startup_log
    }
    pub fn speed_bonus(&self, dexterity: u8) -> Result<i16> {
        self.speed_bonus_in(dexterity, true)
    }
    pub(crate) fn speed_bonus_in(&self, dexterity: u8, expose_hooks: bool) -> Result<i16> {
        ensure!(STATS.contains(&dexterity), "invalid survivor dexterity");
        let mut total = 0_i16;
        for program in self
            .programs
            .iter()
            .filter(|p| !p.rpg() && !p.trap_module())
        {
            let lua = program.start_with(expose_hooks)?;
            let character = checked(lua.create_userdata(Character {
                dexterity,
                bonus: 0,
            }))?;
            let params = checked(lua.create_table())?;
            checked(params.raw_set("character", character.clone()))?;
            checked(dispatch(&lua, "on_character_reset_stats", params))
                .with_context(|| format!("{} stat hook", program.id))?;
            let amount = checked(character.borrow::<Character>())?.bonus;
            total = total.checked_add(amount).context("Lua speed overflow")?;
        }
        ensure!(
            total.unsigned_abs() <= MAX_SPEED_BONUS as u16,
            "Lua speed bonus out of range"
        );
        Ok(total)
    }
    /// Deliver the weather update before the selected global condition.
    pub fn weather_condition(&self, id: &str, name: &str, weather: &str) -> Result<bool> {
        let program = self
            .programs
            .iter()
            .find(|p| p.id == id)
            .context("inactive Lua mod")?;
        let lua = program.start()?;
        let params = checked(lua.create_table())?;
        checked(params.raw_set("weather_id", weather))?;
        checked(dispatch(&lua, "on_weather_updated", params.clone()))?;
        let conditions: Table = checked(lua.named_registry_value("crt.conditions"))?;
        let condition: Function =
            checked(conditions.raw_get(name)).context("unknown Lua condition")?;
        let result = checked(condition.call::<_, Value>(params))?;
        match result {
            Value::Boolean(value) => Ok(value),
            _ => anyhow::bail!("Lua condition must return a boolean"),
        }
    }
}

struct Character {
    dexterity: u8,
    bonus: i16,
}
impl UserData for Character {
    fn add_methods<'lua, M: UserDataMethods<'lua, Self>>(methods: &mut M) {
        methods.add_method("get_dex", |_, who, ()| Ok(who.dexterity));
        methods.add_method_mut("mod_speed_bonus", |_, who, n: i16| {
            who.bonus = who
                .bonus
                .checked_add(n)
                .ok_or_else(|| Error::runtime("speed bonus overflow"))?;
            Ok(())
        });
    }
}

/// Call the hooks of one mod, in the order of their priority.
fn dispatch<'a>(lua: &'a Lua, name: &str, params: Table<'a>) -> mlua::Result<()> {
    let Some(hooks) = registry::run_list(lua, name)? else {
        return registry::sync(lua);
    };
    // A hook that adds hooks does not change this run.
    let hooks = hooks
        .sequence_values::<Function>()
        .collect::<mlua::Result<Vec<_>>>()?;
    for hook in hooks {
        hook.call::<_, ()>(params.clone())?;
    }
    registry::sync(lua)
}

fn sandbox(id: &str, expose_hooks: bool) -> mlua::Result<Lua> {
    let lua = Lua::new_with(
        StdLib::MATH | StdLib::STRING | StdLib::TABLE | StdLib::UTF8,
        LuaOptions::default(),
    )?;
    lua.set_memory_limit(8 * 1024 * 1024)?;
    let remaining = Cell::new(200_u32);
    lua.set_hook(
        HookTriggers::new().every_nth_instruction(1000),
        move |_, _| {
            let next = remaining
                .get()
                .checked_sub(1)
                .ok_or_else(|| Error::runtime("Lua instruction budget exceeded"))?;
            remaining.set(next);
            Ok(())
        },
    );
    {
        let globals = lua.globals();
        // pcall and xpcall could otherwise wrap a hook timeout in a loop.
        for key in [
            "load",
            "loadfile",
            "dofile",
            "require",
            "collectgarbage",
            "pcall",
            "xpcall",
            "getmetatable",
            "setmetatable",
            "print",
            "warn",
        ] {
            globals.raw_set(key, Value::Nil)?;
        }
        let strings: Table = globals.raw_get("string")?;
        strings.raw_set("dump", Value::Nil)?;
        let math: Table = globals.raw_get("math")?;
        math.raw_set("random", Value::Nil)?;
        math.raw_set("randomseed", Value::Nil)?;
        lua.set_named_registry_value("crt.log", lua.create_table()?)?;
        let debug = lua.create_table()?;
        debug.raw_set(
            "log_info",
            lua.create_function(|lua, text: String| {
                let log: Table = lua.named_registry_value("crt.log")?;
                if log.raw_len() >= 64 || text.len() > 512 || text.chars().any(char::is_control) {
                    return Err(Error::runtime("invalid Lua log entry"));
                }
                log.raw_push(text)
            })?,
        )?;
        globals.raw_set("gdebug", debug)?;
        let game = lua.create_table()?;
        game.raw_set("current_mod", id)?;
        events::install_ai(&lua, &game)?;
        let actions = lua.create_table()?;
        lua.set_named_registry_value("crt.iuse", actions.clone())?;
        game.raw_set("iuse_functions", actions)?;
        for key in ["mod_runtime", "mod_storage"] {
            let table = lua.create_table()?;
            let entry = lua.create_table()?;
            if key == "mod_storage" {
                lua.set_named_registry_value("crt.storage", entry.clone())?;
            }
            table.raw_set(id, entry)?;
            game.raw_set(key, table)?;
        }
        events::install(&lua)?;
        registry::install(&lua, &game, expose_hooks)?;
        events::install_tables(&lua, &game)?;
        lua.set_named_registry_value("crt.conditions", lua.create_table()?)?;
        game.raw_set(
            "add_lua_condition",
            lua.create_function(|lua, (name, handlers): (String, Table)| {
                let conditions: Table = lua.named_registry_value("crt.conditions")?;
                if name.is_empty() || name.len() > 128 || conditions.contains_key(name.as_str())? {
                    return Err(Error::runtime("invalid or duplicate Lua condition"));
                }
                let callback: Function = handlers.raw_get("global")?;
                conditions.raw_set(name, callback)
            })?,
        )?;
        globals.raw_set("game", game)?;
    }
    Ok(lua)
}
