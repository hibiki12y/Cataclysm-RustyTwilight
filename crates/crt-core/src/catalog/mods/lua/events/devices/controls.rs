//! The mod stores global ratios separately from its lists. Keep those
//! values bounded and account for past earnings at the rate actually used.
use super::{
    checked, pos, DeviceEffect, Directory, Furniture, LuaMenu, Session, Station, Tripoint, TELEPORT,
};
use anyhow::{ensure, Context, Result};
use mlua::{AnyUserData, Error, Lua, Table, UserData, UserDataMethods};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::catalog::mods::lua::events) struct Rates {
    hourly: i8,
    grid: i8,
}

impl Rates {
    pub(in crate::catalog::mods::lua::events) fn validate(self) -> Result<()> {
        // BN uses powers of two. Do not silently round a fractional kJ
        // debit, or exceed Grid's signed i32 for a full 128-unit order.
        ensure!(
            (-20..=20).contains(&self.hourly) && (-3..=14).contains(&self.grid),
            "station rate out of range"
        );
        Ok(())
    }
    pub(super) fn hourly(self) -> f64 {
        2_f64.powi(i32::from(self.hourly))
    }
    pub(super) fn price(self) -> u32 {
        (1000. * 2_f64.powi(i32::from(self.grid))) as u32
    }
    pub(super) fn change(&mut self, variable: i32, action: i32) -> Result<()> {
        let value = match variable {
            1 => &mut self.hourly,
            2 => &mut self.grid,
            _ => anyhow::bail!("unknown teleporter setting"),
        };
        *value = match action {
            1 => 0,
            2 => *value - 1,
            3 => *value + 1,
            _ => anyhow::bail!("unknown ratio change"),
        };
        self.validate()
    }
}

impl Session {
    pub(crate) fn enable_teleporter_controls(&mut self) -> Result<()> {
        ensure!(
            self.linked_devices.is_some()
                && self.storage.rates().is_none()
                && self.device_action("teleporter_controller") == Some(super::REMOTE),
            "teleporter controls require approved linked devices"
        );
        self.storage.set_rates(Rates::default())
    }
}

/// Only intervals charged at non-default rates need extra save data.
/// BN settles accumulated time once more than 60 seconds have passed.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Interval {
    start: u64,
    end: u64,
    exponent: i8,
}
impl Station {
    pub(super) fn record(&mut self, rates: Rates, now: u64) {
        if rates.hourly == 0 {
            return;
        }
        if let Some(last) = self.intervals.last_mut() {
            if last.end == self.updated && last.exponent == rates.hourly {
                last.end = now;
                return;
            }
        }
        self.intervals.push(Interval {
            start: self.updated,
            end: now,
            exponent: rates.hourly,
        });
    }
    pub(super) fn passive(&self) -> Option<f64> {
        let mut last = self.placed;
        let mut amount = 0.;
        for part in &self.intervals {
            if !(last <= part.start
                && part.start < part.end
                && part.end <= self.updated
                && part.end - part.start > 60
                && part.exponent != 0
                && (-20..=20).contains(&part.exponent))
            {
                return None;
            }
            amount += (part.start - last) as f64
                + (part.end - part.start) as f64 * 2_f64.powi(i32::from(part.exponent));
            last = part.end;
        }
        Some((amount + self.updated.checked_sub(last)? as f64) / 3600.)
    }
}

pub(super) fn readme(lua: &Lua, choices: &[i32]) -> Result<DeviceEffect> {
    let popup = checked(lua.named_registry_value::<String>("crt.popup"))?;
    use unicode_width::UnicodeWidthStr;
    let (heading, body) = popup
        .split_once('\n')
        .context("missing controller manual")?;
    let title = checked(super::super::skills::line(heading.into()))?;
    let mut manual = LuaMenu {
        title,
        id: TELEPORT.to_owned(),
        ..Default::default()
    };
    // Leave room for the selection marker and two-digit row number on
    // the smallest terminal. Preserve paragraph boundaries from the mod.
    let mut rows = vec![];
    for paragraph in body.trim().split("\n\n") {
        let mut row = String::new();
        for word in paragraph.split_whitespace() {
            ensure!(word.width() <= 45, "invalid controller manual word");
            if row.width() + word.width() + 1 > 45 && !row.is_empty() {
                rows.push(std::mem::take(&mut row));
            }
            if !row.is_empty() {
                row.push(' ');
            }
            row.push_str(word);
        }
        if !row.is_empty() {
            rows.push(row);
        }
    }
    ensure!(rows.len() <= 24, "controller manual too long");
    for (i, row) in rows.into_iter().enumerate() {
        manual.options.insert(i as i32 + 1, (row, String::new()));
    }
    ensure!(!manual.options.is_empty(), "empty controller manual");
    match choices {
        [5] => Ok(DeviceEffect::Menu(manual)),
        [5, row] if manual.options.contains_key(row) => Ok(DeviceEffect::Cancel),
        _ => anyhow::bail!("invalid manual selection"),
    }
}

#[derive(Clone, Copy)]
pub(super) struct Target {
    index: usize,
    station: bool,
    absolute: Tripoint,
}
impl Target {
    fn furniture(self) -> &'static str {
        if self.station {
            "teleporter_station_deployed"
        } else {
            "teleporter_anchor_deployed"
        }
    }
    fn item(self) -> &'static str {
        if self.station {
            "teleporter_station_undeployed"
        } else {
            "teleporter_anchor_undeployed"
        }
    }
    pub(super) fn finish(
        self,
        lua: &Lua,
        view: &mut Directory,
        net: &mut super::Network,
    ) -> Result<DeviceEffect> {
        let map: AnyUserData = checked(lua.named_registry_value("crt.map"))?;
        ensure!(
            checked(map.borrow::<Scan>())?.created,
            "incomplete disassembly"
        );
        let selected = if self.station {
            view.stations.remove(self.index).location
        } else {
            view.anchors.remove(self.index)
        };
        let p = selected.point;
        if self.station {
            net.stations.retain(|s| s.pos != p);
        } else {
            net.anchors.retain(|a| *a != p);
        }
        // The Lua save hook rewrites live indexes but does not delete
        // strings left over from a formerly longer list.
        let storage: Table = checked(lua.named_registry_value("crt.storage"))?;
        for key in [
            "station_pos",
            "station_charge",
            "station_placement_time",
            "anchor_omt",
        ] {
            checked(super::super::clear_table(&checked(
                storage.raw_get::<_, Table>(key),
            )?))?;
        }
        Ok(DeviceEffect::Recover {
            point: p,
            furniture: self.furniture(),
            item: self.item(),
        })
    }
}

impl Directory {
    /// BN removes the first listed entry for this OMT but scans the map
    /// in x,y order. Put the physical scan winner first just for this call
    /// so a second station on the tile keeps its own charge.
    pub(super) fn target(&mut self, zone: &str, here: Tripoint, station: bool) -> Option<Target> {
        let entries = if station {
            self.stations
                .iter()
                .map(|p| &p.location)
                .collect::<Vec<_>>()
        } else {
            self.anchors.iter().collect()
        };
        let first = entries
            .iter()
            .position(|p| p.absolute.omt() == here.omt())?;
        let (winner, location) = entries
            .iter()
            .enumerate()
            .filter(|(_, p)| p.zone == zone && p.absolute.omt() == here.omt())
            .min_by_key(|(_, p)| (p.absolute.0, p.absolute.1))?;
        let absolute = location.absolute;
        if station {
            self.stations.swap(first, winner);
        } else {
            self.anchors.swap(first, winner);
        }
        Some(Target {
            index: first,
            station,
            absolute,
        })
    }
}

struct Scan {
    target: Target,
    removed: bool,
    created: bool,
}
struct ItemId(String);
impl UserData for ItemId {}
impl UserData for Scan {
    fn add_methods<'lua, M: UserDataMethods<'lua, Self>>(m: &mut M) {
        m.add_method("abs_to_bub", |_, _, p: AnyUserData| pos(p));
        m.add_method("get_furn_at", |_, s, p: AnyUserData| {
            let p = pos(p)?;
            if p.omt() != s.target.absolute.omt() {
                return Err(Error::runtime("scan outside tile"));
            }
            Ok(Furniture(
                if p == s.target.absolute && !s.removed {
                    s.target.furniture()
                } else {
                    "f_null"
                }
                .into(),
            ))
        });
        m.add_method_mut("set_furn_at", |_, s, (p, f): (AnyUserData, AnyUserData)| {
            if s.removed || pos(p)? != s.target.absolute || f.borrow::<Furniture>()?.0 != "f_null" {
                return Err(Error::runtime("unexpected furniture removal"));
            }
            s.removed = true;
            Ok(())
        });
        m.add_method_mut(
            "create_item_at",
            |_, s, (p, item, count): (AnyUserData, AnyUserData, mlua::Value)| {
                if !s.removed
                    || s.created
                    || pos(p)? != s.target.absolute
                    || item.borrow::<ItemId>()?.0 != s.target.item()
                    || !matches!(count, mlua::Value::Integer(1))
                {
                    return Err(Error::runtime("unexpected recovery item"));
                }
                s.created = true;
                Ok(())
            },
        );
    }
}
pub(super) fn install(lua: &Lua, target: Target) -> mlua::Result<()> {
    lua.set_named_registry_value(
        "crt.map",
        Scan {
            target,
            removed: false,
            created: false,
        },
    )?;
    let globals = lua.globals();
    let constants = lua.create_table()?;
    constants.raw_set("OMT_MS_SIZE", 24)?;
    globals.raw_set("const", constants)?;
    let offset = lua.create_table()?;
    offset.raw_set(
        "new",
        lua.create_function(|_, (x, y): (i32, i32)| {
            if !(0..24).contains(&x) || !(0..24).contains(&y) {
                return Err(Error::runtime("invalid device offset"));
            }
            Ok(Tripoint(x, y, 0))
        })?,
    )?;
    globals.raw_set("PointOmtMs", offset)?;
    let item = lua.create_table()?;
    item.raw_set("new", lua.create_function(|_, id: String| Ok(ItemId(id)))?)?;
    globals.raw_set("ItypeId", item)
}
