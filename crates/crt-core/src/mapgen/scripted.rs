//! BN's `"method": "lua"` map records of Lua mods: `mapgen_function_lua` in
//! `src/catalua/catalua_mapgen.cpp`, with the `map` and `mapgendata` objects of
//! `src/catalua_bindings_map.cpp` and `catalua_bindings_mapgen.cpp`.
//!
//! Each call gets a fresh VM of the mod, so a section depends only on its
//! seed: a restored campaign draws the same map again. A function of the VM
//! cannot keep state from one section to the next.

use std::cell::{Cell as Flag, RefCell};
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use anyhow::{Context, Result};
use mlua::{AnyUserDataExt, Error, Function, Lua, Table, Value, Variadic};
use serde_json::json;

use super::{
    loot::ItemPlacement, monster_placement::MonsterPlacement, nested::Update, paint,
    spawn::SpawnRolls, GeneratedMap, MapLibrary, Neighbors, Spawn, SpawnKind,
};
use crate::{
    mods::{LuaRuntime, MapgenProgram},
    overmap::{SiteSection, SECTOR_SIZE},
    random::Random,
    Catalog, Cell, FieldKind, FieldPlacement, Map, Point, TrapPlacement, Wave,
};

const SIZE: (u16, u16) = (SECTOR_SIZE, SECTOR_SIZE);
/// A script may draw another mapgen, which may be a script again.
const MAX_DEPTH: u8 = 4;
/// Set on the two objects, so that `a:f()` and `a.f()` read the same.
const MARK: &str = "__crt_mapgen";

/// The functions of `game.mapgen_functions` of the approved mods.
#[derive(Debug, Default)]
pub(super) struct Scripts {
    programs: Vec<MapgenProgram>,
    /// Function name and the mod that wrote it last, as BN's one state has it.
    functions: BTreeMap<String, usize>,
    notices: Mutex<BTreeSet<String>>,
}

/// A lobby room stays on one thread. Only the map records are shared with
/// other rooms. The library address is an identity key, never dereferenced.
struct RoomScripts {
    library: *const MapLibrary,
    scripts: RefCell<Option<Arc<Scripts>>>,
}

thread_local! {
    static ROOMS: RefCell<Vec<Rc<RoomScripts>>> = const { RefCell::new(Vec::new()) };
}

/// Rc keeps the guard on the thread that installed the scope.
struct ScriptGuard(Rc<RoomScripts>);

impl Drop for ScriptGuard {
    fn drop(&mut self) {
        ROOMS.with(|rooms| rooms.borrow_mut().retain(|room| !Rc::ptr_eq(room, &self.0)));
    }
}

/// Keep the exact target of a restore even if a nested operation opens
/// another scope on the same library.
enum ScriptSlot<'a> {
    Shared(&'a Mutex<Option<Arc<Scripts>>>),
    Room(Rc<RoomScripts>),
}

impl ScriptSlot<'_> {
    fn get(&self) -> Option<Arc<Scripts>> {
        match self {
            Self::Shared(slot) => slot.lock().ok().and_then(|s| s.clone()),
            Self::Room(room) => room.scripts.borrow().clone(),
        }
    }

    fn replace(&self, scripts: Option<Arc<Scripts>>) -> Option<Arc<Scripts>> {
        match self {
            Self::Shared(slot) => slot
                .lock()
                .ok()
                .and_then(|mut s| std::mem::replace(&mut *s, scripts)),
            Self::Room(room) => room.scripts.replace(scripts),
        }
    }
}

/// A failed checkpoint must leave the current map functions and unread
/// notices intact, even if the candidate save installed its own functions.
#[must_use = "commit only after validating the entire checkpoint"]
pub struct MapgenRestore<'a> {
    slot: ScriptSlot<'a>,
    previous: Option<Arc<Scripts>>,
    committed: bool,
}

impl MapgenRestore<'_> {
    /// Keep the restored session's bindings.
    pub fn commit(mut self) {
        self.committed = true;
    }
}

impl Drop for MapgenRestore<'_> {
    fn drop(&mut self) {
        if !self.committed {
            self.slot.replace(self.previous.take());
        }
    }
}

struct Canvas {
    cells: Vec<(String, Option<String>)>,
    spawns: Vec<Spawn>,
    fields: Vec<FieldPlacement>,
    traps: Vec<(Point, String)>,
}

impl Canvas {
    fn cell(&mut self, p: Option<Point>) -> Option<&mut (String, Option<String>)> {
        p.map(|p| &mut self.cells[paint::index(p, SIZE.0)])
    }

    fn rotate(&mut self, turns: u16) {
        let turn = |p| paint::rotate(p, SIZE, turns);
        let mut cells = self.cells.clone();
        for (p, cell) in paint::points(SIZE).zip(&self.cells) {
            cells[paint::index(turn(p), SIZE.0)] = cell.clone();
        }
        self.cells = cells;
        for spawn in &mut self.spawns {
            spawn.position = turn(spawn.position);
        }
        for field in &mut self.fields {
            field.position = turn(field.position);
        }
        for trap in &mut self.traps {
            trap.0 = turn(trap.0);
        }
    }

    fn take(&mut self, map: &Map<'_>) {
        for (p, cell) in paint::points(SIZE).zip(&mut self.cells) {
            if let Some(drawn) = map.at(p) {
                *cell = (
                    drawn.terrain.id.clone(),
                    drawn.furniture.map(|f| f.id.clone()),
                );
            }
        }
    }
}

fn fail(text: impl std::fmt::Display) -> Error {
    Error::runtime(text.to_string())
}

/// An id of BN, with the calls that scripts make on it.
fn id_object<'lua>(lua: &'lua Lua, id: &str) -> mlua::Result<Table<'lua>> {
    let object = lua.create_table()?;
    object.raw_set("id", id)?;
    for name in ["str", "__tostring"] {
        let id = id.to_owned();
        object.raw_set(
            name,
            lua.create_function(move |_, _: Variadic<Value>| Ok(id.clone()))?,
        )?;
    }
    for name in ["str_id", "int_id"] {
        let id = id.to_owned();
        object.raw_set(
            name,
            lua.create_function(move |lua, _: Variadic<Value>| id_object(lua, &id))?,
        )?;
    }
    let meta = lua.create_table()?;
    meta.raw_set(
        "__eq",
        lua.create_function(|_, (a, b): (Table, Table)| {
            Ok(a.raw_get::<_, String>("id")? == b.raw_get::<_, String>("id")?)
        })?,
    )?;
    meta.raw_set("__tostring", object.raw_get::<_, Function>("__tostring")?)?;
    object.set_metatable(Some(meta));
    Ok(object)
}

fn text(value: Option<&Value>) -> mlua::Result<String> {
    match value {
        Some(Value::String(s)) => Ok(s.to_str()?.to_owned()),
        Some(Value::Table(t)) => t.raw_get("id"),
        Some(Value::UserData(u)) => u.call_method("str", ()),
        _ => Err(fail("expected an id")),
    }
}

fn number(value: Option<&Value>, or: Option<i64>) -> mlua::Result<i64> {
    match value {
        Some(Value::Integer(n)) => Ok(*n),
        Some(Value::Number(n)) if n.is_finite() => Ok(*n as i64),
        None | Some(Value::Nil) => or.ok_or_else(|| fail("expected a number")),
        _ => Err(fail("expected a number")),
    }
}

fn pair(value: Option<&Value>) -> mlua::Result<(i64, i64)> {
    match value {
        Some(Value::Table(t)) => Ok((t.get("x")?, t.get("y")?)),
        Some(Value::UserData(u)) => Ok((u.get("x")?, u.get("y")?)),
        _ => Err(fail("expected a point")),
    }
}

/// None outside the section. BN ignores such a square.
fn inside(x: i64, y: i64) -> Option<Point> {
    let max = i64::from(SECTOR_SIZE);
    ((0..max).contains(&x) && (0..max).contains(&y)).then_some(Point {
        x: x as u16,
        y: y as u16,
    })
}

fn at(value: Option<&Value>) -> mlua::Result<Option<Point>> {
    let (x, y) = pair(value)?;
    Ok(inside(x, y))
}

/// The arguments without the object itself.
fn arguments<'lua>(args: Variadic<Value<'lua>>) -> Vec<Value<'lua>> {
    let mut args: Vec<_> = args.into_iter().collect();
    let own = matches!(args.first(), Some(Value::Table(t)) if t.raw_get::<_, bool>(MARK).unwrap_or(false));
    if own {
        args.remove(0);
    }
    args
}

/// An object whose missing methods raise an error with their name.
fn object<'lua>(lua: &'lua Lua, kind: &'static str) -> mlua::Result<Table<'lua>> {
    let table = lua.create_table()?;
    table.raw_set(MARK, true)?;
    let meta = lua.create_table()?;
    meta.raw_set(
        "__index",
        lua.create_function(move |_, (_, key): (Value, String)| {
            Err::<(), _>(fail(format!("CRT does not support {kind}:{key}")))
        })?,
    )?;
    table.set_metatable(Some(meta));
    Ok(table)
}

fn globals(lua: &Lua, seed: u64) -> mlua::Result<()> {
    let g = lua.globals();
    for name in ["Point", "PointOmtMs", "PointRelMs", "PointBubMs"] {
        let t = lua.create_table()?;
        t.raw_set(
            "new",
            lua.create_function(|lua, (x, y): (i64, i64)| {
                let p = lua.create_table()?;
                p.raw_set("x", x)?;
                p.raw_set("y", y)?;
                Ok(p)
            })?,
        )?;
        g.raw_set(name, t)?;
    }
    for name in [
        "TerId",
        "FurnId",
        "FieldTypeId",
        "TrapId",
        "ItypeId",
        "MongroupId",
        "OterId",
    ] {
        let t = lua.create_table()?;
        t.raw_set(
            "new",
            lua.create_function(|lua, id: String| id_object(lua, &id))?,
        )?;
        g.raw_set(name, t)?;
    }
    let time = lua.create_table()?;
    time.raw_set("from_turns", lua.create_function(|_, n: i64| Ok(n))?)?;
    g.raw_set("TimeDuration", time)?;
    let modes = lua.create_table()?;
    for (mode, value) in [("EXACT", 0), ("TYPE", 1), ("PREFIX", 2), ("CONTAINS", 3)] {
        modes.raw_set(mode, value)?;
    }
    g.raw_set("OtMatchType", modes)?;

    let rng = Arc::new(Mutex::new(Random(seed ^ 0x6c75_615f_6d61_7067)));
    let between = |rng: &Mutex<Random>, a: i64, b: i64| {
        let (low, high) = (a.min(b), a.max(b));
        let span = high.abs_diff(low).saturating_add(1);
        let draw = rng.lock().map_or(0, |mut r| r.below(span));
        low.saturating_add_unsigned(draw)
    };
    let gapi = match g.raw_get::<_, Value>("gapi")? {
        Value::Table(t) => t,
        _ => lua.create_table()?,
    };
    let own = rng.clone();
    gapi.raw_set(
        "rng",
        lua.create_function(move |_, (a, b): (i64, i64)| Ok(between(&own, a, b)))?,
    )?;
    g.raw_set("gapi", gapi)?;
    let math: Table = g.raw_get("math")?;
    math.raw_set(
        "random",
        lua.create_function(move |_, args: Variadic<i64>| match args[..] {
            [] => {
                let draw = rng.lock().map_or(0, |mut r| r.next() >> 11);
                Ok(Value::Number(draw as f64 / (1_u64 << 53) as f64))
            }
            [high] => Ok(Value::Integer(between(&rng, 1, high))),
            [low, high, ..] => Ok(Value::Integer(between(&rng, low, high))),
        })?,
    )
}

/// What one call of a function sees.
struct Call<'r, 'a> {
    library: &'r MapLibrary,
    data: &'a Catalog,
    seed: u64,
    id: &'r str,
    around: &'r Neighbors,
    z: i8,
    depth: u8,
    canvas: RefCell<Canvas>,
    rng: RefCell<Random>,
    nests: Flag<u64>,
}

impl<'a> Call<'_, 'a> {
    fn terrain(&self, id: &str) -> mlua::Result<String> {
        let def = self.data.terrain(id);
        def.map(|d| d.id.clone())
            .ok_or_else(|| fail(format!("unknown terrain {id}")))
    }

    fn furniture(&self, id: &str) -> mlua::Result<Option<String>> {
        if id == "f_null" {
            return Ok(None);
        }
        let def = self.data.furniture(id);
        def.map(|d| Some(d.id.clone()))
            .ok_or_else(|| fail(format!("unknown furniture {id}")))
    }

    fn has_flag(&self, p: Option<Point>, flag: &str, terrain: bool, furniture: bool) -> bool {
        let mut canvas = self.canvas.borrow_mut();
        let Some((ter, furn)) = canvas.cell(p) else {
            return false;
        };
        let has = |d: Option<&crate::Definition>| d.is_some_and(|d| d.flags.contains(flag));
        terrain && has(self.data.terrain(ter))
            || furniture && has(furn.as_deref().and_then(|f| self.data.furniture(f)))
    }

    /// The terrain toward one of BN's `t_nesw` indexes.
    fn toward(&self, index: usize) -> &str {
        let unknown = match index {
            8 => "open_air",
            9 => "empty_rock",
            _ => "field",
        };
        self.around.toward(index).unwrap_or(unknown)
    }

    fn rectangle(&self, a: (i64, i64), b: (i64, i64)) -> serde_json::Value {
        json!({"x": [a.0, b.0], "y": [a.1, b.1]})
    }

    fn map_method<'lua>(
        &self,
        lua: &'lua Lua,
        name: &str,
        a: &[Value<'lua>],
    ) -> mlua::Result<Value<'lua>> {
        let first = a.first();
        let yes = |b: bool| Ok(Value::Boolean(b));
        match name {
            "get_map_size" => Ok(Value::Integer(SECTOR_SIZE.into())),
            "get_map_size_in_submaps" => Ok(Value::Integer(2)),
            "set_ter_at" => {
                let id = self.terrain(&text(a.get(1))?)?;
                let p = at(first)?;
                let mut canvas = self.canvas.borrow_mut();
                let cell = canvas.cell(p);
                let done = cell.is_some();
                if let Some(cell) = cell {
                    cell.0 = id;
                }
                yes(done)
            }
            "set_furn_at" => {
                let id = self.furniture(&text(a.get(1))?)?;
                let p = at(first)?;
                if let Some(cell) = self.canvas.borrow_mut().cell(p) {
                    cell.1 = id;
                }
                Ok(Value::Nil)
            }
            "get_ter_at" | "get_furn_at" => {
                let p = at(first)?;
                let mut canvas = self.canvas.borrow_mut();
                let id = canvas.cell(p).map(|c| {
                    if name == "get_ter_at" {
                        c.0.clone()
                    } else {
                        c.1.clone().unwrap_or_else(|| "f_null".into())
                    }
                });
                let none = if name == "get_ter_at" {
                    "t_null"
                } else {
                    "f_null"
                };
                id_object(lua, id.as_deref().unwrap_or(none)).map(Value::Table)
            }
            "has_flag_at" | "has_ter_flag_at" | "has_furn_flag_at" => yes(self.has_flag(
                at(a.get(1))?,
                &text(first)?,
                name != "has_furn_flag_at",
                name != "has_ter_flag_at",
            )),
            "create_item_at" => {
                let id = text(a.get(1))?;
                let item = self.data.item_definition(&id);
                let item = item.ok_or_else(|| fail(format!("unknown item {id}")))?;
                let count = number(a.get(2), Some(1))?;
                // BN's count is the charges of one item.
                let count = if item.count_by_charges {
                    u32::try_from(count).unwrap_or(1).clamp(1, 1_000_000)
                } else {
                    1
                };
                if let Some(p) = at(first)? {
                    let spawns = &mut self.canvas.borrow_mut().spawns;
                    if spawns.len() >= 4096 {
                        return Err(fail("too many placements"));
                    }
                    spawns.push(Spawn::new(SpawnKind::Item, item.id.clone(), p, count));
                }
                Ok(Value::Nil)
            }
            "clear_items_at" => {
                let p = at(first)?;
                let spawns = &mut self.canvas.borrow_mut().spawns;
                spawns.retain(|s| s.kind != SpawnKind::Item || Some(s.position) != p);
                Ok(Value::Nil)
            }
            "place_items" => {
                let group = text(first)?;
                if !self.data.item_groups.contains(&group) {
                    return Err(fail(format!("unknown item group {group}")));
                }
                let mut rule = self.rectangle(pair(a.get(2))?, pair(a.get(3))?);
                rule["item"] = json!(group);
                rule["chance"] = json!(number(a.get(1), None)?.clamp(0, 100));
                let rule: ItemPlacement = serde_json::from_value(rule).map_err(fail)?;
                let mut rolls = SpawnRolls::default();
                rule.roll(None, self.data, &mut self.rng.borrow_mut(), &mut rolls)
                    .map_err(fail)?;
                let flat = matches!(a.get(4), Some(Value::Boolean(true)));
                for spawn in rolls.spawns {
                    if !flat || self.has_flag(Some(spawn.position), "FLAT", true, true) {
                        self.canvas.borrow_mut().spawns.push(spawn);
                    }
                }
                Ok(Value::Nil)
            }
            "place_spawns" => {
                let group = text(first)?;
                if !self.data.groups.contains(&group) {
                    return Err(fail(format!("unknown monster group {group}")));
                }
                let mut rule = self.rectangle(pair(a.get(2))?, pair(a.get(3))?);
                rule["monster"] = json!(group);
                rule["chance"] = json!(number(a.get(1), None)?.clamp(1, 1_000_000));
                let density = match a.get(4) {
                    Some(Value::Number(n)) => *n,
                    Some(Value::Integer(n)) => *n as f64,
                    _ => -1.0,
                };
                rule["density"] = json!(density.clamp(-1.0, 100.0));
                let single = matches!(a.get(5), Some(Value::Boolean(true)));
                let rule: MonsterPlacement = serde_json::from_value(rule).map_err(fail)?;
                let terrain = self.build().map_err(fail)?;
                let mut rolls = SpawnRolls::default();
                rule.roll(None, &terrain, &mut self.rng.borrow_mut(), &mut rolls)
                    .map_err(fail)?;
                if single {
                    rolls.spawns.truncate(1);
                    for spawn in &mut rolls.spawns {
                        spawn.count = 1;
                    }
                }
                self.canvas.borrow_mut().spawns.extend(rolls.spawns);
                Ok(Value::Nil)
            }
            "add_field_at" => {
                let id = text(a.get(1))?;
                let kind = FieldKind::ALL.iter().find(|k| k.id() == id);
                let kind = *kind.ok_or_else(|| fail(format!("unknown field {id}")))?;
                let intensity = number(a.get(2), Some(1))?.clamp(1, 3) as u8;
                let age = number(a.get(3), Some(0))?.clamp(0, i64::from(u32::MAX)) as u32;
                let Some(position) = at(first)? else {
                    return yes(false);
                };
                let fields = &mut self.canvas.borrow_mut().fields;
                if fields.len() >= 4096 {
                    return Err(fail("too many placements"));
                }
                fields.push(FieldPlacement {
                    position,
                    kind,
                    intensity,
                    age,
                });
                yes(true)
            }
            "remove_field_at" => {
                let (p, id) = (at(first)?, text(a.get(1))?);
                let fields = &mut self.canvas.borrow_mut().fields;
                fields.retain(|f| Some(f.position) != p || f.kind.id() != id);
                Ok(Value::Nil)
            }
            "get_trap_at" => {
                let p = at(first)?;
                let canvas = self.canvas.borrow();
                let trap = canvas.traps.iter().find(|t| Some(t.0) == p);
                id_object(lua, trap.map_or("tr_null", |t| &t.1)).map(Value::Table)
            }
            "set_trap_at" | "remove_trap_at" => {
                let p = at(first)?;
                let new = if name == "set_trap_at" {
                    let id = text(a.get(1))?;
                    if id != "tr_null" && self.data.trap(&id).is_none() {
                        return Err(fail(format!("unknown trap {id}")));
                    }
                    Some(id).filter(|id| id != "tr_null")
                } else {
                    None
                };
                let traps = &mut self.canvas.borrow_mut().traps;
                traps.retain(|t| Some(t.0) != p);
                traps.extend(p.zip(new));
                Ok(Value::Nil)
            }
            "is_ot_match" => {
                let (want, id) = (text(first)?, text(a.get(1))?);
                let base = ["_north", "_east", "_south", "_west"]
                    .iter()
                    .find_map(|s| id.strip_suffix(s))
                    .unwrap_or(&id);
                let mode = match a.get(2) {
                    Some(Value::Integer(n)) if (0..=3).contains(n) => *n,
                    Some(Value::Number(n))
                        if n.is_finite() && n.fract() == 0.0 && (0.0..=3.0).contains(n) =>
                    {
                        *n as i64
                    }
                    other => match text(other)?.as_str() {
                        "EXACT" => 0,
                        "TYPE" => 1,
                        "PREFIX" => 2,
                        "CONTAINS" => 3,
                        other => return Err(fail(format!("unknown match type {other}"))),
                    },
                };
                yes(match mode {
                    0 => id == want,
                    1 => base == want,
                    2 => id == want || id.strip_prefix(&want).is_some_and(|r| r.starts_with('_')),
                    _ => id.contains(&want),
                })
            }
            "draw_fill_background" => {
                let id = self.terrain(&text(first)?)?;
                for cell in &mut self.canvas.borrow_mut().cells {
                    *cell = (id.clone(), None);
                }
                Ok(Value::Nil)
            }
            "rotate" => {
                let turns = number(first, None)?.rem_euclid(4) as u16;
                self.canvas.borrow_mut().rotate(turns);
                Ok(Value::Nil)
            }
            "make_rubble" => {
                let rubble = a.get(1).filter(|v| !v.is_nil());
                let floor = a.get(2).filter(|v| !v.is_nil());
                let rubble = match rubble {
                    Some(v) => text(Some(v))?,
                    None => "f_rubble".into(),
                };
                let floor = match floor {
                    Some(v) => text(Some(v))?,
                    None => "t_dirt".into(),
                };
                let (floor, rubble) = (self.terrain(&floor)?, self.furniture(&rubble)?);
                let p = at(first)?;
                if let Some(cell) = self.canvas.borrow_mut().cell(p) {
                    *cell = (floor, rubble);
                }
                Ok(Value::Nil)
            }
            "points_in_radius" => {
                let (x, y) = pair(first)?;
                let radius = number(a.get(1), None)?.clamp(0, SECTOR_SIZE.into());
                let points = lua.create_table()?;
                for dy in -radius..=radius {
                    for dx in -radius..=radius {
                        if let Some(p) = inside(x + dx, y + dy) {
                            let point = lua.create_table()?;
                            point.raw_set("x", p.x)?;
                            point.raw_set("y", p.y)?;
                            points.raw_push(point)?;
                        }
                    }
                }
                Ok(Value::Table(points))
            }
            _ => Err(fail(format!("CRT does not support map:{name}"))),
        }
    }

    fn data_method<'lua>(
        &self,
        lua: &'lua Lua,
        name: &str,
        a: &[Value<'lua>],
    ) -> mlua::Result<Value<'lua>> {
        let terrain = |i| id_object(lua, self.toward(i)).map(Value::Table);
        let base = self.id;
        let turns = ["_north", "_east", "_south", "_west"]
            .iter()
            .position(|s| base.ends_with(s))
            .unwrap_or(0);
        match name {
            "id" => id_object(lua, self.id).map(Value::Table),
            "north" => terrain(0),
            "east" => terrain(1),
            "south" => terrain(2),
            "west" => terrain(3),
            "neast" => terrain(4),
            "seast" => terrain(5),
            "swest" => terrain(6),
            "nwest" => terrain(7),
            "above" => terrain(8),
            "below" => terrain(9),
            "get_nesw" => terrain(number(a.first(), None)?.clamp(0, 7) as usize),
            "zlevel" => Ok(Value::Integer(i64::from(self.z))),
            // It sets values that no function of the two objects reads.
            "set_dir" => Ok(Value::Nil),
            "get_rotation" => Ok(Value::Integer(turns as i64)),
            "get_rot_suffix" => {
                let suffix = ["_north", "_east", "_south", "_west"][turns];
                lua.create_string(suffix).map(Value::String)
            }
            "fill_groundcover" => {
                let id = self.terrain("t_region_groundcover")?;
                for cell in &mut self.canvas.borrow_mut().cells {
                    *cell = (id.clone(), None);
                }
                Ok(Value::Nil)
            }
            "nest" => {
                let id = text(a.first())?;
                let (x, y) = pair(a.get(1))?;
                self.nest(&id, x, y).map_err(fail)?;
                Ok(Value::Nil)
            }
            "generate" => {
                self.generate(&text(a.first())?).map_err(fail)?;
                Ok(Value::Nil)
            }
            _ => Err(fail(format!("CRT does not support mapgendata:{name}"))),
        }
    }

    fn next_seed(&self) -> u64 {
        self.nests.set(self.nests.get() + 1);
        Random(self.seed ^ self.nests.get().wrapping_mul(0x9e37_79b9_7f4a_7c15)).next()
    }

    fn nest(&self, id: &str, x: i64, y: i64) -> Result<()> {
        anyhow::ensure!(self.nests.get() < 64, "too many nested maps");
        let p = inside(x, y).context("nested map outside the section")?;
        let nested = &self.library.extended.nested;
        anyhow::ensure!(
            nested.has_chunk(self.data, id),
            "unknown or unsupported nested mapgen {id}"
        );
        let update = Update::read(json!({"place_nested": [{"chunks": [id], "x": p.x, "y": p.y}]}))
            .context("bad nested map")?;
        let base = GeneratedMap {
            map: self.build()?,
            spawns: self.canvas.borrow().spawns.clone(),
        };
        let drawn = nested
            .overlay(&update, self.data, &base, self.next_seed())?
            .with_context(|| format!("unsupported nested mapgen {id}"))?;
        self.canvas.borrow_mut().spawns.clear();
        self.merge(drawn);
        Ok(())
    }

    fn generate(&self, id: &str) -> Result<()> {
        anyhow::ensure!(self.depth < MAX_DEPTH, "mapgen functions nest too deeply");
        anyhow::ensure!(self.nests.get() < 64, "too many nested maps");
        let seed = self.next_seed();
        let drawn = if id != self.id {
            match self
                .library
                .scripted(self.data, id, seed, self.around, self.z, 0, self.depth + 1)
            {
                Some(drawn) => drawn?,
                None => self.library.build_populated_json(self.data, id, seed)?,
            }
        } else {
            self.library.build_populated_json(self.data, id, seed)?
        };
        let mut canvas = self.canvas.borrow_mut();
        canvas.spawns.clear();
        canvas.fields.clear();
        canvas.traps.clear();
        drop(canvas);
        self.merge(drawn);
        Ok(())
    }

    fn merge(&self, drawn: GeneratedMap<'a>) {
        let mut canvas = self.canvas.borrow_mut();
        canvas.take(&drawn.map);
        canvas.spawns.extend(drawn.spawns);
        canvas
            .fields
            .extend(drawn.map.initial_fields.iter().copied());
        let traps = drawn.map.initial_traps.iter();
        canvas
            .traps
            .extend(traps.map(|t| (t.position, t.id.to_owned())));
    }

    /// The canvas as a map.
    fn build(&self) -> Result<Map<'a>> {
        let canvas = self.canvas.borrow();
        let cells = canvas
            .cells
            .iter()
            .map(|(ter, furn)| {
                Ok(Cell {
                    terrain: self
                        .data
                        .terrain(ter)
                        .with_context(|| format!("no {ter}"))?,
                    furniture: furn.as_deref().and_then(|f| self.data.furniture(f)),
                })
            })
            .collect::<Result<Vec<_>>>()?;
        Ok(Map::from_cells(self.data, SIZE.0, SIZE.1, cells))
    }

    fn run(&self, lua: &Lua, function: &str) -> mlua::Result<()> {
        let game: Table = lua.globals().raw_get("game")?;
        let functions: Table = game.raw_get("mapgen_functions")?;
        let function: Function = functions.raw_get(function)?;
        lua.scope(|scope| {
            let data = object(lua, "mapgendata")?;
            let map = object(lua, "map")?;
            for name in [
                "id",
                "north",
                "east",
                "south",
                "west",
                "neast",
                "seast",
                "swest",
                "nwest",
                "above",
                "below",
                "get_nesw",
                "zlevel",
                "set_dir",
                "get_rotation",
                "get_rot_suffix",
                "fill_groundcover",
                "nest",
                "generate",
            ] {
                data.raw_set(
                    name,
                    scope.create_function(move |lua, args: Variadic<Value>| {
                        self.data_method(lua, name, &arguments(args))
                    })?,
                )?;
            }
            for name in [
                "get_map_size",
                "get_map_size_in_submaps",
                "set_ter_at",
                "get_ter_at",
                "set_furn_at",
                "get_furn_at",
                "has_flag_at",
                "has_ter_flag_at",
                "has_furn_flag_at",
                "create_item_at",
                "clear_items_at",
                "place_items",
                "place_spawns",
                "add_field_at",
                "remove_field_at",
                "get_trap_at",
                "set_trap_at",
                "remove_trap_at",
                "is_ot_match",
                "draw_fill_background",
                "rotate",
                "make_rubble",
                "points_in_radius",
            ] {
                map.raw_set(
                    name,
                    scope.create_function(move |lua, args: Variadic<Value>| {
                        self.map_method(lua, name, &arguments(args))
                    })?,
                )?;
            }
            function.call::<_, ()>((data, map))
        })
    }
}

impl MapLibrary {
    /// Start with no mapgen scripts on this thread for this library. Keep
    /// the guard through setup, play and restore. Dropping it restores any
    /// previous scope, including when leaving a room after a panic.
    #[must_use = "keep the guard until the room closes"]
    pub fn isolated_scripts(&self) -> impl Drop + '_ {
        let room = Rc::new(RoomScripts {
            library: self,
            scripts: RefCell::new(None),
        });
        ROOMS.with(|rooms| rooms.borrow_mut().push(Rc::clone(&room)));
        ScriptGuard(room)
    }

    fn script_slot(&self) -> ScriptSlot<'_> {
        ROOMS.with(|rooms| {
            rooms
                .borrow()
                .iter()
                .rfind(|room| std::ptr::eq(room.library, self))
                .cloned()
                .map_or(ScriptSlot::Shared(&self.scripts), ScriptSlot::Room)
        })
    }

    /// Start the candidate checkpoint without the current game's scripts.
    /// Dropping the guard before committing reinstates the old bindings.
    pub fn begin_mapgen_restore(&self) -> MapgenRestore<'_> {
        let slot = self.script_slot();
        let previous = slot.replace(None);
        MapgenRestore {
            slot,
            previous,
            committed: false,
        }
    }

    /// Let the `mapgen_functions` of the approved mods draw their records.
    /// An older campaign keeps the maps that it had.
    pub fn attach_mapgen(&self, runtime: Option<&LuaRuntime>, wave: Option<Wave>) {
        let scripts = runtime
            .filter(|_| {
                wave.is_some_and(|w| w.reaches(crate::world::gates::LUA_DATA_TABLES_MAPGEN))
            })
            .map(|runtime| {
                let mut scripts = Scripts::default();
                for program in runtime.mapgen_programs() {
                    match program.functions() {
                        Ok(names) if names.is_empty() => {}
                        Ok(names) => {
                            let at = scripts.programs.len();
                            scripts.programs.push(program);
                            scripts
                                .functions
                                .extend(names.into_iter().map(|name| (name, at)));
                        }
                        Err(e) => {
                            if let Ok(mut notices) = scripts.notices.lock() {
                                notices.insert(line(program.id(), "start", &e));
                            }
                        }
                    }
                }
                Arc::new(scripts)
            });
        self.script_slot().replace(scripts);
    }

    /// Failures of mapgen functions that the player has not read yet.
    pub fn take_mapgen_notices(&self) -> Vec<String> {
        self.script_slot()
            .get()
            .and_then(|s| s.notices.lock().ok().map(|mut n| std::mem::take(&mut *n)))
            .map_or_else(Vec::new, |n| n.into_iter().collect())
    }

    /// The records of `id` whose function an approved mod wrote.
    fn script_variants(&self, id: &str) -> Vec<(String, u32)> {
        let Some(scripts) = self.script_slot().get() else {
            return Vec::new();
        };
        let records = self.lua_records.get(id).into_iter().flatten();
        records
            .filter(|(name, _)| scripts.functions.contains_key(name))
            .cloned()
            .collect()
    }

    pub(super) fn has_script_map(&self, id: &str) -> bool {
        !self.script_variants(id).is_empty()
    }

    /// `scripted` against the weight of the JSON records of `id`.
    pub(super) fn scripted_for<'a>(
        &self,
        data: &'a Catalog,
        id: &str,
        seed: u64,
        around: &Neighbors,
        z: i8,
    ) -> Option<Result<GeneratedMap<'a>>> {
        if !self.has_script_map(id) {
            return None;
        }
        let other = match self.sections.get(id) {
            Some(sections) => sections.iter().map(|s| u64::from(s.1)).sum(),
            None => self
                .extended
                .variants(data, id)
                .map(|v| u64::from(v.1))
                .sum(),
        };
        self.scripted(data, id, seed, around, z, other, 0)
    }

    /// Draw `id` with a mod's function, if the roll among its records and the
    /// `other` weight of its JSON records takes one. None leaves the JSON map,
    /// also after a failure.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn scripted<'a>(
        &self,
        data: &'a Catalog,
        id: &str,
        seed: u64,
        around: &Neighbors,
        z: i8,
        other: u64,
        depth: u8,
    ) -> Option<Result<GeneratedMap<'a>>> {
        let variants = self.script_variants(id);
        let total: u64 = variants.iter().map(|v| u64::from(v.1)).sum();
        if total == 0 {
            return None;
        }
        let mut pick = Random(!seed ^ 0x6c75_615f_7069_636b).below(total + other);
        let name = variants.into_iter().find_map(|(name, weight)| {
            let here = pick < u64::from(weight);
            pick = pick.saturating_sub(u64::from(weight));
            here.then_some(name)
        })?;
        let scripts = self.script_slot().get()?;
        let program = &scripts.programs[*scripts.functions.get(&name)?];
        match self.draw(program, &name, data, id, seed, around, z, depth) {
            Ok(drawn) => Some(Ok(drawn)),
            Err(e) => {
                if let Ok(mut notices) = scripts.notices.lock() {
                    notices.insert(line(program.id(), &name, &e));
                }
                (other == 0).then_some(Err(e))
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw<'a>(
        &self,
        program: &MapgenProgram,
        name: &str,
        data: &'a Catalog,
        id: &str,
        seed: u64,
        around: &Neighbors,
        z: i8,
        depth: u8,
    ) -> Result<GeneratedMap<'a>> {
        let lua = program.start()?;
        globals(&lua, seed).map_err(|e| anyhow::anyhow!("{e}"))?;
        let ground = data
            .terrain("t_region_groundcover")
            .context("no ground terrain")?;
        let call = Call {
            library: self,
            data,
            seed,
            id,
            around,
            z,
            depth,
            canvas: RefCell::new(Canvas {
                cells: vec![(ground.id.clone(), None); usize::from(SECTOR_SIZE).pow(2)],
                spawns: Vec::new(),
                fields: Vec::new(),
                traps: Vec::new(),
            }),
            rng: RefCell::new(Random(seed)),
            nests: Flag::new(0),
        };
        call.run(&lua, name).map_err(|e| anyhow::anyhow!("{e}"))?;
        let mut map = call.build()?;
        let canvas = call.canvas.into_inner();
        let mut spawns = canvas.spawns;
        spawns.retain(|s| data.spawn_enabled(s.kind, &s.id));
        map.initial_fields = canvas.fields;
        map.initial_traps = canvas
            .traps
            .iter()
            .filter_map(|(position, id)| {
                Some(TrapPlacement {
                    position: *position,
                    id: data.trap(id)?.id.as_str(),
                })
            })
            .collect();
        map.resolve_region(&mut Random(seed ^ 0x6c75_615f_7265_6769));
        map.section_seed = Some(seed);
        map.section = Some(SiteSection {
            map: id.into(),
            origin: Point { x: 0, y: 0 },
            turns: 0,
        });
        Ok(GeneratedMap { map, spawns })
    }

    /// Keep the function and weight of one `"method": "lua"` record. BN reads
    /// `luamethod` for it. A record without one, or a grid of ids, is left out.
    pub(super) fn add_script_record(&mut self, entry: &serde_json::Value) {
        let Some(function) = entry["luamethod"].as_str() else {
            return;
        };
        let weight = entry["weight"].as_u64().unwrap_or(1000);
        let weight = u32::try_from(weight).unwrap_or(u32::MAX);
        let ids: Vec<&str> = match &entry["om_terrain"] {
            serde_json::Value::String(id) => vec![id],
            ids => ids
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|v| v.as_str())
                .collect(),
        };
        for id in ids.into_iter().filter(|_| weight > 0) {
            let records = self.lua_records.entry(id.to_owned()).or_default();
            records.push((function.to_owned(), weight));
        }
    }
}

fn line(module: &str, function: &str, error: &anyhow::Error) -> String {
    let text: String = format!("Lua: {module}: mapgen function {function}: {error:#}")
        .chars()
        .filter(|c| !c.is_control())
        .take(400)
        .collect();
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mods::ModIndex;
    use crate::parallel::{par_map_indexed, scoped_batch_threads, Options, PoolKind};
    use std::fs;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn slimepit_maps() -> (Catalog, MapLibrary, LuaRuntime) {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "crt-scripted-zlevel-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        for id in ["base", "test"] {
            fs::create_dir_all(dir.join(id)).unwrap();
        }
        fs::write(
            dir.join("base/modinfo.json"),
            json!([
                {"type":"MOD_INFO","id":"base","name":"base","core":true},
                {"type":"terrain","id":"t_region_groundcover","name":"ground","symbol":".","move_cost":2},
                {"type":"terrain","id":"t_rock_floor","name":"rock floor","symbol":".","move_cost":2},
                {"type":"terrain","id":"t_wall","name":"wall","symbol":"#","move_cost":0},
                {"type":"terrain","id":"t_slope_up","name":"up","symbol":"<","move_cost":2},
                {"type":"furniture","id":"f_table","name":"table","symbol":"T","move_cost_mod":2}
            ])
            .to_string(),
        )
        .unwrap();
        fs::write(
            dir.join("base/maps.json"),
            json!([
                {"type":"mapgen","method":"lua","om_terrain":["slimepit","slimepit_down"],"luamethod":"slimepit"}
            ])
            .to_string(),
        )
        .unwrap();
        fs::write(
            dir.join("test/modinfo.json"),
            json!([{
                "type":"MOD_INFO","id":"test","name":"test",
                "dependencies":["base"],"lua_api_version":2
            }])
            .to_string(),
        )
        .unwrap();
        fs::write(
            dir.join("test/main.lua"),
            r#"
            game.mapgen_functions["slimepit"] = function(data, map)
                if data:zlevel() == 0 then
                    map:draw_fill_background("t_wall")
                    map:set_furn_at(PointOmtMs.new(0, 12), FurnId.new("f_table"))
                elseif data:zlevel() == -1 and data:above():str() == "slimepit_down" then
                    map:draw_fill_background("t_rock_floor")
                    map:set_ter_at(PointOmtMs.new(2, 2), TerId.new("t_slope_up"))
                else
                    error("unexpected z=" .. tostring(data:zlevel()) .. " above=" .. data:above():str())
                end
            end
            "#,
        )
        .unwrap();
        let (data, maps) = ModIndex::discover(&dir)
            .unwrap()
            .resolve(&["test"])
            .unwrap()
            .load_with_maps()
            .unwrap();
        let runtime = data.start_lua(&["test"]).unwrap();
        fs::remove_dir_all(dir).unwrap();
        (data, maps, runtime)
    }

    /// One room triggers a Lua map error. Another room using the same maps
    /// must neither consume its notice nor disable its approved functions.
    #[test]
    fn isolated_scripts_keep_rooms_and_notices_separate() {
        let (data, maps, runtime) = slimepit_maps();
        let room = maps.isolated_scripts();
        let _batch = scoped_batch_threads(1);
        maps.attach_mapgen(Some(&runtime), Some(Wave::CURRENT));
        let around = Neighbors::default().with("above", "slimepit_down");
        let levels = par_map_indexed(&[-1, -2], Options::new(PoolKind::Batch), |_, &z| {
            maps.scripted(&data, "slimepit", 7, &around, z, 0, 0)
                .map(|result| result.is_ok())
        });
        assert_eq!(levels, [Some(true), Some(false)]);
        std::thread::scope(|scope| {
            scope.spawn(|| {
                assert!(!maps.has_script_map("slimepit"));
                assert!(maps.take_mapgen_notices().is_empty());
                let _other = maps.isolated_scripts();
                maps.attach_mapgen(Some(&runtime), Some(Wave::CURRENT));
                assert!(maps.has_script_map("slimepit"));
                assert!(maps.take_mapgen_notices().is_empty());
                maps.attach_mapgen(None, None);
                assert!(!maps.has_script_map("slimepit"));
            });
        });
        assert!(maps.has_script_map("slimepit"));
        let notices = maps.take_mapgen_notices();
        assert_eq!(notices.len(), 1);
        assert!(notices[0].contains("unexpected z=-2"));
        drop(room);
        assert!(!maps.has_script_map("slimepit"));
    }

    /// A nested restore can fail. Unwinding must restore the outer room,
    /// and closing that room must leave ordinary map generation intact.
    #[test]
    fn isolated_scripts_restore_the_previous_scope_on_unwind() {
        let (_, maps, runtime) = slimepit_maps();
        maps.attach_mapgen(Some(&runtime), Some(Wave::CURRENT));
        let outer = maps.isolated_scripts();
        assert!(!maps.has_script_map("slimepit"));
        let mut other = MapLibrary::default();
        other.add_script_record(&json!({"om_terrain":"slimepit","luamethod":"slimepit"}));
        other.attach_mapgen(Some(&runtime), Some(Wave::CURRENT));
        assert!(other.has_script_map("slimepit"));
        assert!(!maps.has_script_map("slimepit"));
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _inner = maps.isolated_scripts();
            maps.attach_mapgen(Some(&runtime), Some(Wave::CURRENT));
            panic!("room closed");
        }));
        assert!(result.is_err());
        assert!(!maps.has_script_map("slimepit"));
        drop(outer);
        assert!(maps.has_script_map("slimepit"));
    }

    /// Reject a candidate after it replaces both functions and notices.
    /// Check rollback and commit for single-player and isolated room maps.
    #[test]
    fn mapgen_restore_keeps_only_the_accepted_games_notices() {
        let (data, maps, runtime) = slimepit_maps();
        let fail = |z| {
            let result = maps.scripted(&data, "slimepit", 7, &Neighbors::default(), z, 0, 0);
            assert!(matches!(result, Some(Err(_))));
        };
        for isolated in [false, true] {
            let _room = isolated.then(|| maps.isolated_scripts());
            maps.attach_mapgen(Some(&runtime), Some(Wave::CURRENT));
            fail(-2);
            {
                let _candidate = maps.begin_mapgen_restore();
                assert!(!maps.has_script_map("slimepit"));
                maps.attach_mapgen(Some(&runtime), Some(Wave::CURRENT));
                fail(-3);
            }
            assert!(maps.has_script_map("slimepit"));
            let notices = maps.take_mapgen_notices();
            assert_eq!(notices.len(), 1);
            assert!(notices[0].contains("unexpected z=-2"));
            maps.begin_mapgen_restore().commit();
            assert!(!maps.has_script_map("slimepit"));
            {
                let _candidate = maps.begin_mapgen_restore();
                maps.attach_mapgen(Some(&runtime), Some(Wave::CURRENT));
            }
            assert!(!maps.has_script_map("slimepit"));
        }
    }

    /// What: underground Lua mapgen receives its real `z` level and `above`
    /// terrain, and a scripted `slimepit_down` keeps its entry gates clear.
    /// Why: BN's `slimepit.lua` branches on `data:zlevel()` and `data:above()`,
    /// and frontier regions require open ground at gate squares.
    /// How: attach a mod overriding `slimepit` and call `build_level` at
    /// `z = -1` and `slime_pit_entrance` at `z = 0`.
    #[test]
    fn level_z_above_and_slimepit_entrances_reach_lua_mapgen() {
        let (data, maps, runtime) = slimepit_maps();
        maps.attach_mapgen(Some(&runtime), Some(Wave::CURRENT));

        let gate = Point { x: 0, y: 12 };
        let surface = maps
            .slime_pit_entrance(&data, 7, &[gate], &Neighbors::default())
            .unwrap();
        assert_eq!(
            surface.map.at(Point { x: 1, y: 1 }).unwrap().terrain.id,
            "t_wall"
        );
        assert_eq!(
            surface.map.at(gate).unwrap().terrain.id,
            "t_region_groundcover"
        );
        assert!(surface.map.at(gate).unwrap().furniture.is_none());

        let around = Neighbors::default().with("above", "slimepit_down");
        let (below, base_only) = maps.build_level(&data, "slimepit", 7, &around, -1).unwrap();
        assert!(!base_only);
        assert_eq!(
            below.map.at(Point { x: 0, y: 0 }).unwrap().terrain.id,
            "t_rock_floor"
        );
        assert_eq!(
            below.map.at(Point { x: 2, y: 2 }).unwrap().terrain.id,
            "t_slope_up"
        );
        assert!(maps.take_mapgen_notices().is_empty());
    }
}
