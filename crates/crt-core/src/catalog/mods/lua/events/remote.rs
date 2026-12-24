//! Smart remotes are bound once, by the original mapgen callback. A use
//! receives only the bound 24 x 24 terrain window and a grid power budget.
use super::{
    checked,
    devices::{messages, DeviceEffect, Projection},
    dispatch, item_use,
    storage::Tripoint,
    Program, Session,
};
use crate::{Point, World};
use anyhow::{ensure, Context, Result};
use mlua::{AnyUserData, Error, Function, Lua, Table, UserData, UserDataMethods, Value};
use std::collections::{BTreeMap, BTreeSet};

pub(super) const ACTION: &str = "SMART_HOUSE_REMOTE";
pub(super) const ID: &str = "smart_house_remote_mod";
const ITEM: &str = "smart_house_remote";
impl Program {
    pub(in crate::catalog::mods::lua) fn house_remote(&self) -> bool {
        self.iuse.contains(ACTION)
    }
}
#[derive(Clone)]
struct Name(String);
impl UserData for Name {
    fn add_methods<'lua, M: UserDataMethods<'lua, Self>>(m: &mut M) {
        m.add_method("str", |_, s, ()| Ok(s.0.clone()));
        for name in ["str_id", "int_id"] {
            m.add_method(name, |_, s, ()| Ok(s.clone()));
        }
    }
}
struct Remote(Option<Tripoint>);
impl UserData for Remote {
    fn add_methods<'lua, M: UserDataMethods<'lua, Self>>(m: &mut M) {
        m.add_method("get_type", |_, _, ()| Ok(Name(ITEM.into())));
        m.add_method(
            "get_var_tri",
            |_, r, (name, default): (String, AnyUserData)| {
                if name != "shr_base" {
                    return Err(Error::runtime("invalid smart remote key"));
                }
                Ok(r.0.unwrap_or(*default.borrow::<Tripoint>()?))
            },
        );
        m.add_method_mut("set_var_tri", |_, r, (name, p): (String, AnyUserData)| {
            if name != "shr_base" || r.0.is_some() {
                return Err(Error::runtime("duplicate remote binding"));
            }
            r.0 = Some(*p.borrow::<Tripoint>()?);
            Ok(())
        });
    }
}
#[derive(Clone)]
struct Stack(String);
impl UserData for Stack {
    fn add_methods<'lua, M: UserDataMethods<'lua, Self>>(m: &mut M) {
        m.add_method("as_item_stack", |_, s, ()| Ok(s.clone()));
        m.add_method("items", |lua, s, ()| {
            if let Some(items) = lua.named_registry_value::<Option<Table>>(&s.0)? {
                Ok(items)
            } else {
                lua.create_table()
            }
        });
    }
}
struct Mapgen;
impl UserData for Mapgen {
    fn add_methods<'lua, M: UserDataMethods<'lua, Self>>(m: &mut M) {
        m.add_method("get_map_size", |_, _, ()| Ok(24));
        m.add_method("get_items_at", |_, _, p: AnyUserData| {
            let p = p.borrow::<Tripoint>()?;
            if !(0..24).contains(&p.0) || !(0..24).contains(&p.1) {
                return Err(Error::runtime("outside OMT"));
            }
            Ok(Stack(format!("crt.at.{}.{}", p.0, p.1)))
        });
    }
}
fn point_types(lua: &Lua) -> mlua::Result<()> {
    let globals = lua.globals();
    for id in ["PointOmtMs", "PointRelMs", "TripointRelMs"] {
        let t = lua.create_table()?;
        t.raw_set(
            "new",
            lua.create_function(|_, (x, y, z): (i32, i32, Option<i32>)| {
                Ok(Tripoint(x, y, z.unwrap_or(0)))
            })?,
        )?;
        globals.raw_set(id, t)?;
    }
    let omt = lua.create_table()?;
    omt.raw_set(
        "new",
        lua.create_function(
            |_, (v, y, z): (Value, Option<i32>, Option<i32>)| match (v, y, z) {
                (Value::UserData(p), None, None) => Ok(*p.borrow::<Tripoint>()?),
                (Value::Integer(0), Some(0), Some(0)) => Ok(Tripoint(0, 0, 0)),
                _ => Err(Error::runtime("invalid OMT")),
            },
        )?,
    )?;
    globals.raw_set("TripointAbsOmt", omt)?;
    let c = lua.create_table()?;
    c.raw_set("OMT_MS_SIZE", 24)?;
    globals.raw_set("const", c)?;
    let color = lua.create_table()?;
    color.raw_set("i_green", "green")?;
    globals.raw_set("Color", color)?;
    let terrain = lua.create_table()?;
    terrain.raw_set("new", lua.create_function(|_, s: String| Ok(Name(s)))?)?;
    globals.raw_set("TerId", terrain)?;
    Ok(())
}

struct Window {
    tiles: BTreeMap<(i32, i32), String>,
    z: i32,
    changes: Vec<(Point, String)>,
    cost: u32,
}
impl UserData for Window {
    fn add_methods<'lua, M: UserDataMethods<'lua, Self>>(m: &mut M) {
        m.add_method("abs_to_bub", |_, _, p: AnyUserData| {
            Ok(*p.borrow::<Tripoint>()?)
        });
        m.add_method("get_ter_at", |_, w, p: AnyUserData| {
            let p = p.borrow::<Tripoint>()?;
            if p.2 != w.z {
                return Err(Error::runtime("wrong floor"));
            }
            Ok(Name(
                w.tiles
                    .get(&(p.0, p.1))
                    .cloned()
                    .unwrap_or_else(|| "t_null".into()),
            ))
        });
        m.add_method_mut(
            "set_ter_at",
            |_, w, (p, name): (AnyUserData, AnyUserData)| {
                let p = p.borrow::<Tripoint>()?;
                let new = &name.borrow::<Name>()?.0;
                let old = w
                    .tiles
                    .remove(&(p.0, p.1))
                    .ok_or_else(|| Error::runtime("unknown or repeated terrain change"))?;
                if p.2 != w.z {
                    return Err(Error::runtime("wrong floor"));
                }
                w.cost += match (old.as_str(), new.as_str()) {
                    ("t_curtains", "t_window_domestic") | ("t_window_domestic", "t_curtains") => 5,
                    ("t_door_metal_locked", "t_door_metal_locked_o")
                    | ("t_door_metal_locked_o", "t_door_metal_locked") => 20,
                    _ => return Err(Error::runtime("unauthorized remote terrain")),
                };
                w.changes.push((
                    Point {
                        x: p.0 as u16,
                        y: p.1 as u16,
                    },
                    new.clone(),
                ));
                Ok(())
            },
        );
    }
}
pub(super) struct Grid {
    center: Tripoint,
    stored: u64,
    pub(super) spent: u32,
}
impl Grid {
    /// Only a virtual grid is visible to the callback. The caller checks
    /// its debit and commits the actual circuit together with the device.
    pub(super) fn connect(lua: &Lua, center: Tripoint, stored: u64) -> Result<AnyUserData<'_>> {
        let grid = checked(lua.create_userdata(Grid {
            center,
            stored,
            spent: 0,
        }))?;
        checked(lua.set_named_registry_value("crt.grid", grid.clone()))?;
        let api: Table = checked(lua.globals().raw_get("gapi"))?;
        checked(api.raw_set(
            "get_distribution_grid_tracker",
            checked(
                lua.create_function(|lua, ()| lua.named_registry_value::<AnyUserData>("crt.grid")),
            )?,
        ))?;
        Ok(grid)
    }
}
impl UserData for Grid {
    fn add_methods<'lua, M: UserDataMethods<'lua, Self>>(m: &mut M) {
        m.add_method("grid_at", |lua, g, p: AnyUserData| {
            if *p.borrow::<Tripoint>()? != g.center {
                return Err(Error::runtime("grid out of range"));
            }
            lua.named_registry_value::<AnyUserData>("crt.grid")
        });
        m.add_method("get_resource", |_, g, _: bool| {
            Ok(g.stored - u64::from(g.spent))
        });
        m.add_method_mut("mod_resource", |_, g, (delta, all): (i32, bool)| {
            if !all || delta >= 0 || g.spent != 0 || u64::from(delta.unsigned_abs()) > g.stored {
                return Err(Error::runtime("invalid smart remote grid charge"));
            }
            g.spent = delta.unsigned_abs();
            Ok(())
        });
    }
}
fn install(lua: &Lua) -> mlua::Result<()> {
    point_types(lua)?;
    let api: Table = lua.globals().raw_get("gapi")?;
    api.raw_set(
        "bub_to_abs",
        lua.create_function(|_, p: AnyUserData| Ok(*p.borrow::<Tripoint>()?))?,
    )?;
    api.raw_set(
        "get_map",
        lua.create_function(|lua, ()| lua.named_registry_value::<AnyUserData>("crt.window"))?,
    )?;
    // The mod takes next(act_tiles) as its first endpoint. Lua string hash
    // iteration varies between fresh VMs. Order only this coordinate lookup
    // so the displayed index and the eventual confirmation always agree.
    let globals = lua.globals();
    lua.set_named_registry_value("crt.next", globals.raw_get::<_, Function>("next")?)?;
    globals.raw_set(
        "next",
        lua.create_function(|lua, (t, after): (Table, Value)| {
            let next: Function = lua.named_registry_value("crt.next")?;
            let pair: (Value, Value) = next.call((t.clone(), after.clone()))?;
            if after.is_nil()
                && matches!(&pair.0,Value::String(s) if s.as_bytes().first()==Some(&b'('))
            {
                let mut keys = BTreeSet::new();
                for pair in t.clone().pairs::<String, Value>() {
                    let (key, _) = pair?;
                    if key.len() > 64 || keys.len() >= 576 {
                        return Err(Error::runtime("too many endpoints"));
                    }
                    keys.insert(key);
                }
                let first = keys
                    .first()
                    .ok_or_else(|| Error::runtime("missing endpoint"))?;
                return Ok((
                    Value::String(lua.create_string(first)?),
                    t.raw_get(first.as_str())?,
                ));
            }
            Ok(pair)
        })?,
    )
}

impl Session {
    pub(crate) fn bind_remotes(&mut self, zone: &str, world: &World, offset: u64) -> Result<()> {
        let Some(p) = self.programs.iter().find(|p| p.house_remote()) else {
            return Ok(());
        };
        let mut groups = BTreeMap::<_, Vec<_>>::new();
        for it in world
            .instances()
            .filter(|it| world.item_id(it.kind) == ITEM)
        {
            let pt = it.position.unwrap_or_else(|| world.player());
            let base = Tripoint::new(pt, world.map().elevation()).omt();
            groups
                .entry((base.0, base.1))
                .or_default()
                .push((it.id.checked_add(offset).context("remote id overflow")?, pt));
        }
        for ((x, y), group) in groups {
            let lua = p.start()?;
            checked(point_types(&lua))?;
            let base = Tripoint(x, y, i32::from(world.map().elevation()));
            let params = checked(lua.create_table())?;
            checked(params.raw_set("map", Mapgen))?;
            checked(params.raw_set("omt", base))?;
            let mut list = vec![];
            for (id, pt) in group {
                let key = format!("crt.at.{}.{}", pt.x % 24, pt.y % 24);
                let entries = checked(lua.named_registry_value::<Option<Table>>(&key))?
                    .unwrap_or(checked(lua.create_table())?);
                let remote = checked(lua.create_userdata(Remote(None)))?;
                checked(entries.raw_push(remote.clone()))?;
                checked(lua.set_named_registry_value(&key, entries))?;
                list.push((id, remote));
            }
            checked(dispatch(&lua, "on_mapgen_postprocess", params))?;
            for (id, remote) in list {
                ensure!(
                    checked(remote.borrow::<Remote>())?.0 == Some(base),
                    "smart remote mapgen mismatch"
                );
                self.storage.bind_remote(id, zone, base)?;
            }
        }
        Ok(())
    }
    pub(crate) fn validate_remotes(&self, world: &World, last: u64) -> Result<()> {
        for (id, (zone, b)) in self.storage.remotes()? {
            let map = world.zone_map(&zone).context("unknown remote zone")?;
            ensure!(
                id <= last
                    && world
                        .instance(id)
                        .map_or(true, |it| world.item_id(it.kind) == ITEM)
                    && b.2 == i32::from(map.elevation())
                    && (0..=i32::from((map.width() - 1) / 24)).contains(&b.0)
                    && (0..=i32::from((map.height() - 1) / 24)).contains(&b.1),
                "invalid smart remote binding"
            );
        }
        Ok(())
    }
    pub(crate) fn smart_remote(
        &mut self,
        w: &World,
        id: u64,
        choices: &[i32],
    ) -> Result<DeviceEffect> {
        let p = self
            .programs
            .iter()
            .find(|p| p.house_remote())
            .context("smart remotes disabled")?;
        ensure!(
            choices.len() <= 1 && choices.iter().all(|&n| n > 0),
            "invalid endpoint selection"
        );
        let (zone, base) = self
            .storage
            .remotes()?
            .remove(&id)
            .context("unbound smart remote")?;
        let map = w.zone_map(&zone).context("unknown remote map")?;
        let center = Tripoint(base.0 * 24 + 12, base.1 * 24 + 12, base.2);
        // Lua scans the bound OMT using its own local coordinates. Express
        // the user's absolute position in the same frame for its range test.
        let (origin, power_at) = if let Some(origins) = self.linked_devices {
            let coords = Projection { world: w, origins };
            let here = coords.locate(w.active_zone(), w.player())?;
            let zero = coords.locate(&zone, Point { x: 0, y: 0 })?;
            (
                Tripoint(
                    here.0.saturating_sub(zero.0),
                    here.1.saturating_sub(zero.1),
                    here.2,
                ),
                Point {
                    x: u16::try_from(center.0)?,
                    y: u16::try_from(center.1)?,
                },
            )
        } else {
            ensure!(zone == w.active_zone(), "remote is in another zone");
            (Tripoint::new(w.player(), w.map().elevation()), w.player())
        };
        let lua = p.start()?;
        checked(install(&lua))?;
        checked(item_use::install_menu(&lua, choices))?;
        let mut tiles = BTreeMap::new();
        for y in base.1 * 24..base.1 * 24 + 24 {
            for x in base.0 * 24..base.0 * 24 + 24 {
                if let (Ok(x), Ok(y)) = (u16::try_from(x), u16::try_from(y)) {
                    if let Some(cell) = map.at(Point { x, y }) {
                        tiles.insert((i32::from(x), i32::from(y)), cell.terrain.id.clone());
                    }
                }
            }
        }
        let window = checked(lua.create_userdata(Window {
            tiles,
            z: base.2,
            changes: vec![],
            cost: 0,
        }))?;
        let grid = Grid::connect(
            &lua,
            center,
            w.grid_in_zone(&zone, power_at)
                .map_or(0, |g| g.available_kj()),
        )?;
        checked(lua.set_named_registry_value("crt.window", window.clone()))?;
        let params = checked(lua.create_table())?;
        checked(params.raw_set("pos", origin))?;
        checked(params.raw_set("item", Remote(Some(base))))?;
        let actions: Table = checked(lua.named_registry_value("crt.iuse"))?;
        let callback: Function = checked(actions.raw_get(ACTION))?;
        let answer: i32 = checked(callback.call(params))?;
        let asked: Table = checked(lua.named_registry_value("crt.asked"))?;
        let win = checked(window.take::<Window>())?;
        let spent = checked(grid.borrow::<Grid>())?.spent;
        ensure!(
            asked.raw_len() <= 1 && asked.raw_len() >= choices.len() && win.cost == spent,
            "inconsistent remote result"
        );
        if asked.raw_len() > choices.len() {
            ensure!(answer == 0 && spent == 0, "changes during remote preview");
            let question: AnyUserData = checked(asked.raw_get(1))?;
            let mut menu = checked(question.borrow::<item_use::List>())?.0.clone();
            menu.id = ID.into();
            return Ok(DeviceEffect::Menu(menu));
        }
        let effect = match answer {
            0 if spent == 0 => DeviceEffect::Cancel,
            1 if spent > 0 && origin.distance(center) <= 24 && origin.2.abs_diff(center.2) <= 2 => {
                DeviceEffect::Switch {
                    zone,
                    base: power_at,
                    edits: win.changes,
                    kj: spent,
                }
            }
            _ => anyhow::bail!("invalid smart remote response"),
        };
        for msg in messages(&lua, ID)? {
            self.message(msg);
        }
        Ok(effect)
    }
}
