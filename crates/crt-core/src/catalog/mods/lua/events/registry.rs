//! The hooks of BN: their names, what a mod registers under them and the
//! order in which the mods of a campaign answer them.
use super::{checked, Event, Session, Storage};
use crate::catalog::mods::lua::{Program, MAX_HOOKS};
use anyhow::Result;
use mlua::{Error, Function, Lua, Table, Value};
use std::{
    cmp::Reverse,
    collections::{BTreeMap, BTreeSet},
};

/// Runs a script function while the script can reach the world.
pub(crate) trait LiveWorld {
    fn call<'lua>(
        &self,
        lua: &'lua Lua,
        f: &Function<'lua>,
        argument: Value<'lua>,
    ) -> mlua::Result<Value<'lua>>;
    /// The event failed: the world goes back to how it was before it.
    fn fail(&self);
}

/// Call a hook or callback, with the world when there is one.
pub(super) fn call<'lua>(
    live: Option<&dyn LiveWorld>,
    lua: &'lua Lua,
    f: &Function<'lua>,
    params: Table<'lua>,
) -> mlua::Result<Value<'lua>> {
    match live {
        Some(live) => live.call(lua, f, Value::Table(params)),
        None => f.call(params),
    }
}

/// When CRT calls a hook.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Called {
    /// In every campaign.
    Always,
    /// From the rule wave of the package that added the call.
    #[allow(dead_code)]
    Since(u16),
    /// Not yet. A mod may register it and the client names it.
    Waiting,
}

/// One name of `hook_names` in `src/catalua_hooks.cpp`.
pub(crate) struct Hook {
    pub name: &'static str,
    pub called: Called,
}

impl Hook {
    pub(super) const fn now(name: &'static str) -> Self {
        Self {
            name,
            called: Called::Always,
        }
    }
    /// `wave` is the gate of the package that makes the call.
    #[allow(dead_code)]
    pub(super) const fn since(name: &'static str, wave: u16) -> Self {
        Self {
            name,
            called: Called::Since(wave),
        }
    }
    /// A name that BN adds before CRT calls it.
    #[allow(dead_code)]
    pub(super) const fn waiting(name: &'static str) -> Self {
        Self {
            name,
            called: Called::Waiting,
        }
    }
}

fn known(name: &str) -> bool {
    super::HOOKS.iter().any(|hook| hook.name == name)
}

/// Bitmask for a known BN hook name, or `0` if unknown.
#[inline]
pub(super) fn hook_bit(name: &str) -> u128 {
    super::HOOKS
        .iter()
        .position(|hook| hook.name == name)
        .map_or(0, |index| 1_u128 << index)
}

/// The compiled priority-ordered function table for `name`, if any hook was built.
#[inline]
pub(in crate::catalog::mods::lua) fn run_list<'lua>(
    lua: &'lua Lua,
    name: &str,
) -> mlua::Result<Option<Table<'lua>>> {
    lua.named_registry_value(name)
}

/// The hooks of one campaign, fixed when its scripts start.
#[derive(Clone, Debug, Default)]
pub(crate) struct Calls {
    /// Whether all mods share one order for each name.
    shared: bool,
    heard: BTreeSet<&'static str>,
    /// Whether actions call the entries of the BN data tables.
    tables: bool,
    /// Whether scripts reach the objects of the world.
    live: bool,
}

impl Calls {
    pub(crate) fn new(shared: bool, in_wave: impl Fn(u16) -> bool) -> Self {
        let heard = super::HOOKS
            .iter()
            .filter(|hook| match hook.called {
                Called::Always => true,
                Called::Since(wave) => in_wave(wave),
                Called::Waiting => false,
            })
            .map(|hook| hook.name)
            .collect();
        Self {
            shared,
            heard,
            tables: in_wave(crate::world::gates::LUA_DATA_TABLES_ACTIONS),
            live: in_wave(crate::world::gates::LUA_LIVE_API),
        }
    }
    pub(crate) fn shared(&self) -> bool {
        self.shared
    }
    pub(super) fn live(&self) -> bool {
        self.live
    }
    pub(super) fn tables(&self) -> bool {
        self.tables
    }
    pub(super) fn hears(&self, name: &str) -> bool {
        self.heard.contains(name)
    }
}

/// What the order of one registered function depends on.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(in crate::catalog::mods::lua) struct Entry {
    pub priority: i32,
    pub mod_id: String,
    /// BN runs every preload, then every finalize, then every main script.
    pub phase: u8,
}

pub(in crate::catalog::mods::lua) fn phase(script: &str) -> u8 {
    match script {
        "preload.lua" => 0,
        "finalize.lua" => 1,
        "main.lua" => 2,
        _ => 3,
    }
}

/// Make `crt.hooks` (lazily allocating per-hook lists on access) and
/// `game.add_hook`. `game.hooks` is exposed only when `LUA_HOOK_BUS_REGISTRY`
/// is open so older campaigns do not activate scripts guarded by `if game.hooks then`.
pub(in crate::catalog::mods::lua) fn install(
    lua: &Lua,
    game: &Table,
    expose_hooks: bool,
) -> mlua::Result<()> {
    let hooks = lua.create_table()?;
    let mt = lua.create_table()?;
    mt.raw_set(
        "__index",
        lua.create_function(|lua, (table, key): (Table, Value)| {
            let Value::String(name) = key else {
                return Ok(Value::Nil);
            };
            let Ok(text) = name.to_str() else {
                return Ok(Value::Nil);
            };
            if !known(text) {
                return Ok(Value::Nil);
            }
            let list = lua.create_table()?;
            table.raw_set(name, list.clone())?;
            Ok(Value::Table(list))
        })?,
    )?;
    hooks.set_metatable(Some(mt));
    lua.set_named_registry_value("crt.hooks", hooks.clone())?;
    lua.set_named_registry_value("crt.expose_hooks", expose_hooks)?;
    if expose_hooks {
        game.raw_set("hooks", hooks)?;
    }
    lua.set_named_registry_value("crt.game", game.clone())?;
    lua.set_named_registry_value("crt.hook_entries", lua.create_table()?)?;
    lua.set_named_registry_value("crt.hook_stamps", lua.create_table()?)?;
    lua.set_named_registry_value("crt.hook_built", lua.create_table()?)?;
    lua.set_named_registry_value("crt.hook_phase", 0)?;
    game.raw_set("add_hook", lua.create_function(add)?)
}

fn invalid(name: &str) -> Error {
    Error::runtime(format!("invalid Lua hook entry for {name}"))
}

fn unsupported(name: &str) -> Error {
    Error::runtime(format!("unsupported Lua hook {name}"))
}

fn add<'lua>(lua: &'lua Lua, (name, entry): (String, Value<'lua>)) -> mlua::Result<()> {
    if !known(&name) {
        return Err(unsupported(&name));
    }
    let game: Table = lua.named_registry_value("crt.game")?;
    let hooks: Table = lua.named_registry_value("crt.hooks")?;
    let list = match hooks.raw_get::<_, Value>(name.as_str())? {
        Value::Table(list) => list,
        Value::Nil => {
            let list = lua.create_table()?;
            hooks.raw_set(name.as_str(), list.clone())?;
            list
        }
        _ => return Err(invalid(&name)),
    };
    let current = match game.raw_get::<_, Value>("current_mod")? {
        Value::String(id) => Value::String(id),
        _ => Value::String(lua.create_string("<unknown>")?),
    };
    let entry = match entry {
        Value::Function(f) => {
            let table = lua.create_table()?;
            table.raw_set("mod_id", current)?;
            table.raw_set("priority", 0)?;
            table.raw_set("fn", f)?;
            table
        }
        Value::Table(table) => {
            if matches!(table.raw_get::<_, Value>("mod_id")?, Value::Nil) {
                table.raw_set("mod_id", current)?;
            }
            table
        }
        _ => return Err(invalid(&name)),
    };
    list.raw_push(entry)?;
    rebuild(lua, &name, Some(list))
}

fn priority(value: Value<'_>) -> Option<i32> {
    match value {
        Value::Nil => Some(0),
        Value::Integer(n) => i32::try_from(n).ok(),
        Value::Number(n)
            if n.fract() == 0.0 && (f64::from(i32::MIN)..=f64::from(i32::MAX)).contains(&n) =>
        {
            Some(n as i32)
        }
        _ => None,
    }
}

/// Empty a list. `Table::clear` of mlua 0.9 leaves the table on the Lua stack,
/// which overflows after a few calls.
pub(in crate::catalog::mods::lua) fn clear_list(list: &Table<'_>) -> mlua::Result<()> {
    for index in (1..=list.raw_len()).rev() {
        list.raw_set(index, Value::Nil)?;
    }
    Ok(())
}

/// Empty any Lua table in place without `mlua` 0.9's `Table::clear` stack leak.
/// Collects keys first so removing entries never perturbs `pairs` iteration.
pub(in crate::catalog::mods::lua) fn clear_table(table: &Table<'_>) -> mlua::Result<()> {
    let keys = table
        .clone()
        .pairs::<Value, Value>()
        .map(|pair| pair.map(|(key, _)| key))
        .collect::<mlua::Result<Vec<_>>>()?;
    for key in keys {
        table.raw_set(key, Value::Nil)?;
    }
    Ok(())
}

/// Read one list of `game.hooks` as BN's `build_hook_entries` does and write
/// its functions, highest priority first, to the list that callers run.
fn rebuild(lua: &Lua, name: &str, list: Option<Table<'_>>) -> mlua::Result<()> {
    let phase: u8 = lua.named_registry_value("crt.hook_phase")?;
    let all: Table = lua.named_registry_value("crt.hook_stamps")?;
    let stamps = match all.raw_get::<_, Option<Table>>(name)? {
        Some(stamps) => stamps,
        None => {
            let stamps = lua.create_table()?;
            all.raw_set(name, stamps.clone())?;
            stamps
        }
    };
    let mut found = vec![];
    if let Some(list) = list {
        let len = list.raw_len();
        if len > MAX_HOOKS {
            return Err(Error::runtime("too many Lua hooks"));
        }
        for index in 1..=len {
            let (priority, mod_id, f) = match list.raw_get::<_, Value>(index)? {
                Value::Nil => continue,
                Value::Function(f) => (0, "<unknown>".to_owned(), f),
                Value::Table(entry) => {
                    let Value::Function(f) = entry.raw_get("fn")? else {
                        return Err(invalid(name));
                    };
                    let priority =
                        priority(entry.raw_get("priority")?).ok_or_else(|| invalid(name))?;
                    let mod_id = match entry.raw_get::<_, Value>("mod_id")? {
                        Value::String(id) => id.to_str()?.to_owned(),
                        _ => "<unknown>".to_owned(),
                    };
                    if mod_id.len() > 128 {
                        return Err(invalid(name));
                    }
                    (priority, mod_id, f)
                }
                _ => return Err(invalid(name)),
            };
            let stamp = match stamps.raw_get::<_, Option<u8>>(index)? {
                Some(stamp) => stamp,
                None => {
                    stamps.raw_set(index, phase)?;
                    phase
                }
            };
            found.push((priority, mod_id, stamp, f));
        }
    }
    found.sort_by_key(|entry| Reverse(entry.0));
    let built: Table = lua.named_registry_value("crt.hook_built")?;
    let entries: Table = lua.named_registry_value("crt.hook_entries")?;
    if found.is_empty() {
        if let Some(run) = run_list(lua, name)? {
            clear_list(&run)?;
        }
        entries.raw_set(name, Value::Nil)?;
        built.raw_set(name, Value::Nil)?;
        return Ok(());
    }
    // Fill the same table, because a caller may already hold it.
    let run = match run_list(lua, name)? {
        Some(run) => {
            clear_list(&run)?;
            run
        }
        None => {
            let run = lua.create_table()?;
            lua.set_named_registry_value(name, run.clone())?;
            run
        }
    };
    let described = lua.create_table()?;
    for (priority, mod_id, stamp, f) in found {
        run.raw_push(f)?;
        let entry = lua.create_table()?;
        entry.raw_set("priority", priority)?;
        entry.raw_set("mod_id", mod_id)?;
        entry.raw_set("phase", stamp)?;
        described.raw_push(entry)?;
    }
    built.raw_set(name, true)?;
    entries.raw_set(name, described)
}

/// Read `game.hooks` again, so that lists a script edited itself count.
/// Only rebuilds hook names that were actually touched or previously built.
pub(in crate::catalog::mods::lua) fn sync(lua: &Lua) -> mlua::Result<()> {
    let Some(game) = lua.named_registry_value::<Option<Table>>("crt.game")? else {
        return Ok(());
    };
    let expose = lua.named_registry_value::<bool>("crt.expose_hooks")?;
    let hooks = if expose {
        let Value::Table(hooks) = game.raw_get("hooks")? else {
            return Err(Error::runtime("invalid game.hooks"));
        };
        hooks
    } else {
        lua.named_registry_value::<Table>("crt.hooks")?
    };
    let mut unknown = BTreeSet::new();
    let mut touched = BTreeSet::new();
    for pair in hooks.clone().pairs::<Value, Value>() {
        match pair?.0 {
            Value::String(name) => {
                let text = name.to_str()?;
                if known(text) {
                    touched.insert(text.to_owned());
                } else {
                    unknown.insert(name.to_string_lossy().into_owned());
                }
            }
            key => {
                unknown.insert(key.type_name().to_owned());
            }
        }
    }
    // `pairs` has no fixed order: name the first one in the alphabet.
    if let Some(name) = unknown.first() {
        return Err(unsupported(name));
    }
    let built: Table = lua.named_registry_value("crt.hook_built")?;
    let stale = built
        .clone()
        .pairs::<String, bool>()
        .filter_map(|pair| match pair {
            Ok((name, _)) if !touched.contains(&name) => Some(Ok(name)),
            Ok(_) => None,
            Err(e) => Some(Err(e)),
        })
        .collect::<mlua::Result<Vec<_>>>()?;
    for name in stale {
        rebuild(lua, &name, None)?;
    }
    for name in touched {
        let list = match hooks.raw_get::<_, Value>(name.as_str())? {
            Value::Table(list) => Some(list),
            Value::Nil => None,
            _ => return Err(invalid(&name)),
        };
        rebuild(lua, &name, list)?;
    }
    Ok(())
}

/// The entries of one name, in the order of the list that callers run.
pub(in crate::catalog::mods::lua) fn entries(lua: &Lua, name: &str) -> mlua::Result<Vec<Entry>> {
    let all: Table = lua.named_registry_value("crt.hook_entries")?;
    let Some(list) = all.raw_get::<_, Option<Table>>(name)? else {
        return Ok(vec![]);
    };
    list.sequence_values::<Table>()
        .map(|entry| {
            let entry = entry?;
            Ok(Entry {
                priority: entry.raw_get("priority")?,
                mod_id: entry.raw_get("mod_id")?,
                phase: entry.raw_get("phase")?,
            })
        })
        .collect()
}

/// A value that can go from one mod to the next and to the rules.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Answer {
    Boolean(bool),
    Integer(i64),
    Number(f64),
    Text(String),
    Table(Vec<(Answer, Answer)>),
    /// A function, an object or a value above the limits: it has no plain form.
    Opaque,
}

struct Budget {
    values: usize,
    bytes: usize,
}

/// `None` when the value is above the limits. A cycle ends at the depth limit.
fn plain(value: &Value<'_>, depth: u8, budget: &mut Budget) -> Option<Answer> {
    budget.values = budget.values.checked_sub(1)?;
    Some(match value {
        Value::Boolean(b) => Answer::Boolean(*b),
        Value::Integer(n) => Answer::Integer(*n),
        Value::Number(n) => Answer::Number(*n),
        Value::String(s) => match s.to_str() {
            Ok(s) => {
                budget.bytes = budget.bytes.checked_sub(s.len())?;
                Answer::Text(s.to_owned())
            }
            Err(_) => Answer::Opaque,
        },
        Value::Table(table) => {
            let depth = depth.checked_sub(1)?;
            let mut fields = vec![];
            for pair in table.clone().pairs::<Value, Value>() {
                let (key, value) = pair.ok()?;
                let key = plain(&key, depth, budget)?;
                if matches!(key, Answer::Opaque | Answer::Table(_)) {
                    continue;
                }
                fields.push((key, plain(&value, depth, budget)?));
            }
            // The order of `pairs` differs between VMs.
            fields.sort_by(|a, b| order(&a.0, &b.0));
            Answer::Table(fields)
        }
        _ => Answer::Opaque,
    })
}

fn order(a: &Answer, b: &Answer) -> std::cmp::Ordering {
    match (a, b) {
        (Answer::Integer(a), Answer::Integer(b)) => a.cmp(b),
        (Answer::Text(a), Answer::Text(b)) => a.cmp(b),
        (Answer::Number(a), Answer::Number(b)) => a.total_cmp(b),
        (Answer::Boolean(a), Answer::Boolean(b)) => a.cmp(b),
        _ => rank(a).cmp(&rank(b)),
    }
}

fn rank(key: &Answer) -> u8 {
    match key {
        Answer::Integer(_) => 0,
        Answer::Text(_) => 1,
        Answer::Number(_) => 2,
        _ => 3,
    }
}

fn answer(value: &Value<'_>) -> Option<Answer> {
    if matches!(value, Value::Nil) {
        return None;
    }
    let mut budget = Budget {
        values: 256,
        bytes: 64 * 1024,
    };
    Some(plain(value, 4, &mut budget).unwrap_or(Answer::Opaque))
}

fn to_lua<'lua>(lua: &'lua Lua, value: Option<&Answer>) -> mlua::Result<Value<'lua>> {
    Ok(match value {
        None | Some(Answer::Opaque) => Value::Nil,
        Some(Answer::Boolean(b)) => Value::Boolean(*b),
        Some(Answer::Integer(n)) => Value::Integer(*n),
        Some(Answer::Number(n)) => Value::Number(*n),
        Some(Answer::Text(s)) => Value::String(lua.create_string(s)?),
        Some(Answer::Table(fields)) => {
            let table = lua.create_table()?;
            for (key, value) in fields {
                table.raw_set(to_lua(lua, Some(key))?, to_lua(lua, Some(value))?)?;
            }
            Value::Table(table)
        }
    })
}

/// The `{mod_id, priority, result}` of one call, as BN appends it to `results`.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Row {
    pub mod_id: String,
    pub priority: i32,
    pub result: Option<Answer>,
}

/// What the hooks of one name said.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Reply {
    pub allowed: bool,
    pub rows: Vec<Row>,
    /// The other keys of `results`, or of the table that replaced it.
    #[allow(dead_code)]
    pub values: Vec<(String, Answer)>,
}

impl Default for Reply {
    fn default() -> Self {
        Self {
            allowed: true,
            rows: vec![],
            values: vec![],
        }
    }
}

/// Whether the caller takes the first refusal. BN sets this at the call site.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Stop {
    Never,
    #[allow(dead_code)]
    Early,
}

/// One `results` table as far as it travels between mods.
#[derive(Clone)]
struct Results {
    allowed: bool,
    values: Vec<(String, Answer)>,
}

impl Results {
    fn read(table: &Table<'_>) -> mlua::Result<Self> {
        let mut values = vec![];
        for pair in table.clone().pairs::<Value, Value>() {
            let (Value::String(key), value) = pair? else {
                continue;
            };
            let key = key.to_string_lossy().into_owned();
            if let Some(value) = answer(&value).filter(|_| key != "allowed") {
                values.push((key, value));
            }
        }
        values.sort_by(|a, b| a.0.cmp(&b.0));
        Ok(Self {
            allowed: table.raw_get::<_, Value>("allowed")? != Value::Boolean(false),
            values,
        })
    }
    /// Show this state in the table of one VM. A value that the VM already
    /// has stays, so the functions of a mod remain its own.
    fn write(&self, lua: &Lua, table: &Table<'_>) -> mlua::Result<()> {
        table.raw_set("allowed", self.allowed)?;
        for (key, _) in Self::read(table)?.values {
            if !self.values.iter().any(|(k, _)| *k == key) {
                table.raw_set(key, Value::Nil)?;
            }
        }
        for (key, value) in &self.values {
            if answer(&table.raw_get(key.as_str())?).as_ref() != Some(value) {
                table.raw_set(key.as_str(), to_lua(lua, Some(value))?)?;
            }
        }
        Ok(())
    }
}

#[derive(Clone, Copy)]
struct Call {
    program: usize,
    /// Position in the list of the program. Zero calls a fixed adapter.
    index: usize,
    priority: i32,
    phase: u8,
}

/// All calls of one name: by priority, then as BN loads the scripts.
fn plan(programs: &[Program], name: &str, takes: impl Fn(&Program) -> bool) -> Vec<Call> {
    let mut calls = vec![];
    for (program, p) in programs.iter().enumerate() {
        if !takes(p) || !p.hooks.contains(name) {
            continue;
        }
        if p.ebook() || p.device_mod() {
            calls.push(Call {
                program,
                index: 0,
                priority: 0,
                phase: 0,
            });
            continue;
        }
        let entries = p.entries.get(name).into_iter().flatten();
        calls.extend(entries.enumerate().map(|(index, entry)| Call {
            program,
            index: index + 1,
            priority: entry.priority,
            phase: entry.phase,
        }));
    }
    calls.sort_by_key(|call| (Reverse(call.priority), call.phase));
    calls
}

/// What one kind of event gives to the programs that the bus runs.
pub(super) trait Host {
    /// A new VM of a program, ready for its first call.
    fn start(&mut self, program: &Program) -> Result<Lua>;
    /// The parameters of one name in this VM.
    fn params<'lua>(&mut self, lua: &'lua Lua, name: &str) -> mlua::Result<Table<'lua>>;
    /// `switched` says that another VM ran since this one.
    fn before(&mut self, _lua: &Lua, _switched: bool) -> Result<()> {
        Ok(())
    }
    fn after(&mut self, _lua: &Lua, _name: &str) -> Result<()> {
        Ok(())
    }
    /// The world that the hooks can reach.
    fn live(&self) -> Option<&dyn LiveWorld> {
        None
    }
    /// A program whose hook CRT runs through its own adapter.
    fn direct(&mut self, _program: &Program) -> Result<()> {
        Ok(())
    }
}

/// The VMs of one event, one for each program, and what they logged.
pub(super) struct Bus<'p> {
    programs: &'p [Program],
    vms: BTreeMap<usize, Lua>,
    last: Option<usize>,
    log: Vec<String>,
    failed: BTreeSet<usize>,
    errors: Vec<anyhow::Error>,
}

pub(super) struct BusOutput<'p> {
    pub(super) ran: Vec<(usize, &'p Program, Lua)>,
    pub(super) log: Vec<String>,
    pub(super) failed: BTreeSet<usize>,
    pub(super) errors: Vec<anyhow::Error>,
}

struct RunState {
    shown: Results,
    returned: Option<Results>,
    rows: Vec<Row>,
    visible: usize,
    written: BTreeMap<usize, usize>,
    previous: Option<(usize, Option<Answer>)>,
}

impl<'p> Bus<'p> {
    pub(super) fn new(programs: &'p [Program]) -> Self {
        Self {
            programs,
            vms: BTreeMap::new(),
            last: None,
            log: vec![],
            failed: BTreeSet::new(),
            errors: vec![],
        }
    }
    /// The programs that ran, with their VMs, logged lines, and isolated errors.
    pub(super) fn finish(self) -> BusOutput<'p> {
        let programs = self.programs;
        let ran = self
            .vms
            .into_iter()
            .map(|(i, lua)| (i, &programs[i], lua))
            .collect();
        BusOutput {
            ran,
            log: self.log,
            failed: self.failed,
            errors: self.errors,
        }
    }
    /// Run one name. `results` is false for the map batch, which has none.
    /// When `tolerant` is true, per-hook errors are recorded and skipped.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn run(
        &mut self,
        name: &str,
        label: &str,
        stop: Stop,
        results: bool,
        tolerant: bool,
        takes: impl Fn(&Program) -> bool,
        host: &mut impl Host,
    ) -> Result<Reply> {
        let mut state = RunState {
            shown: Results {
                allowed: true,
                values: vec![],
            },
            returned: None,
            rows: vec![],
            visible: 0,
            written: BTreeMap::new(),
            previous: None,
        };
        for call in plan(self.programs, name, takes) {
            let program = &self.programs[call.program];
            let context = || format!("{} {label}", program.id);
            if tolerant
                && call.index != 0
                && !self.vms.contains_key(&call.program)
                && self.failed.contains(&call.program)
            {
                continue;
            }
            match self.step(call, name, stop, results, host, &mut state) {
                Ok(true) => break,
                Ok(false) => {}
                Err(e) if tolerant => {
                    self.failed.insert(call.program);
                    self.errors.push(e.context(context()));
                }
                Err(e) => return Err(e.context(context())),
            }
        }
        let last = state.returned.unwrap_or(state.shown);
        Ok(Reply {
            allowed: last.allowed,
            rows: state.rows,
            values: last.values,
        })
    }
    fn step(
        &mut self,
        call: Call,
        name: &str,
        stop: Stop,
        results: bool,
        host: &mut impl Host,
        state: &mut RunState,
    ) -> Result<bool> {
        let program = &self.programs[call.program];
        if call.index == 0 {
            host.direct(program)?;
            return Ok(false);
        }
        if let std::collections::btree_map::Entry::Vacant(slot) = self.vms.entry(call.program) {
            slot.insert(host.start(program)?);
            self.last = None;
        }
        let lua = &self.vms[&call.program];
        host.before(lua, self.last != Some(call.program))?;
        self.last = Some(call.program);
        let keys = ["params", "fns", "results", "prev"].map(|k| format!("crt.bus.{k}.{name}"));
        let [params_key, fns_key, results_key, prev_key] = &keys;
        let log: Table = checked(lua.named_registry_value("crt.log"))?;
        checked(clear_list(&log))?;
        let params = match checked(lua.named_registry_value::<Option<Table>>(params_key))? {
            Some(params) => params,
            None => {
                let params = checked(host.params(lua, name))?;
                checked(lua.set_named_registry_value(params_key, params.clone()))?;
                if results {
                    let table = checked(lua.create_table())?;
                    checked(params.raw_set("results", table.clone()))?;
                    checked(lua.set_named_registry_value(results_key, table))?;
                }
                // A hook that adds hooks does not change this run.
                let fns = checked(lua.create_table())?;
                if let Some(list) = checked(run_list(lua, name))? {
                    for f in list.sequence_values::<Function>() {
                        checked(fns.raw_push(checked(f)?))?;
                    }
                }
                checked(lua.set_named_registry_value(fns_key, fns))?;
                params
            }
        };
        let fns: Table = checked(lua.named_registry_value(fns_key))?;
        let f: Function = checked(fns.raw_get(call.index))?;
        let table: Option<Table> = checked(lua.named_registry_value(results_key))?;
        if let Some(table) = &table {
            let have = state.written.entry(call.program).or_insert(0);
            for (index, row) in state
                .rows
                .iter()
                .enumerate()
                .take(state.visible)
                .skip(*have)
            {
                let value = checked(to_lua(lua, row.result.as_ref()))?;
                checked(table.raw_set(index + 1, checked(row_table(lua, row, value))?))?;
            }
            *have = state.visible;
            checked(state.shown.write(lua, table))?;
        }
        let prev = match &state.previous {
            Some((owner, _)) if *owner == call.program => {
                checked(lua.named_registry_value::<Value>(prev_key))?
            }
            Some((_, prev)) => checked(to_lua(lua, prev.as_ref()))?,
            None => Value::Nil,
        };
        checked(params.raw_set("prev", prev))?;
        let value: Value = checked(self::call(host.live(), lua, &f, params.clone()))?;
        host.after(lua, name)?;
        for line in log.sequence_values::<String>() {
            self.log.push(format!("{}: {}", program.id, checked(line)?));
        }
        checked(lua.set_named_registry_value(prev_key, value.clone()))?;
        let row = Row {
            mod_id: program.entries[name][call.index - 1].mod_id.clone(),
            priority: call.priority,
            result: answer(&value),
        };
        state.previous = Some((call.program, row.result.clone()));
        if let Some(table) = &table {
            let mut now = checked(Results::read(table))?;
            // A function cannot reach another VM. Keep it for its owner.
            for (key, value) in &state.shown.values {
                if *value == Answer::Opaque && !now.values.iter().any(|(k, _)| k == key) {
                    now.values.push((key.clone(), Answer::Opaque));
                }
            }
            now.values.sort_by(|a, b| a.0.cmp(&b.0));
            state.shown = now;
            if state.returned.is_none() {
                let value = value.clone();
                checked(
                    table.raw_set(state.rows.len() + 1, checked(row_table(lua, &row, value))?),
                )?;
                state.visible = state.rows.len() + 1;
                state.written.insert(call.program, state.visible);
            }
        }
        state.rows.push(row);
        match &value {
            Value::Boolean(false) => {
                state.returned.as_mut().unwrap_or(&mut state.shown).allowed = false;
                if stop == Stop::Early {
                    return Ok(true);
                }
            }
            Value::Table(table) if stop == Stop::Early => {
                let next = checked(Results::read(table))?;
                let allowed = next.allowed;
                state.returned = Some(next);
                if !allowed {
                    return Ok(true);
                }
            }
            _ => {}
        }
        Ok(false)
    }
}

fn row_table<'lua>(lua: &'lua Lua, row: &Row, result: Value<'lua>) -> mlua::Result<Table<'lua>> {
    let table = lua.create_table()?;
    table.raw_set("mod_id", row.mod_id.as_str())?;
    table.raw_set("priority", row.priority)?;
    table.raw_set("result", result)?;
    Ok(table)
}

/// The engine events: stored values, the shared character and map edits.
struct Campaign<'a> {
    event: Event<'a>,
    live: Option<&'a dyn LiveWorld>,
    storage: Storage,
    choice: Option<(String, i32)>,
    death: bool,
    messages: Vec<String>,
    vehicles: BTreeMap<u32, String>,
}

impl Host for Campaign<'_> {
    fn live(&self) -> Option<&dyn LiveWorld> {
        self.live
    }
    fn start(&mut self, program: &Program) -> Result<Lua> {
        let lua = program.start()?;
        self.storage.apply(&program.id, &lua)?;
        if let Some((_, choice)) = self.choice.as_ref().filter(|c| c.0 == program.id) {
            checked(lua.set_named_registry_value("crt.choice", *choice))?;
        }
        Ok(lua)
    }
    fn params<'lua>(&mut self, lua: &'lua Lua, name: &str) -> mlua::Result<Table<'lua>> {
        let params = lua.create_table()?;
        if let Some(map) = super::bindings::parameters(lua, self.event, &params)? {
            lua.set_named_registry_value(&format!("crt.bus.map.{name}"), map)?;
        }
        Ok(params)
    }
    fn before(&mut self, lua: &Lua, switched: bool) -> Result<()> {
        if self.death && switched {
            self.storage.apply_character(lua)?;
        }
        Ok(())
    }
    fn after(&mut self, lua: &Lua, name: &str) -> Result<()> {
        if self.death {
            self.storage.capture_character(lua)?;
        }
        if matches!(self.event, Event::Map(_)) {
            let map: mlua::AnyUserData =
                checked(lua.named_registry_value(&format!("crt.bus.map.{name}")))?;
            let edits = std::mem::take(
                &mut checked(map.borrow_mut::<super::bindings::Map>())?.replacements,
            );
            self.vehicles.extend(edits);
        }
        Ok(())
    }
    fn direct(&mut self, program: &Program) -> Result<()> {
        if program.ebook() {
            let Event::Load(now) = self.event else {
                anyhow::bail!("unexpected tablet hook")
            };
            super::ebook::load(program, now)
        } else {
            let mut next = self.storage.clone();
            let mut lines = vec![];
            super::devices::passive(&mut next, program, self.event, &mut lines)?;
            self.storage = next;
            self.messages.extend(lines);
            Ok(())
        }
    }
}

impl Session {
    /// Run the names of an event over all mods. An error changes nothing.
    pub(super) fn chain(
        &mut self,
        event: Event<'_>,
        stop: Stop,
        live: Option<&dyn LiveWorld>,
    ) -> Result<(Reply, BTreeMap<u32, String>)> {
        let programs = self.programs.clone();
        let has_character = self.storage.has_character();
        let mut host = Campaign {
            event,
            live,
            storage: self.storage.clone(),
            choice: match &self.menu {
                Some(menu) => Some((menu.id.clone(), self.storage.choice()?.unwrap_or(-1))),
                None => None,
            },
            death: has_character
                && (live.is_some()
                    || matches!(
                        event,
                        Event::Killed(..) | Event::NpcKilled | Event::Character(_)
                    )),
            messages: vec![],
            vehicles: BTreeMap::new(),
        };
        let mut bus = Bus::new(&programs);
        let mut reply = Reply::default();
        let label = format!("{:?}", event.names());
        let tolerant = matches!(event, Event::Save(_) | Event::Load(_));
        for &name in event.names() {
            if !self.calls.hears(name) {
                continue;
            }
            reply = bus.run(
                name,
                &label,
                stop,
                !matches!(event, Event::Map(_)),
                tolerant,
                |p| !p.house_remote() && !p.civilians() && !p.rpg(),
                &mut host,
            )?;
        }
        let out = bus.finish();
        let mut errors = out.errors;
        for (index, program, lua) in out.ran {
            if tolerant && out.failed.contains(&index) {
                continue;
            }
            if tolerant {
                let mut next = host.storage.clone();
                match next.capture(&program.id, &lua) {
                    Ok(()) => host.storage = next,
                    Err(e) => errors.push(e.context(format!("{} {label}", program.id))),
                }
            } else {
                host.storage.capture(&program.id, &lua)?;
            }
        }
        self.storage = host.storage;
        for line in host.messages.into_iter().chain(out.log) {
            self.message(line);
        }
        for err in errors {
            self.report_error(err);
        }
        Ok((reply, host.vehicles))
    }
    /// Ask the hooks of an event that has one name. `Err` changes nothing.
    #[allow(dead_code)]
    pub(crate) fn ask(&mut self, event: Event<'_>, stop: Stop) -> Result<Reply> {
        self.ask_live(event, stop, None)
    }
    pub(crate) fn ask_live(
        &mut self,
        event: Event<'_>,
        stop: Stop,
        live: Option<&dyn LiveWorld>,
    ) -> Result<Reply> {
        if !self.accepts(event) {
            return Ok(Reply::default());
        }
        Ok(self.chain(event, stop, live)?.0)
    }
    /// Run two independent events (e.g. `on_player_try_move` and
    /// `on_character_try_move`) sequentially on one `Bus` so each mod starts
    /// its VM and captures `Storage` at most once. Both run with their own `Stop`.
    pub(crate) fn ask_pair_live(
        &mut self,
        first: Event<'_>,
        second: Event<'_>,
        stop: Stop,
        live: Option<&dyn LiveWorld>,
    ) -> Result<bool> {
        let run_first = self.accepts(first);
        let run_second = self.accepts(second);
        if !run_first && !run_second {
            return Ok(true);
        }
        if !(run_first && run_second) {
            let event = if run_first { first } else { second };
            return Ok(self.ask_live(event, stop, live)?.allowed);
        }
        if !self.calls.shared() {
            let a = self.ask_live(first, stop, live)?.allowed;
            let b = self.ask_live(second, stop, live)?.allowed;
            return Ok(a && b);
        }
        let programs = self.programs.clone();
        let has_character = self.storage.has_character();
        let death = has_character
            && (live.is_some()
                || matches!(
                    first,
                    Event::Killed(..) | Event::NpcKilled | Event::Character(_)
                )
                || matches!(
                    second,
                    Event::Killed(..) | Event::NpcKilled | Event::Character(_)
                ));
        let mut host = Campaign {
            event: first,
            live,
            storage: self.storage.clone(),
            choice: match &self.menu {
                Some(menu) => Some((menu.id.clone(), self.storage.choice()?.unwrap_or(-1))),
                None => None,
            },
            death,
            messages: vec![],
            vehicles: BTreeMap::new(),
        };
        let mut bus = Bus::new(&programs);
        let mut allowed = true;
        for event in [first, second] {
            host.event = event;
            let label = format!("{:?}", event.names());
            for &name in event.names() {
                if !self.calls.hears(name) {
                    continue;
                }
                let reply = bus.run(
                    name,
                    &label,
                    stop,
                    true,
                    false,
                    |p| !p.house_remote() && !p.civilians() && !p.rpg(),
                    &mut host,
                )?;
                allowed = allowed && reply.allowed;
            }
        }
        let out = bus.finish();
        for (_, program, lua) in out.ran {
            host.storage.capture(&program.id, &lua)?;
        }
        self.storage = host.storage;
        for line in host.messages.into_iter().chain(out.log) {
            self.message(line);
        }
        Ok(allowed)
    }
    /// Hooks that mods registered and this campaign does not call, by mod.
    pub(crate) fn waiting(&self) -> Vec<(&str, Vec<&str>)> {
        self.programs
            .iter()
            .filter_map(|p| {
                let names: Vec<_> = p
                    .hooks
                    .iter()
                    .map(String::as_str)
                    .filter(|name| !self.calls.hears(name))
                    .collect();
                (!names.is_empty()).then_some((p.id.as_str(), names))
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::mods::lua::LuaRuntime;

    /// A session of mods `a`, `b` and so on, each with one preload script.
    fn session(scripts: &[&str]) -> Session {
        let programs = scripts
            .iter()
            .enumerate()
            .map(|(i, script)| {
                let mut program = Program {
                    id: ["a", "b", "c"][i].into(),
                    expose_hooks: true,
                    hooks: BTreeSet::new(),
                    entries: BTreeMap::new(),
                    iuse: BTreeSet::new(),
                    ai: BTreeSet::new(),
                    callbacks: BTreeSet::new(),
                    scripts: vec![("preload.lua", (*script).into())],
                };
                let lua = program.start().unwrap();
                program.register(&lua).unwrap();
                program
            })
            .collect();
        let runtime = LuaRuntime {
            catalog: 0,
            hash: 0,
            programs,
            startup_log: vec![],
            skills: Vec::new().into(),
            appearance: Vec::new().into(),
            no_practice: false,
        };
        Session::new(&runtime, Calls::new(true, |_| false))
            .unwrap()
            .unwrap()
    }
    fn text(s: &str) -> Option<Answer> {
        Some(Answer::Text(s.into()))
    }
    fn said(session: &Session) -> Vec<&str> {
        session.messages().iter().map(String::as_str).collect()
    }

    /// CRT must know every name that BN knows, or a mod that BN loads is
    /// refused. Read `hook_names` from the BN source and compare the two sets.
    #[test]
    fn every_bn_hook_has_one_row() {
        let path =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../src/catalua_hooks.cpp");
        let source = std::fs::read_to_string(path).unwrap();
        let list = source.split_once("hook_names = std::array").unwrap().1;
        let list = list.split_once("};").unwrap().0;
        let bn: BTreeSet<_> = list.split('"').skip(1).step_by(2).collect();
        let crt: BTreeSet<_> = super::super::HOOKS.iter().map(|h| h.name).collect();
        assert_eq!(bn.len(), 68);
        assert_eq!(super::super::HOOKS.len(), 68);
        assert_eq!(crt, bn);
    }

    /// The chain of `tests/catalua_test.cpp:3720` in BN: each hook gets the
    /// result of the one before it, and every result has a row. Register the
    /// priorities 0, 5 and 10 and ask once.
    #[test]
    fn a_hook_sees_the_previous_value_and_the_caller_gets_every_row() {
        let mut s = session(&[r#"
            local function hook(name)
                return function(params)
                    gdebug.log_info(name .. " after " .. tostring(params.prev)
                        .. " rows " .. #params.results)
                    return name
                end
            end
            game.add_hook('on_game_save', hook('legacy'))
            game.add_hook('on_game_save', {priority = 5, fn = hook('five')})
            game.add_hook('on_game_save', {priority = 10, mod_id = 'x', fn = hook('ten')})
        "#]);
        let reply = s.ask(Event::Save(0), Stop::Never).unwrap();
        assert_eq!(
            said(&s),
            [
                "a: ten after nil rows 0",
                "a: five after ten rows 1",
                "a: legacy after five rows 2"
            ]
        );
        let row = |mod_id: &str, priority, result| Row {
            mod_id: mod_id.into(),
            priority,
            result: text(result),
        };
        assert_eq!(
            reply.rows,
            [
                row("x", 10, "ten"),
                row("a", 5, "five"),
                row("a", 0, "legacy")
            ]
        );
        assert!(reply.allowed);
    }

    /// BN stops at a refusal only where the caller asks for it
    /// (`tests/catalua_test.cpp:3743`). Count the calls and read `allowed`
    /// for `false`, for a returned table and for both kinds of caller.
    #[test]
    fn an_early_exit_stops_at_the_first_refusal() {
        let ask = |first: &str, stop| {
            let script = format!(
                "game.add_hook('on_game_save', {{priority = 10, fn = function() {first} end}})
                 game.add_hook('on_game_save', function() return true end)"
            );
            session(&[&script]).ask(Event::Save(0), stop).unwrap()
        };
        let brief = |r: Reply| (r.rows.len(), r.allowed, r.values);
        let no = vec![("message".to_owned(), Answer::Text("no".into()))];
        assert_eq!(brief(ask("return false", Stop::Early)), (1, false, vec![]));
        assert_eq!(brief(ask("return false", Stop::Never)), (2, false, vec![]));
        let refusal = "return {allowed = false, message = 'no'}";
        assert_eq!(brief(ask(refusal, Stop::Early)), (1, false, no.clone()));
        assert_eq!(brief(ask(refusal, Stop::Never)), (2, true, vec![]));
        assert_eq!(
            brief(ask("return {message = 'no'}", Stop::Early)),
            (2, true, no)
        );
    }

    /// Mods run in separate VMs. Plain values and the keys of `results` go
    /// from one to the next, a function stays with its mod, and a refusal
    /// written into `params.results` counts.
    #[test]
    fn plain_values_cross_between_mods_and_functions_do_not() {
        let mut s = session(&[
            r#"
            local mine
            game.add_hook('on_game_save', {priority = 4, fn = function(params)
                params.results.list = {1, {x = 'y'}}
                mine = function() return 'own' end
                params.results.call = mine
                return mine
            end})
            game.add_hook('on_game_save', {priority = 1, fn = function(params)
                gdebug.log_info(type(params.prev) .. ' ' .. params.results.call()
                    .. ' ' .. params.results[3].mod_id)
            end})
            game.add_hook('on_game_save', {priority = 3, fn = function(params)
                gdebug.log_info(params.prev())
                return 'plain'
            end})
        "#,
            r#"
            game.add_hook('on_game_save', {priority = 2, fn = function(params)
                gdebug.log_info(params.prev .. ' ' .. params.results.list[2].x
                    .. ' ' .. tostring(params.results.call))
                params.results.allowed = false
                return {deep = {{{{{}}}}}}
            end})
        "#,
        ]);
        let reply = s.ask(Event::Save(0), Stop::Never).unwrap();
        assert_eq!(said(&s), ["a: own", "b: plain y nil", "a: nil own b"]);
        assert!(!reply.allowed);
        assert_eq!(reply.rows[0].result, Some(Answer::Opaque));
        // Above the depth limit a value has no plain form.
        assert_eq!(reply.rows[2].result, Some(Answer::Opaque));
        assert_eq!(reply.values.len(), 2);
    }

    /// An event without a hook starts no VM and changes nothing.
    #[test]
    fn a_question_without_a_hook_has_the_default_answer() {
        let mut s = session(&["game.add_hook('on_game_load', function() return false end)"]);
        assert_eq!(
            s.ask(Event::Save(0), Stop::Early).unwrap(),
            Reply::default()
        );
        assert!(s.waiting().is_empty());
    }

    /// What: verifies `clear_list` and `clear_table` clear populated Lua tables
    /// across 200 iterations without leaking Lua stack slots, while keeping the
    /// same table object valid for local references.
    /// Why: `mlua` 0.9.9's `Table::clear` leaks one stack slot per call and
    /// overflows after repeated calls.
    /// How: repeatedly fills and clears both a sequence and a mixed-key table
    /// on one VM, checking emptiness and reference identity via Lua.
    #[test]
    fn clear_list_and_clear_table_do_not_leak_stack_and_keep_identity() {
        let lua = Lua::new();
        let list = lua.create_table().unwrap();
        let map = lua.create_table().unwrap();
        lua.globals().set("crt_ref", map.clone()).unwrap();
        for i in 0..200 {
            list.raw_push(i).unwrap();
            list.raw_push("entry").unwrap();
            clear_list(&list).unwrap();
            assert_eq!(list.raw_len(), 0);

            map.raw_set("key", i).unwrap();
            map.raw_set(1, "arr").unwrap();
            clear_table(&map).unwrap();
            assert!(map.clone().pairs::<Value, Value>().next().is_none());
        }
        map.raw_set("after", 42).unwrap();
        let seen: i64 = lua.load("return crt_ref.after").eval().unwrap();
        assert_eq!(seen, 42);
    }

    /// What: verifies lazy `game.hooks` tables only allocate accessed hooks,
    /// rebuild cleared hooks when set back to `nil`, and reject unknown keys.
    /// Why: `registry::install` previously allocated 204 tables eagerly and
    /// rebuilt all 68 hooks on every VM sync.
    /// How: inspects `game.hooks` raw keys before/after accessing `on_shoot`,
    /// clears `on_shoot` to `nil` across `sync()`, and checks unknown rejection.
    #[test]
    fn lazy_hook_tables_sync_and_reject_unknown_keys() {
        let lua = Lua::new();
        let game = lua.create_table().unwrap();
        install(&lua, &game, true).unwrap();
        let hooks: Table = game.raw_get("hooks").unwrap();
        assert!(hooks.clone().pairs::<Value, Value>().next().is_none());
        lua.globals().raw_set("game", game.clone()).unwrap();
        lua.load("table.insert(game.hooks.on_shoot, function() end)")
            .exec()
            .unwrap();
        sync(&lua).unwrap();
        assert_eq!(entries(&lua, "on_shoot").unwrap().len(), 1);
        assert!(entries(&lua, "on_throw").unwrap().is_empty());

        lua.load("game.hooks.on_shoot = nil").exec().unwrap();
        sync(&lua).unwrap();
        assert!(entries(&lua, "on_shoot").unwrap().is_empty());

        assert!(lua
            .load("table.insert(game.hooks.unknown, function() end)")
            .exec()
            .is_err());
        lua.load("game.hooks.unknown = {function() end}")
            .exec()
            .unwrap();
        assert!(sync(&lua).unwrap_err().to_string().contains("unknown"));
    }

    /// What: verifies `ask_pair_live` shares a single Lua VM across both
    /// move hooks (`on_player_try_move` and `on_character_try_move`) and still
    /// runs the second hook even when the first returns `false`.
    /// Why: avoids spinning up two VMs and capturing `Storage` twice per move
    /// while preserving BN's independent `Stop::Early` evaluation.
    /// How: increments a VM-local counter in both hooks while returning `false`
    /// from `on_player_try_move`, asserting `allowed == false` and count `2`.
    #[test]
    fn ask_pair_live_shares_one_vm_and_runs_both_stop_early() {
        let mut program = Program {
            id: "a".into(),
            expose_hooks: true,
            hooks: BTreeSet::new(),
            entries: BTreeMap::new(),
            iuse: BTreeSet::new(),
            ai: BTreeSet::new(),
            callbacks: BTreeSet::new(),
            scripts: vec![(
                "preload.lua",
                r#"
                local count = 0
                local store = game.mod_storage[game.current_mod]
                store.calls = 0
                game.add_hook('on_player_try_move', function()
                    count = count + 1
                    store.calls = count
                    gdebug.log_info('p')
                    return false
                end)
                game.add_hook('on_character_try_move', function()
                    count = count + 1
                    store.calls = count
                    gdebug.log_info('c')
                    return true
                end)
                "#
                .into(),
            )],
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
        let mut s = Session::new(&runtime, Calls::new(true, |_| true))
            .unwrap()
            .unwrap();
        let params = super::super::MoveParams {
            is_player: true,
            npc_name: None,
            from: (0, 0, 0),
            to: (1, 0, 0),
            movement_mode: "walk",
            via_ramp: false,
            mounted: false,
        };
        let first = Event::Character(super::super::CharacterEvent::PlayerTryMove(params));
        let second = Event::Character(super::super::CharacterEvent::CharacterTryMove(params));
        assert!(!s.ask_pair_live(first, second, Stop::Early, None).unwrap());
        assert_eq!(said(&s), ["a: p", "a: c"]);
        let saved = serde_json::to_value(s.save(0).unwrap()).unwrap();
        assert_eq!(saved["a"]["calls"]["integer"], 2);
        assert!(s.hears_name("on_player_try_move"));
        assert!(!s.hears_name("on_monster_spawn"));

        let mut non_shared = Session::new(&runtime, Calls::new(false, |_| true))
            .unwrap()
            .unwrap();
        assert!(!non_shared
            .ask_pair_live(first, second, Stop::Early, None)
            .unwrap());
        assert_eq!(said(&non_shared), ["a: p", "a: c"]);
        let non_shared_saved = serde_json::to_value(non_shared.save(0).unwrap()).unwrap();
        assert_eq!(non_shared_saved["a"]["calls"]["integer"], 1);
    }
}
