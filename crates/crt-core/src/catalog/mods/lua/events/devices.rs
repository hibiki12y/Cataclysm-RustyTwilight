//! Run the original deployable item actions on one visited map at a time.
//! Lua sees local coordinates and requests edits. Only the exact edits and
//! charge changes independently checked against the physical device commit.
use super::{
    checked, dispatch, item_use, storage::Tripoint, Event, LuaMenu, Program, Session, Storage,
};
use crate::Point;
use anyhow::{ensure, Context, Result};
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
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Network {
    z: i8,
    anchors: Vec<Point>,
    stations: Vec<Station>,
}
impl Network {
    pub(super) fn validate(&self, id: &str) -> Result<()> {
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
                    && s.charge <= (s.updated - s.placed) as f64 / 3600. + 1e-8,
                "invalid station charge"
            );
        }
        Ok(())
    }
    fn charge(&mut self, now: u64) -> Result<()> {
        for s in &mut self.stations {
            let elapsed = now
                .checked_sub(s.updated)
                .context("station time in the future")?;
            if elapsed > 60 {
                s.charge += elapsed as f64 / 3600.;
                s.updated = now;
            }
        }
        Ok(())
    }
    fn positions(&self, id: &str) -> impl Iterator<Item = Tripoint> + '_ {
        let full = id == RESURRECT;
        self.anchors.iter().map(move |&p| {
            let q = Tripoint::new(p, self.z);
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
            let pos: Table = storage.raw_get("station_pos")?;
            let time: Table = storage.raw_get("station_placement_time")?;
            let charge: Table = storage.raw_get("station_charge")?;
            for (i, s) in self.stations.iter().enumerate() {
                let n = (i + 1).to_string();
                pos.raw_set(n.as_str(), Tripoint::new(s.pos, self.z).omt())?;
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
                ensure!(n <= 8, "too many device values");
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
                checked(t.raw_get::<_, f64>("charge_multiplier"))? == 1.
                    && checked(t.raw_get::<_, f64>("power_charge_kj_multiplier"))? == 1000.,
                "unsupported station configuration"
            );
            let n = self.stations.len();
            let positions = group(&t, "station_pos", n)?;
            let time = group(&t, "station_placement_time", n)?;
            let charge = group(&t, "station_charge", n)?;
            for (i, s) in self.stations.iter().enumerate() {
                let key = (i + 1).to_string();
                point(&positions, &key, Tripoint::new(s.pos, self.z).omt())?;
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
    log.clear()
}
fn requested(lua: &Lua, key: &str) -> Result<Option<Tripoint>> {
    let obj = checked(lua.named_registry_value::<Option<AnyUserData>>(key))?;
    checked(obj.map(pos).transpose())
}
fn hook(lua: &Lua, name: &str) -> Result<()> {
    checked(dispatch(lua, name, checked(lua.create_table())?))
}
fn start(p: &Program, net: &Network, now: u64) -> Result<Lua> {
    let lua = p.start()?;
    checked(init(&lua, now))?;
    checked(net.project(&lua, &p.id))?;
    hook(&lua, "on_game_load")?;
    net.check_storage(&lua, &p.id)?;
    let log: Table = checked(lua.named_registry_value("crt.log"))?;
    checked(log.clear())?;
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
        let lua = start(p, &net, now)?;
        match event {
            Event::Save(_) => {
                net.charge(now)?;
                hook(&lua, "on_game_save")?;
                net.check_storage(&lua, &p.id)?;
                storage.set_network(&p.id, &zone, net)?;
            }
            Event::Load(_) => {}
            Event::NpcKilled => {
                let params = checked(lua.create_table())?;
                checked(params.raw_set("char", Revival::default()))?;
                checked(dispatch(&lua, "on_character_death", params))?;
                net.check_storage(&lua, &p.id)?;
            }
            _ => anyhow::bail!("unsupported device event"),
        }
        log.extend(messages(&lua, &p.id)?);
    }
    Ok(())
}

pub(crate) struct DeviceUse<'a> {
    pub zone: &'a str,
    pub z: i8,
    pub pos: Point,
    pub furniture: &'a str,
    pub now: u64,
    pub action: &'a str,
    pub choices: &'a [i32],
}
pub(crate) enum DeviceEffect {
    Menu(LuaMenu),
    Place(&'static str),
    Jump(Point),
    Switch(Vec<(Point, String)>, u32),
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
    pub(crate) fn check_devices(
        &self,
        now: u64,
        valid: impl Fn(&str, i8, Point, &str) -> bool,
    ) -> Result<()> {
        for id in [RESURRECT, TELEPORT] {
            if let Some(zones) = self.storage.networks(id) {
                for (zone, net) in zones {
                    let anchor = if id == RESURRECT {
                        "resurrection_anchor_deployed"
                    } else {
                        "teleporter_anchor_deployed"
                    };
                    ensure!(
                        net.anchors.iter().all(|&p| valid(zone, net.z, p, anchor))
                            && net.stations.iter().all(|s| s.updated <= now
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
            zone,
            z,
            pos: source,
            furniture,
            now,
            action,
            choices,
        } = input;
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
        let lua = start(p, &net, now)?;
        let here = Tripoint::new(source, z);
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
        let actions: Table = checked(lua.named_registry_value("crt.iuse"))?;
        let callback: Function = checked(actions.raw_get(action))?;
        let params = checked(lua.create_table())?;
        checked(params.raw_set("pos", here))?;
        let answer: i32 = checked(callback.call(params))?;
        let asked: Table = checked(lua.named_registry_value("crt.asked"))?;
        let placed = checked(map.borrow::<Local>())?.placed.clone();
        let dest = requested(&lua, "crt.omt")?;
        ensure!(
            requested(&lua, "crt.local")?.is_none() && matches!(answer, 0 | 1),
            "invalid Lua item response"
        );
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
            DeviceEffect::Cancel
        } else if action == REMOTE {
            ensure!(placed.is_none(), "controller cannot place furniture");
            net.charge(now)?;
            match choices {
                [1, target, station] => {
                    let point = *net
                        .anchors
                        .get((*target - 1) as usize)
                        .context("missing anchor")?;
                    let anchor = Tripoint::new(point, z).omt();
                    ensure!(dest == Some(anchor), "unexpected Lua teleport destination");
                    let distance = f64::from(here.omt().distance(anchor));
                    let s = net
                        .stations
                        .iter_mut()
                        .filter(|s| s.charge > distance)
                        .nth((*station - 1) as usize)
                        .context("no charged station")?;
                    s.charge -= distance;
                    DeviceEffect::Jump(point)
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
                });
            } else {
                net.anchors.push(source);
            }
            DeviceEffect::Place(f)
        };
        if !matches!(effect, DeviceEffect::Cancel) {
            net.charge(now)?;
            hook(&lua, "on_game_save")?;
            net.check_storage(&lua, id)?;
            if !net.stations.is_empty() || !net.anchors.is_empty() {
                self.storage.set_network(id, zone, net)?;
            }
        }
        for line in messages(&lua, id)? {
            self.message(line);
        }
        Ok(effect)
    }
    pub(crate) fn respawn(
        &mut self,
        zone: &str,
        source: Point,
        now: u64,
    ) -> Result<Option<(Point, u32)>> {
        let Some(net) = self
            .storage
            .networks(RESURRECT)
            .and_then(|zones| zones.get(zone))
        else {
            return Ok(None);
        };
        let p = self
            .programs
            .iter()
            .find(|p| p.id == RESURRECT)
            .context("missing resurrection handler")?;
        let lua = start(p, net, now)?;
        let origin = Tripoint::new(source, net.z);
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
            .copied()
            .find(|&p| Tripoint::new(p, net.z) == picked)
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
        Ok(Some((dest, dist.div_ceil(50))))
    }
}
