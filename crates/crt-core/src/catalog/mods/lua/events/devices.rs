//! Run the original deployable actions and keep their source maps for
//! landing and for charging stations outside the active region.
//! Lua sees local coordinates and requests edits. Only the exact edits and
//! charge changes independently checked against the physical device commit.
mod controls;
mod directory;
use super::{
    checked, dispatch, item_use, storage::Tripoint, Event, LuaMenu, Program, Session, Storage,
};
use crate::{Point, World};
use anyhow::{ensure, Context, Result};
pub(super) use controls::Rates;
use directory::Directory;
pub(super) use directory::Origins;
pub(super) use directory::Projection;
use mlua::{
    AnyUserData, Error, Function, Lua, MetaMethod, Table, UserData, UserDataMethods, Value,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

pub(crate) const RESURRECT: &str = "resurrection_tech";
pub(crate) const TELEPORT: &str = "teleportation_tech";
const REVIVE: &str = "resurrection_anchor_use";
const ANCHOR: &str = "teleporter_anchor_use";
const STATION: &str = "teleporter_station_use";
const REMOTE: &str = "teleporter_controller_use";
pub(super) fn device_mod(action: &str) -> Option<&'static str> {
    match action {
        REVIVE => Some(RESURRECT),
        ANCHOR | STATION | REMOTE => Some(TELEPORT),
        _ => None,
    }
}
impl Program {
    pub(super) fn device_mod(&self) -> bool {
        self.iuse.iter().any(|a| device_mod(a).is_some())
    }
    pub(in crate::catalog::mods::lua) fn check_device_mod(&self) -> Result<()> {
        if self.rpg() || self.iuse.contains(super::rpg::ACTION) {
            self.check_rpg()?;
        }
        if self.drone_mod()
            || self
                .iuse
                .iter()
                .any(|id| super::drones::ACTIONS.contains(&id.as_str()))
        {
            ensure!(
                self.drone_mod()
                    && self.hooks.is_empty()
                    && self.ai.len() == 2
                    && self.iuse.len() == 2
                    && super::drones::ACTIONS
                        .iter()
                        .all(|id| self.iuse.contains(*id)),
                "invalid debug remote hooks"
            );
        }
        if self.ebook() {
            ensure!(
                self.id == super::ebook::ID
                    && self.iuse.len() == 1
                    && self.ai.is_empty()
                    && self.hooks.len() == 1
                    && self.hooks.contains("on_game_load"),
                "invalid e-book callbacks"
            );
        }
        if self.house_remote() {
            ensure!(
                self.id == super::remote::ID
                    && self.iuse.len() == 1
                    && self.ai.is_empty()
                    && self.hooks.len() == 1
                    && self.hooks.contains("on_mapgen_postprocess"),
                "invalid smart remote callbacks"
            );
        }
        if self.device_mod() {
            let death = self.id == RESURRECT;
            ensure!(
                self.iuse
                    .iter()
                    .all(|a| device_mod(a) == Some(self.id.as_str()))
                    && self.iuse.len() == if death { 1 } else { 3 }
                    && self.hooks.len() == if death { 3 } else { 2 }
                    && self.hooks.contains("on_game_load")
                    && self.hooks.contains("on_game_save")
                    && self.hooks.contains("on_character_death") == death
                    && self.ai.is_empty(),
                "invalid Lua device callbacks"
            );
        }
        Ok(())
    }
}

impl Tripoint {
    pub(super) fn new(p: Point, z: i8) -> Self {
        Self(i32::from(p.x), i32::from(p.y), i32::from(z))
    }
    pub(super) fn omt(self) -> Self {
        Self(self.0.div_euclid(24), self.1.div_euclid(24), self.2)
    }
    pub(super) fn distance(self, q: Self) -> u32 {
        f64::from(self.0.abs_diff(q.0))
            .hypot(f64::from(self.1.abs_diff(q.1)))
            .hypot(f64::from(self.2.abs_diff(q.2)))
            .round() as u32
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Station {
    pos: Point,
    placed: u64,
    updated: u64,
    charge: f64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    intervals: Vec<controls::Interval>,
    /// Whole units bought from the grid at the rate in effect at purchase.
    #[serde(default, skip_serializing_if = "no_grid_energy")]
    supplied: u64,
    /// Total overmap distance already paid by this station.
    #[serde(default, skip_serializing_if = "no_grid_energy")]
    spent: u64,
}
fn no_grid_energy(units: &u64) -> bool {
    *units == 0
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Network {
    z: i8,
    anchors: Vec<Point>,
    stations: Vec<Station>,
}
impl Network {
    pub(super) fn check_storage(&self, lua: &Lua, id: &str) -> Result<()> {
        Directory::local("", self)?.check_storage(lua, id)
    }

    pub(super) fn validate(&self, id: &str, configurable: bool) -> Result<()> {
        ensure!(
            !self.anchors.is_empty() || !self.stations.is_empty(),
            "empty Lua device network"
        );
        ensure!(
            self.anchors.len() <= 8
                && self.stations.len() <= 8
                && (id == TELEPORT || self.stations.is_empty()),
            "invalid device count"
        );
        let mut used = BTreeSet::new();
        for p in self
            .anchors
            .iter()
            .chain(self.stations.iter().map(|s| &s.pos))
        {
            ensure!(used.insert((p.x, p.y)), "duplicate deployed device");
        }
        for s in &self.stations {
            ensure!(
                s.placed <= s.updated
                    && s.charge.is_finite()
                    && s.charge >= 0.
                    && (configurable || s.intervals.is_empty())
                    && s.passive()
                        .is_some_and(|passive| s.charge
                            <= s.supplied as f64 + passive + 1e-8 + passive * 1e-12),
                "invalid station charge"
            );
        }
        Ok(())
    }
    fn charge(&mut self, now: u64, rates: Rates) -> Result<()> {
        for s in &mut self.stations {
            s.charge_until(now, rates)?;
        }
        Ok(())
    }
}
impl Station {
    fn balanced(&self, now: u64, linked: bool) -> bool {
        if self.updated > now || self.placed > self.updated {
            return false;
        }
        if !linked {
            return self.supplied == 0 && self.spent == 0;
        }
        let Some(passive) = self.passive() else {
            return false;
        };
        let total = self.supplied as f64 + passive;
        let accounted = self.charge + self.spent as f64;
        let limit = (now - self.placed)
            .saturating_add(1)
            .saturating_mul(2 * directory::MAX_ENTRIES as u64);
        self.supplied <= limit && (accounted - total).abs() <= 1e-8 + total * 1e-12
    }
    fn charge_until(&mut self, now: u64, rates: Rates) -> Result<()> {
        let elapsed = now
            .checked_sub(self.updated)
            .context("station time in the future")?;
        if elapsed > 60 {
            self.record(rates, now);
            self.charge += elapsed as f64 * rates.hourly() / 3600.;
            self.updated = now;
        }
        Ok(())
    }
}

impl Directory {
    fn positions(&self, id: &str) -> impl Iterator<Item = Tripoint> + '_ {
        let full = id == RESURRECT;
        self.anchors.iter().map(move |p| {
            let q = p.absolute;
            if full {
                q
            } else {
                q.omt()
            }
        })
    }
    fn project(&self, lua: &Lua, id: &str) -> mlua::Result<()> {
        let storage: Table = lua.named_registry_value("crt.storage")?;
        let anchors: Table = storage.raw_get("anchor_omt")?;
        for (i, p) in self.positions(id).enumerate() {
            anchors.raw_set((i + 1).to_string(), p)?;
        }
        if id == TELEPORT {
            // Preserve the integer type used by default BN menus. Lua's
            // tostring distinguishes 1 from 1.0 in a restored submenu.
            let hourly = self.rates.hourly();
            if hourly >= 1. {
                storage.raw_set("charge_multiplier", hourly as u32)?;
            } else {
                storage.raw_set("charge_multiplier", hourly)?;
            }
            storage.raw_set("power_charge_kj_multiplier", self.rates.price())?;
            let pos: Table = storage.raw_get("station_pos")?;
            let time: Table = storage.raw_get("station_placement_time")?;
            let charge: Table = storage.raw_get("station_charge")?;
            for (i, s) in self.stations.iter().enumerate() {
                let n = (i + 1).to_string();
                pos.raw_set(n.as_str(), s.location.absolute.omt())?;
                let s = &s.state;
                time.raw_set(n.as_str(), s.updated)?;
                charge.raw_set(n.as_str(), s.charge)?;
            }
        }
        Ok(())
    }
    pub(super) fn check_storage(&self, lua: &Lua, id: &str) -> Result<()> {
        fn table_len(t: &Table) -> Result<usize> {
            let mut n = 0;
            for entry in t.clone().pairs::<mlua::String, Value>() {
                checked(entry)?;
                n += 1;
                ensure!(n <= directory::MAX_ENTRIES, "too many device values");
            }
            Ok(n)
        }
        fn group<'a>(t: &Table<'a>, key: &str, n: usize) -> Result<Table<'a>> {
            let g: Table = checked(t.raw_get(key))?;
            ensure!(table_len(&g)? == n, "unexpected device entries");
            Ok(g)
        }
        fn point(t: &Table, key: &str, p: Tripoint) -> Result<()> {
            let obj: AnyUserData = checked(t.raw_get(key))?;
            ensure!(
                *checked(obj.borrow::<Tripoint>())? == p,
                "device position mismatch"
            );
            Ok(())
        }
        let t: Table = checked(lua.named_registry_value("crt.storage"))?;
        ensure!(
            table_len(&t)? == if id == RESURRECT { 1 } else { 6 },
            "invalid device storage"
        );
        let anchors = group(&t, "anchor_omt", self.anchors.len())?;
        for (i, p) in self.positions(id).enumerate() {
            point(&anchors, &(i + 1).to_string(), p)?;
        }
        if id == TELEPORT {
            ensure!(
                checked(t.raw_get::<_, f64>("charge_multiplier"))? == self.rates.hourly()
                    && checked(t.raw_get::<_, f64>("power_charge_kj_multiplier"))?
                        == f64::from(self.rates.price()),
                "unsupported station configuration"
            );
            let n = self.stations.len();
            let positions = group(&t, "station_pos", n)?;
            let time = group(&t, "station_placement_time", n)?;
            let charge = group(&t, "station_charge", n)?;
            for (i, s) in self.stations.iter().enumerate() {
                let key = (i + 1).to_string();
                point(&positions, &key, s.location.absolute.omt())?;
                let s = &s.state;
                ensure!(
                    checked(time.raw_get::<_, u64>(key.as_str()))? == s.updated
                        && checked(charge.raw_get::<_, f64>(key.as_str()))? == s.charge,
                    "station state mismatch"
                );
            }
        }
        Ok(())
    }
}

struct Turn(u64);
impl UserData for Turn {
    fn add_methods<'lua, M: UserDataMethods<'lua, Self>>(m: &mut M) {
        m.add_method("to_turn", |_, t, ()| Ok(t.0));
    }
}
#[derive(Clone)]
struct Furniture(String);
impl UserData for Furniture {
    fn add_methods<'lua, M: UserDataMethods<'lua, Self>>(m: &mut M) {
        m.add_method("int_id", |_, f, ()| Ok(f.clone()));
        m.add_meta_method(MetaMethod::Eq, |_, f, g: AnyUserData| {
            Ok(f.0 == g.borrow::<Self>()?.0)
        });
        m.add_meta_method(MetaMethod::ToString, |_, f, ()| {
            Ok(format!("FurnIntId[{}][{}]", u8::from(f.0 != "f_null"), f.0))
        });
    }
}
struct Local {
    pos: Tripoint,
    furniture: Furniture,
    placed: Option<String>,
}
fn pos(p: AnyUserData) -> mlua::Result<Tripoint> {
    Ok(*p.borrow::<Tripoint>()?)
}
impl UserData for Local {
    fn add_methods<'lua, M: UserDataMethods<'lua, Self>>(m: &mut M) {
        for name in ["abs_to_bub", "bub_to_abs"] {
            m.add_method(name, |_, _, p: AnyUserData| pos(p));
        }
        m.add_method("get_furn_at", |_, map, p: AnyUserData| {
            if pos(p)? != map.pos {
                return Err(Error::runtime("out of reach"));
            }
            Ok(map.furniture.clone())
        });
        m.add_method_mut(
            "set_furn_at",
            |_, map, (p, f): (AnyUserData, AnyUserData)| {
                if map.pos != pos(p)? || map.placed.is_some() || map.furniture.0 != "f_null" {
                    return Err(Error::runtime("invalid furniture placement"));
                }
                map.placed = Some(f.borrow::<Furniture>()?.0.clone());
                Ok(())
            },
        );
    }
}
#[derive(Default)]
struct Revival {
    source: Option<Tripoint>,
    drop: Option<u32>,
    heal: bool,
}
impl UserData for Revival {
    fn add_methods<'lua, M: UserDataMethods<'lua, Self>>(m: &mut M) {
        m.add_method("is_avatar", |_, r, ()| Ok(r.source.is_some()));
        m.add_method("abs_pos", |_, r, ()| Ok(r.source));
        m.add_method_mut("drop_inv", |_, r, n: u32| {
            if r.drop.replace(n).is_some() {
                return Err(Error::runtime("duplicate item drop"));
            }
            Ok(())
        });
        m.add_method_mut("set_all_parts_hp_cur", |_, r, n: i32| {
            if n != 10 || r.heal {
                return Err(Error::runtime("invalid resurrection"));
            }
            r.heal = true;
            Ok(())
        });
    }
}
fn init(lua: &Lua, now: u64) -> mlua::Result<()> {
    // BN prints each formatted status row with a trailing line feed.
    // Forward individual lines through the original bounded logger.
    let debug: Table = lua.globals().raw_get("gdebug")?;
    lua.set_named_registry_value("crt.device_log", debug.raw_get::<_, Function>("log_info")?)?;
    lua.globals().raw_set(
        "print",
        lua.create_function(|lua, s: String| {
            let f: Function = lua.named_registry_value("crt.device_log")?;
            f.call::<_, ()>(s.trim_end_matches('\n'))
        })?,
    )?;
    let api: Table = lua.globals().raw_get("gapi")?;
    api.raw_set(
        "current_turn",
        lua.create_function(move |_, ()| Ok(Turn(now)))?,
    )?;
    api.raw_set(
        "bub_to_abs",
        lua.create_function(|_, p: AnyUserData| pos(p))?,
    )?;
    for (name, key) in [
        ("place_player_overmap_at", "crt.omt"),
        ("place_player_local_at", "crt.local"),
    ] {
        api.raw_set(
            name,
            lua.create_function(move |lua, p: AnyUserData| {
                if lua
                    .named_registry_value::<Option<AnyUserData>>(key)?
                    .is_some()
                {
                    return Err(Error::runtime("duplicate teleport"));
                }
                pos(p.clone())?;
                lua.set_named_registry_value(key, p)
            })?,
        )?;
    }
    let furn = lua.create_table()?;
    furn.raw_set(
        "new",
        lua.create_function(|_, id: String| Ok(Furniture(id)))?,
    )?;
    lua.globals().raw_set("FurnId", furn)?;
    let color = lua.create_table()?;
    color.raw_set("c_white", "white")?;
    lua.globals().raw_set("Color", color)?;
    let log: Table = lua.named_registry_value("crt.log")?;
    super::clear_list(&log)
}
fn requested(lua: &Lua, key: &str) -> Result<Option<Tripoint>> {
    let obj = checked(lua.named_registry_value::<Option<AnyUserData>>(key))?;
    checked(obj.map(pos).transpose())
}
fn hook(lua: &Lua, name: &str) -> Result<()> {
    checked(dispatch(lua, name, checked(lua.create_table())?))
}
fn start(p: &Program, net: &Directory, now: u64) -> Result<Lua> {
    let lua = p.start()?;
    checked(init(&lua, now))?;
    checked(net.project(&lua, &p.id))?;
    hook(&lua, "on_game_load")?;
    net.check_storage(&lua, &p.id)?;
    let log: Table = checked(lua.named_registry_value("crt.log"))?;
    checked(super::clear_list(&log))?;
    drop(log);
    Ok(lua)
}
pub(super) fn messages(lua: &Lua, id: &str) -> Result<Vec<String>> {
    let log: Table = checked(lua.named_registry_value("crt.log"))?;
    let mut out = vec![];
    for s in log.sequence_values::<String>() {
        let s = checked(s)?;
        if s.starts_with('[') {
            out.push(format!("{id}: {s}"));
        }
    }
    if let Some(text) = checked(lua.named_registry_value::<Option<String>>("crt.popup"))? {
        for line in text.lines().filter(|s| !s.trim().is_empty()).take(24) {
            out.push(format!("{id}: {line}"));
        }
    }
    Ok(out)
}
pub(super) fn passive(
    storage: &mut Storage,
    p: &Program,
    event: Event<'_>,
    log: &mut Vec<String>,
) -> Result<()> {
    let existing = storage
        .networks(&p.id)
        .context("missing Lua networks")?
        .clone();
    for (zone, mut net) in existing {
        let now = if let Event::Save(now) = event { now } else { 0 };
        let rates = storage.rates().unwrap_or_default();
        let mut view = Directory::local(&zone, &net)?;
        view.rates = rates;
        let lua = start(p, &view, now)?;
        match event {
            Event::Save(_) => {
                net.charge(now, rates)?;
                hook(&lua, "on_game_save")?;
                let mut saved = Directory::local(&zone, &net)?;
                saved.rates = rates;
                saved.check_storage(&lua, &p.id)?;
                storage.set_network(&p.id, &zone, net)?;
            }
            Event::Load(_) => {}
            Event::NpcKilled => {
                let params = checked(lua.create_table())?;
                checked(params.raw_set("char", Revival::default()))?;
                checked(dispatch(&lua, "on_character_death", params))?;
                view.check_storage(&lua, &p.id)?;
            }
            _ => anyhow::bail!("unsupported device event"),
        }
        log.extend(messages(&lua, &p.id)?);
    }
    Ok(())
}

pub(crate) struct DeviceUse<'a> {
    pub world: &'a World<'a>,
    pub action: &'a str,
    pub choices: &'a [i32],
}
pub(crate) enum DeviceEffect {
    Menu(LuaMenu),
    Place(&'static str),
    Recover {
        point: Point,
        furniture: &'static str,
        item: &'static str,
    },
    Configure,
    Jump(String, Point),
    Switch {
        zone: String,
        base: Point,
        edits: Vec<(Point, String)>,
        kj: u32,
    },
    Status,
    Scan(u32),
    Cancel,
}
impl Session {
    pub(crate) fn device_action(&self, kind: &str) -> Option<&'static str> {
        let a = match kind {
            "resurrection_anchor_undeployed" => REVIVE,
            "teleporter_anchor_undeployed" => ANCHOR,
            "teleporter_station_undeployed" => STATION,
            "teleporter_controller" => REMOTE,
            "lua_ai_debug_remote" => super::drones::ACTIONS[0],
            "lua_ai_debug_selector" => super::drones::ACTIONS[1],
            "smart_house_remote" => super::remote::ACTION,
            "eink_tablet_pc" => super::ebook::ACTION,
            "system_interface" => super::rpg::ACTION,
            _ => return None,
        };
        self.programs
            .iter()
            .any(|p| p.iuse.contains(a))
            .then_some(a)
    }
    pub(crate) fn has_devices(&self) -> bool {
        self.programs
            .iter()
            .any(|p| p.device_mod() || p.house_remote() || p.ebook() || p.drone_mod() || p.rpg())
    }
    pub(crate) fn link_devices(
        &mut self,
        valley: Option<&crate::overmap::Overmap>,
        scenario: Option<Point>,
    ) {
        self.linked_devices = Some(Origins::new(valley, scenario));
    }
    pub(crate) fn check_devices(&self, world: &World) -> Result<()> {
        let now = world.elapsed_moves() / 100;
        let valid = |zone: &str, z: i8, p: Point, id: &str| {
            world
                .zone_map(zone)
                .filter(|m| m.elevation() == z)
                .and_then(|m| m.at(p))
                .and_then(|c| c.furniture)
                .is_some_and(|f| f.id == id)
        };
        for id in [RESURRECT, TELEPORT] {
            if let Some(zones) = self.storage.networks(id) {
                if let Some(origins) = self.linked_devices {
                    Directory::linked(zones, Projection { world, origins })?;
                }
                for (zone, net) in zones {
                    let anchor = if id == RESURRECT {
                        "resurrection_anchor_deployed"
                    } else {
                        "teleporter_anchor_deployed"
                    };
                    ensure!(
                        net.anchors.iter().all(|&p| valid(zone, net.z, p, anchor))
                            && net
                                .stations
                                .iter()
                                .all(|s| s.balanced(now, self.linked_devices.is_some())
                                    && valid(zone, net.z, s.pos, "teleporter_station_deployed")),
                        "missing or invalid deployed device"
                    );
                }
            }
        }
        Ok(())
    }
    pub(crate) fn use_device(&mut self, input: DeviceUse<'_>) -> Result<DeviceEffect> {
        let DeviceUse {
            world,
            action,
            choices,
        } = input;
        let zone = world.active_zone();
        let z = world.map().elevation();
        let source = world.player();
        let now = world.elapsed_moves() / 100;
        let furniture = world
            .map()
            .at(source)
            .context("missing device square")?
            .furniture
            .map_or("f_null", |f| f.id.as_str());
        let id = device_mod(action).context("unsupported device")?;
        let p = self
            .programs
            .iter()
            .find(|p| p.id == id && p.iuse.contains(action))
            .context("missing device callback")?;
        let mut net = self
            .storage
            .networks(id)
            .context("missing Lua network")?
            .get(zone)
            .cloned()
            .unwrap_or(Network {
                z,
                ..Default::default()
            });
        ensure!(
            net.z == z
                && choices.len() <= 3
                && choices.iter().all(|&n| n > 0)
                && (action == REMOTE || choices.is_empty()),
            "invalid device choices"
        );
        let coords = self
            .linked_devices
            .filter(|_| action == REMOTE)
            .map(|origins| Projection { world, origins });
        let global = coords.is_some();
        let mut view = if let Some(projection) = coords {
            Directory::linked(
                self.storage
                    .networks(id)
                    .context("missing device network")?,
                projection,
            )?
        } else {
            Directory::local(zone, &net)?
        };
        let rates = self.storage.rates().unwrap_or_default();
        view.rates = rates;
        let controls = global && self.storage.rates().is_some();
        let here = match coords {
            Some(projection) => projection.locate(zone, source)?,
            None => Tripoint::new(source, z),
        };
        let target = match choices {
            [4, which @ (1 | 2)] if controls => view.target(zone, here, *which == 1),
            _ => None,
        };
        let lua = start(p, &view, now)?;
        let grid = if global && choices.first() == Some(&2) {
            Some(super::remote::Grid::connect(
                &lua,
                here,
                world
                    .grid()
                    .map_or(0, |g| g.available_kj())
                    .min(u64::from(rates.price()) * directory::MAX_ENTRIES as u64),
            )?)
        } else {
            None
        };
        let map = checked(lua.create_userdata(Local {
            pos: here,
            furniture: Furniture(furniture.to_string()),
            placed: None,
        }))?;
        checked(lua.set_named_registry_value("crt.map", map.clone()))?;
        let api: Table = checked(lua.globals().raw_get("gapi"))?;
        checked(api.raw_set(
            "get_map",
            checked(
                lua.create_function(|lua, ()| lua.named_registry_value::<AnyUserData>("crt.map")),
            )?,
        ))?;
        checked(item_use::install_menu(&lua, choices))?;
        if let Some(target) = target {
            checked(controls::install(&lua, target))?;
        }
        if controls && choices.first() == Some(&5) {
            let locale: Table = checked(lua.globals().raw_get("locale"))?;
            checked(locale.raw_set(
                "gettext",
                checked(lua.create_function(|_, s: String| super::skills::text(s)))?,
            ))?;
        }
        let actions: Table = checked(lua.named_registry_value("crt.iuse"))?;
        let callback: Function = checked(actions.raw_get(action))?;
        let params = checked(lua.create_table())?;
        checked(params.raw_set("pos", here))?;
        // The supplied remove action falls off the end on an empty list.
        let answer: Option<i32> = checked(callback.call(params))?;
        let answer = match answer {
            None if controls && matches!(choices, [4, 1 | 2]) && target.is_none() => 0,
            Some(n) => n,
            None => anyhow::bail!("missing Lua device response"),
        };
        let asked: Table = checked(lua.named_registry_value("crt.asked"))?;
        let placed = checked(map.borrow::<Local>())?.placed.clone();
        let dest = requested(&lua, "crt.omt")?;
        let spent = if let Some(handle) = grid {
            checked(handle.borrow::<super::remote::Grid>())?.spent
        } else {
            0
        };
        ensure!(
            spent == 0
                || (matches!(choices, [2, _, _])
                    && answer == 1
                    && dest.is_none()
                    && asked.raw_len() == 3),
            "grid draw outside a confirmed charge"
        );
        ensure!(
            requested(&lua, "crt.local")?.is_none() && matches!(answer, 0 | 1),
            "invalid Lua item response"
        );
        if controls && choices.first() == Some(&5) {
            ensure!(
                answer == 0 && placed.is_none() && dest.is_none() && asked.raw_len() == 1,
                "invalid controller manual"
            );
            return controls::readme(&lua, choices);
        }
        if asked.raw_len() > choices.len() {
            ensure!(
                action == REMOTE
                    && asked.raw_len() == choices.len() + 1
                    && placed.is_none()
                    && dest.is_none()
                    && answer == 0,
                "invalid device menu"
            );
            let last: AnyUserData = checked(asked.raw_get(asked.raw_len()))?;
            let mut menu = checked(last.borrow::<item_use::List>())?.0.clone();
            menu.id = id.to_owned();
            return Ok(DeviceEffect::Menu(menu));
        }
        ensure!(
            asked.raw_len() == choices.len(),
            "invalid Lua device answer"
        );
        let effect = if answer == 0 {
            ensure!(
                placed.is_none() && dest.is_none(),
                "device changed on cancellation"
            );
            match choices {
                [6, variable, setting] if controls => {
                    view.charge(now)?;
                    view.rates.change(*variable, *setting)?;
                    self.storage.set_rates(view.rates)?;
                    DeviceEffect::Configure
                }
                [4, 1 | 2] if controls && target.is_some() => {
                    view.charge(now)?;
                    let effect = target
                        .context("missing device")?
                        .finish(&lua, &mut view, &mut net)?;
                    if net.anchors.is_empty() && net.stations.is_empty() {
                        self.storage.remove_network(zone)?;
                    } else {
                        self.storage.set_network(id, zone, net.clone())?;
                    }
                    effect
                }
                _ => DeviceEffect::Cancel,
            }
        } else if action == REMOTE {
            ensure!(placed.is_none(), "controller cannot place furniture");
            view.charge(now)?;
            match choices {
                [1, target, station] => {
                    let site = view
                        .anchors
                        .get((*target - 1) as usize)
                        .context("missing anchor")?;
                    let anchor = site.absolute.omt();
                    ensure!(dest == Some(anchor), "unexpected Lua teleport destination");
                    let distance = here.omt().distance(anchor);
                    let s = view
                        .stations
                        .iter_mut()
                        .filter(|s| s.state.charge > f64::from(distance))
                        .nth((*station - 1) as usize)
                        .context("no charged station")?;
                    s.state.charge -= f64::from(distance);
                    if global {
                        s.state.spent = s
                            .state
                            .spent
                            .checked_add(u64::from(distance))
                            .context("station distance overflow")?;
                    }
                    DeviceEffect::Jump(site.zone.clone(), site.point)
                }
                [2, selected, units] if global && dest.is_none() => {
                    let units = u32::try_from(*units)?;
                    ensure!(
                        units <= directory::MAX_ENTRIES as u32 && spent == units * rates.price(),
                        "incorrect station grid draw"
                    );
                    let station = view
                        .stations
                        .iter_mut()
                        .filter(|s| {
                            s.location.zone == zone && s.location.absolute.omt() == here.omt()
                        })
                        .nth((*selected - 1) as usize)
                        .context("no station on this tile")?;
                    station.state.charge += f64::from(units);
                    station.state.supplied = station
                        .state
                        .supplied
                        .checked_add(u64::from(units))
                        .context("station energy overflow")?;
                    DeviceEffect::Switch {
                        zone: zone.to_owned(),
                        base: source,
                        edits: vec![],
                        kj: spent,
                    }
                }
                [3] if dest.is_none() => DeviceEffect::Status,
                _ => anyhow::bail!("unsupported teleporter option"),
            }
        } else {
            let f = match action {
                REVIVE => "resurrection_anchor_deployed",
                ANCHOR => "teleporter_anchor_deployed",
                STATION => "teleporter_station_deployed",
                _ => anyhow::bail!("unsupported deployable"),
            };
            ensure!(
                furniture == "f_null" && placed.as_deref() == Some(f) && dest.is_none(),
                "illegal Lua device placement"
            );
            if action == STATION {
                net.stations.push(Station {
                    pos: source,
                    placed: now,
                    updated: now,
                    charge: 0.,
                    intervals: vec![],
                    supplied: 0,
                    spent: 0,
                });
            } else {
                net.anchors.push(source);
            }
            DeviceEffect::Place(f)
        };
        if !matches!(effect, DeviceEffect::Cancel) {
            hook(&lua, "on_game_save")?;
            if action == REMOTE {
                view.check_storage(&lua, id)?;
                view.write_back(&mut self.storage, id)?;
            } else {
                net.charge(now, rates)?;
                let mut saved = Directory::local(zone, &net)?;
                saved.rates = rates;
                saved.check_storage(&lua, id)?;
                self.storage.set_network(id, zone, net)?;
            }
        }
        for line in messages(&lua, id)? {
            self.message(line);
        }
        Ok(effect)
    }
    pub(crate) fn respawn(&mut self, world: &World) -> Result<Option<(String, Point, u32)>> {
        let zone = world.active_zone();
        let source = world.player();
        let z = world.map().elevation();
        let now = world.elapsed_moves() / 100;
        let coords = self
            .linked_devices
            .map(|origins| Projection { world, origins });
        let Some(zones) = self.storage.networks(RESURRECT) else {
            return Ok(None);
        };
        let net = if let Some(projection) = coords {
            Directory::linked(zones, projection)?
        } else if let Some(local) = zones.get(zone) {
            Directory::local(zone, local)?
        } else {
            return Ok(None);
        };
        if net.anchors.is_empty() {
            return Ok(None);
        }
        let p = self
            .programs
            .iter()
            .find(|p| p.id == RESURRECT)
            .context("missing resurrection handler")?;
        let lua = start(p, &net, now)?;
        let origin = match coords {
            Some(projection) => projection.locate(zone, source)?,
            None => Tripoint::new(source, z),
        };
        let map = checked(lua.create_userdata(Local {
            pos: origin,
            furniture: Furniture("f_null".into()),
            placed: None,
        }))?;
        checked(lua.set_named_registry_value("crt.map", map.clone()))?;
        let api: Table = checked(lua.globals().raw_get("gapi"))?;
        checked(api.raw_set(
            "get_map",
            checked(
                lua.create_function(|lua, ()| lua.named_registry_value::<AnyUserData>("crt.map")),
            )?,
        ))?;
        let who = checked(lua.create_userdata(Revival {
            source: Some(origin),
            ..Default::default()
        }))?;
        let params = checked(lua.create_table())?;
        checked(params.raw_set("char", who.clone()))?;
        checked(dispatch(&lua, "on_character_death", params))?;
        let picked = requested(&lua, "crt.local")?.context("missing resurrection destination")?;
        let dest = net
            .anchors
            .iter()
            .find(|p| p.absolute == picked)
            .context("unknown resurrection anchor")?;
        let dist = origin.distance(picked);
        let actor = checked(who.borrow::<Revival>())?;
        ensure!(
            net.positions(RESURRECT).all(|p| origin.distance(p) >= dist)
                && requested(&lua, "crt.omt")? == Some(picked.omt())
                && actor.heal
                && actor.drop == Some(dist.div_ceil(50))
                && checked(map.borrow::<Local>())?.placed.is_none(),
            "invalid resurrection request"
        );
        net.check_storage(&lua, RESURRECT)?;
        for line in messages(&lua, RESURRECT)? {
            self.message(line);
        }
        Ok(Some((dest.zone.clone(), dest.point, dist.div_ceil(50))))
    }
}
