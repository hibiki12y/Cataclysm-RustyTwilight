//! Run Civilians against bounded OMT views. The mapgen callback may select
//! one of three existing spawn groups and a legal square near furniture.
//! Host code resolves the actors and their loot from the approved catalog.
mod turn;
use super::{checked, dispatch, ebook, storage::Tripoint, Program, Session};
use crate::{fingerprint::Fingerprint, random::Random, Point, World};
use anyhow::{ensure, Context, Result};
use mlua::{AnyUserData, Error, Function, Lua, Table, UserData, UserDataMethods};
use std::collections::{BTreeMap, BTreeSet};
pub(crate) use turn::CivilianTurn;

const FURNITURE: [&str; 9] = [
    "f_locker",
    "f_wardrobe",
    "f_chair",
    "f_sofa",
    "f_stool",
    "f_bench",
    "f_bed",
    "f_chair_folding",
    "f_armchair",
];
const GROUPS: [&str; 3] = [
    "GROUP_LUA_COMMON_HUMANS",
    "GROUP_LUA_RARE_HUMANS",
    "GROUP_LUA_PRISON_HUMANS",
];
impl Program {
    pub(in crate::catalog::mods::lua) fn civilians(&self) -> bool {
        self.id == "civilians"
    }
}
#[derive(Clone)]
struct Id(String);
impl UserData for Id {
    fn add_methods<'lua, M: UserDataMethods<'lua, Self>>(m: &mut M) {
        m.add_method("int_id", |_, v, ()| Ok(v.0.clone()));
        m.add_method("str_id", |_, v, ()| Ok(v.clone()));
        m.add_method("str", |_, v, ()| Ok(v.0.clone()));
        m.add_method("is_valid", |_, _, ()| Ok(true));
    }
}
struct Interval;
impl UserData for Interval {}
pub(in crate::catalog::mods::lua) fn preload(lua: &Lua) -> mlua::Result<()> {
    let globals = lua.globals();
    let api: Table = globals.raw_get("gapi")?;
    let t = lua.create_table()?;
    t.raw_set(
        "from_turns",
        lua.create_function(|_, n: u32| {
            if n != 10 {
                return Err(Error::runtime("unexpected civilian interval"));
            }
            Ok(Interval)
        })?,
    )?;
    globals.raw_set("TimeDuration", t)?;
    api.raw_set(
        "add_on_every_x_hook",
        lua.create_function(|lua, (span, f): (AnyUserData, Function)| {
            span.borrow::<Interval>()?;
            if lua
                .named_registry_value::<Option<Function>>("crt.civilian_timer")?
                .is_some()
            {
                return Err(Error::runtime("duplicate civilian timer"));
            }
            lua.set_named_registry_value("crt.civilian_timer", f)
        })?,
    )?;
    api.raw_set(
        "register_action_menu_entry",
        lua.create_function(|lua, entry: Table| {
            if entry.raw_get::<_, String>("id")? != "civilians_configure_options"
                || entry.raw_get::<_, String>("category")? != "misc"
                || lua
                    .named_registry_value::<Option<Function>>("crt.civilian_menu")?
                    .is_some()
            {
                return Err(Error::runtime("invalid civilian menu"));
            }
            lua.set_named_registry_value("crt.civilian_menu", entry.raw_get::<_, Function>("fn")?)
        })?,
    )?;
    for name in ["JsonFlagId", "MonsterFactionId"] {
        let ty = lua.create_table()?;
        ty.raw_set(
            "new",
            lua.create_function(|_, id: String| {
                if !matches!(
                    id.as_str(),
                    "PULPED" | "FIELD_DRESS_FAILED" | "civilians" | "zombie"
                ) {
                    return Err(Error::runtime("unsupported civilian id"));
                }
                Ok(Id(id))
            })?,
        )?;
        globals.raw_set(name, ty)?;
    }
    Ok(())
}
pub(in crate::catalog::mods::lua) fn options<'lua>(
    lua: &'lua Lua,
    opts: Table<'lua>,
) -> mlua::Result<()> {
    lua.set_named_registry_value("crt.civilian_options", opts)?;
    lua.globals().raw_set(
        "require",
        lua.create_function(|lua, name: String| {
            if name != "options" {
                return Err(Error::runtime(
                    "only the frozen options module is available",
                ));
            }
            lua.named_registry_value::<Table>("crt.civilian_options")
        })?,
    )
}
pub(in crate::catalog::mods::lua) fn validate(lua: &Lua, p: &Program) -> Result<()> {
    ensure!(
        p.hooks.len() == 1
            && p.hooks.contains("on_mapgen_postprocess")
            && p.ai.is_empty()
            && p.iuse.is_empty(),
        "invalid civilian hooks"
    );
    for name in ["crt.civilian_timer", "crt.civilian_menu"] {
        checked(lua.named_registry_value::<Function>(name))?;
    }
    Ok(())
}
fn prepare(lua: &Lua, seed: u64, now: u64) -> mlua::Result<()> {
    ebook::clock(lua, now / 100)?;
    let mut rng = Random(seed);
    let api: Table = lua.globals().raw_get("gapi")?;
    api.raw_set(
        "rng",
        lua.create_function_mut(move |_, (lo, hi): (i32, i32)| {
            if !matches!((lo, hi), (-2, 2) | (1, 100) | (1, 10000)) {
                return Err(Error::runtime("invalid civilian draw"));
            }
            Ok(lo + rng.below((hi - lo + 1) as u64) as i32)
        })?,
    )
}
struct Terrain(i32);
impl UserData for Terrain {
    fn add_methods<'lua, M: UserDataMethods<'lua, Self>>(m: &mut M) {
        m.add_method("obj", |_, v, ()| Ok(Terrain(v.0)));
        m.add_method("get_movecost", |_, v, ()| Ok(v.0));
    }
}
fn local(p: &AnyUserData) -> mlua::Result<Point> {
    let p = p.borrow::<Tripoint>()?;
    if !(0..24).contains(&p.0) || !(0..24).contains(&p.1) || p.2 != 0 {
        return Err(Error::runtime("outside civilian OMT"));
    }
    Ok(Point {
        x: p.0 as u16,
        y: p.1 as u16,
    })
}
#[derive(Default)]
struct Omt {
    costs: BTreeMap<(u16, u16), i32>,
    furniture: BTreeMap<(u16, u16), String>,
    spawns: Vec<(Point, String)>,
}
impl UserData for Omt {
    fn add_methods<'lua, M: UserDataMethods<'lua, Self>>(m: &mut M) {
        m.add_method("get_map_size", |_, _, ()| Ok(24));
        m.add_method("get_furn_at", |_, map, p: AnyUserData| {
            let p = local(&p)?;
            Ok(map.furniture.get(&(p.x, p.y)).cloned().map(Id))
        });
        m.add_method("get_ter_at", |_, map, p: AnyUserData| {
            let p = local(&p)?;
            Ok(Terrain(map.costs.get(&(p.x, p.y)).copied().unwrap_or(0)))
        });
        m.add_method_mut(
            "place_spawns",
            |_, map, (id, n, a, b, density, single): (String, i32, AnyUserData, AnyUserData, f64, bool)| {
                let p = local(&a)?;
                if !GROUPS.contains(&id.as_str())
                    || n != 1 || local(&b)? != p || density != 1. || !single
                    || map.spawns.len() >= map.furniture.len()
                    || !map.furniture.keys().any(|&(x, y)| p.x.abs_diff(x) <= 2 && p.y.abs_diff(y) <= 2)
                {
                    return Err(Error::runtime("invalid civilian spawn request"));
                }
                map.spawns.push((p, id));
                Ok(())
            },
        );
    }
}
fn install_map(lua: &Lua, terrain: String) -> mlua::Result<()> {
    let point = lua.create_table()?;
    point.raw_set(
        "new",
        lua.create_function(|_, (x, y): (i32, i32)| Ok(Tripoint(x, y, 0)))?,
    )?;
    lua.globals().raw_set("PointOmtMs", point)?;
    let mode = lua.create_table()?;
    mode.raw_set("CONTAINS", "contains")?;
    lua.globals().raw_set("OtMatchType", mode)?;
    let overmap = lua.create_table()?;
    overmap.raw_set(
        "check_ot",
        lua.create_function(move |_, (part, kind, _): (String, String, AnyUserData)| {
            if kind != "contains" {
                return Err(Error::runtime("unsupported terrain comparison"));
            }
            Ok(terrain.contains(&part))
        })?,
    )?;
    lua.globals().raw_set("overmapbuffer", overmap)
}
impl Session {
    pub(crate) fn has_civilians(&self) -> bool {
        self.programs.iter().any(Program::civilians)
    }
    pub(crate) fn populate_civilians(
        &self,
        w: &mut World,
        zone: &str,
        seed: u64,
        arrival: u64,
    ) -> Result<()> {
        let Some(program) = self.programs.iter().find(|p| p.civilians()) else {
            return Ok(());
        };
        let map = w.map();
        let mut areas = BTreeMap::<(u16, u16), Omt>::new();
        for y in 0..map.height() {
            for x in 0..map.width() {
                if let Some(f) = map
                    .at(Point { x, y })
                    .and_then(|cell| cell.furniture)
                    .filter(|f| FURNITURE.contains(&f.id.as_str()))
                {
                    areas
                        .entry((x / 24, y / 24))
                        .or_default()
                        .furniture
                        .insert((x % 24, y % 24), f.id.clone());
                }
            }
        }
        let mut requests = vec![];
        for ((x, y), mut area) in areas {
            let origin = Point {
                x: x * 24,
                y: y * 24,
            };
            let name = map
                .section
                .iter()
                .chain(map.floor_sections.iter())
                .find(|s| s.origin.x / 24 == x && s.origin.y / 24 == y)
                .map_or(zone, |s| s.map.as_str());
            for i in 0..24u16 {
                for j in 0..24u16 {
                    let Some(a) = origin.x.checked_add(i) else {
                        continue;
                    };
                    let Some(b) = origin.y.checked_add(j) else {
                        continue;
                    };
                    if let Some(cell) = map.at(Point { x: a, y: b }) {
                        area.costs.insert((i, j), i32::from(cell.terrain.cost));
                    }
                }
            }
            let mut hash = Fingerprint::new();
            hash.record(&(seed, zone, origin, "civilians"))?;
            let mut rng = Random(hash.finish());
            let lua = program.start()?;
            checked(prepare(&lua, rng.next(), arrival))?;
            checked(install_map(&lua, name.into()))?;
            let view = checked(lua.create_userdata(area))?;
            let params = checked(lua.create_table())?;
            checked(params.raw_set("map", view.clone()))?;
            checked(params.raw_set(
                "omt",
                Tripoint(i32::from(x), i32::from(y), i32::from(map.elevation())),
            ))?;
            checked(dispatch(&lua, "on_mapgen_postprocess", params))?;
            let mut remaining = 4096;
            for (q, group) in checked(view.take::<Omt>())?.spawns {
                let Some(id) = map
                    .catalog()
                    .groups
                    .pick(&group, &mut rng, &mut remaining)?
                else {
                    continue;
                };
                ensure!(
                    id.starts_with("mon_civilian_"),
                    "invalid civilian group member"
                );
                if !map.catalog().spawn_enabled(crate::SpawnKind::Monster, id) {
                    continue;
                }
                let p = Point {
                    x: origin.x.checked_add(q.x).context("civilian x overflow")?,
                    y: origin.y.checked_add(q.y).context("civilian y overflow")?,
                };
                requests.push((p, id.to_string()));
                ensure!(requests.len() <= 4096, "excessive civilian spawns");
            }
        }
        let mut occupied: BTreeSet<_> = w
            .monsters()
            .iter()
            .map(|m| (m.position.x, m.position.y))
            .collect();
        for (p, id) in requests {
            // Keep the frontier clear for later crossings, including when
            // rebuilding a parked zone whose original entry side is unknown.
            if p.x > 0
                && p.y > 0
                && p.x < w.map().width() - 1
                && p.y < w.map().height() - 1
                && w.player() != p
                && w.map().standing_cost(p).is_some()
                && w.npc_at(p).is_none()
                && w.vehicle_at(p).is_none()
                && occupied.insert((p.x, p.y))
            {
                w.spawn_monster(p, &id)?;
            }
        }
        Ok(())
    }
}

/// Resolve the boolean by name, since the mod builds its option list with
/// pairs() and a fresh Lua VM may enumerate it in a different order.
#[derive(Default)]
struct Config(Option<i32>);
impl UserData for Config {
    fn add_methods<'lua, M: UserDataMethods<'lua, Self>>(m: &mut M) {
        m.add_method("title", |_, _, title: String| {
            if title != "Configure Civilians Mod" {
                return Err(Error::runtime("unexpected civilian menu"));
            }
            Ok(())
        });
        m.add_method_mut(
            "add_w_desc",
            |_, menu, (id, name, _): (i32, String, String)| {
                if name.starts_with("Pulping Enabled: ") && menu.0.replace(id).is_some() {
                    return Err(Error::runtime("duplicate civilian option"));
                }
                Ok(())
            },
        );
        m.add_method("query", |lua, menu, ()| {
            if lua.named_registry_value::<bool>("crt.selected")? {
                return Ok(-1);
            }
            lua.set_named_registry_value("crt.selected", true)?;
            menu.0
                .ok_or_else(|| Error::runtime("missing pulping option"))
        });
    }
}
struct Query(bool);
impl UserData for Query {
    fn add_methods<'lua, M: UserDataMethods<'lua, Self>>(m: &mut M) {
        m.add_method_mut("message", |_, q, s: String| {
            q.0 = s.starts_with("Pulping Enabled\n");
            Ok(())
        });
        m.add_method("query_ynq", |lua, q, ()| {
            if !q.0 {
                return Err(Error::runtime("unexpected civilian prompt"));
            }
            Ok(if lua.named_registry_value::<bool>("crt.enable")? {
                "YES"
            } else {
                "NO"
            })
        });
    }
}
pub(super) fn defaults(lua: &Lua) -> Result<()> {
    let opts: Table = checked(lua.named_registry_value("crt.civilian_options"))?;
    let option: Table = checked(opts.raw_get("pulping_enabled"))?;
    let read: Function = checked(option.raw_get("get_value"))?;
    let write: Function = checked(option.raw_get("set_value"))?;
    let default: bool = checked(read.call(()))?;
    checked(write.call::<_, ()>(default))
}
impl Session {
    pub(crate) fn pulping_enabled(&self) -> Option<bool> {
        self.storage.civilian_setting()
    }
    pub(crate) fn set_pulping(&mut self, enabled: bool) -> Result<()> {
        let p = self
            .programs
            .iter()
            .find(|p| p.civilians())
            .context("Civilians not enabled")?;
        let lua = p.start()?;
        self.storage.apply(&p.id, &lua)?;
        checked(lua.set_named_registry_value("crt.selected", false))?;
        checked(lua.set_named_registry_value("crt.enable", enabled))?;
        let list = checked(lua.create_table())?;
        checked(list.raw_set(
            "new",
            checked(lua.create_function(|_, ()| Ok(Config::default())))?,
        ))?;
        checked(lua.globals().raw_set("UiList", list))?;
        let popup = checked(lua.create_table())?;
        checked(popup.raw_set(
            "new",
            checked(lua.create_function(|_, ()| Ok(Query(false))))?,
        ))?;
        checked(lua.globals().raw_set("QueryPopup", popup))?;
        let menu: Function = checked(lua.named_registry_value("crt.civilian_menu"))?;
        checked(menu.call::<_, ()>(()))?;
        let mut next = self.storage.clone();
        next.capture(&p.id, &lua)?;
        ensure!(
            next.civilian_setting() == Some(enabled),
            "unexpected civilian setting"
        );
        self.storage = next;
        Ok(())
    }
}
