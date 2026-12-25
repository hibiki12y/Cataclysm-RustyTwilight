//! Read the variable-width field stream in submap::store and the
//! point / poly_serialized pairs used for active furniture.
use super::{offset, valid_id, Inventory, Point};
use crate::{
    catalog::{duration, ActiveSpecial, Device, SiteRules},
    map::conditions::{ActiveTile, Bank, Conditions, LoadedField, Target, TileState},
    world::gates,
    FieldKind,
};
use anyhow::{ensure, Context, Result};
use serde_json::Value;
use std::collections::{HashMap, HashSet};

/// One entry of BN's `active_furniture`, before the furniture is known.
pub(super) struct RawTile {
    position: Point,
    version: u8,
    kind: String,
    object: Value,
}

impl super::BnSave {
    pub fn has_fungicidal_gas(&self) -> bool {
        self.native_areas().any(|area| {
            area.conditions
                .as_ref()
                .is_some_and(|c| c.allows(FieldKind::FungicidalGas))
        })
    }

    /// An import from before rule wave 1 dropped most fields. It cannot
    /// contain them now.
    ///
    /// Records of active tiles need their rule, and they need the power
    /// network, without which they would never be brought up to date.
    pub(in crate::world::bn_save) fn has_known_fields(&self) -> bool {
        let conditions = self
            .native_areas()
            .filter_map(|area| area.conditions.as_ref())
            .collect::<Vec<_>>();
        let records = conditions.iter().any(|c| !c.devices.is_empty())
            || self
                .native_areas()
                .any(|area| area.fleet.iter().any(|v| v.has_grid_cables()));
        (!records || self.in_wave(gates::B_ACTIVE_TILES) && self.wiring.is_some())
            && (self.in_wave(1) || !conditions.iter().any(|c| c.has_wave_1_fields()))
    }
}

impl Conditions {
    pub(super) fn read_submap(
        &mut self,
        origin: Point,
        fields: &[Value],
        devices: &[Value],
        version: u8,
        tiles: &mut Vec<RawTile>,
        inv: &mut Inventory<'_>,
    ) -> Result<()> {
        ensure!(
            fields.len() % 3 == 0 && fields.len() <= 3 * 144,
            "invalid BN field table"
        );
        let mut seen = HashSet::new();
        for row in fields.chunks_exact(3) {
            let position = offset(
                origin,
                serde_json::from_value(row[0].clone())?,
                serde_json::from_value(row[1].clone())?,
            )?;
            ensure!(seen.insert(position), "duplicate BN field square");
            let list = row[2].as_array().context("invalid BN field list")?;
            ensure!(!list.is_empty(), "empty BN field list");
            let mut entries = list.iter().peekable();
            while let Some(id) = entries.next() {
                let kind = if let Some(name) = id.as_str() {
                    ensure!(valid_id(name), "invalid BN field id");
                    FieldKind::from_id(name)
                } else {
                    let code = serde_json::from_value::<u32>(id.clone())
                        .context("invalid legacy field id")?;
                    inv.data.climate.legacy.get(&code).copied()
                };
                let intensity = serde_json::from_value::<u8>(
                    entries
                        .next()
                        .context("missing BN field intensity")?
                        .clone(),
                )?;
                let age = serde_json::from_value(
                    entries.next().context("missing BN field age")?.clone(),
                )?;
                if entries.peek().is_some_and(|v| v.is_object()) {
                    let metadata = entries.next().expect("peeked object");
                    if let Some(value) = metadata.get("electricity_conducted") {
                        ensure!(value.is_boolean(), "invalid BN electricity flag");
                    }
                }
                // Only the own types of a mod are unknown here.
                let Some(kind) = kind else {
                    inv.warnings
                        .insert("Unsupported field types were omitted.".into());
                    continue;
                };
                let levels = inv.data.climate.fields[&kind].levels();
                ensure!(
                    (1..=levels).contains(&intensity),
                    "invalid BN field intensity"
                );
                self.fields.push(LoadedField {
                    position,
                    kind,
                    intensity,
                    age,
                });
            }
        }
        ensure!(
            devices.len() % 2 == 0 && devices.len() <= 2 * 144,
            "invalid BN active furniture table"
        );
        seen.clear();
        for row in devices.chunks_exact(2) {
            let [x, y] = serde_json::from_value::<[u16; 2]>(row[0].clone())?;
            let position = offset(origin, x, y)?;
            ensure!(seen.insert(position), "duplicate BN active furniture");
            let state = row[1].as_array().context("invalid BN active furniture")?;
            if matches!(state.as_slice(), [Value::Null]) {
                continue;
            }
            ensure!(
                state.len() == 2 && state[0].as_str().is_some_and(valid_id) && state[1].is_object(),
                "invalid BN active furniture entry"
            );
            let kind = state[0].as_str().expect("checked").to_owned();
            // BN keeps an unknown type as the inert tile "null".
            if kind != "null" {
                tiles.push(RawTile {
                    position,
                    version,
                    kind,
                    object: state[1].clone(),
                });
            }
        }
        Ok(())
    }
}

fn bank(position: Point, object: &Value) -> Result<Bank> {
    Ok(Bank {
        position,
        stored: serde_json::from_value(object["stored"].clone())
            .context("invalid BN stored charge")?,
        capacity: serde_json::from_value(object["max_stored"].clone())
            .context("invalid BN battery capacity")?,
    })
}

fn number(object: &Value, key: &str, default: i32) -> Result<i32> {
    match object.get(key) {
        None => Ok(default),
        Some(v) => v
            .as_i64()
            .and_then(|n| i32::try_from(n).ok())
            .with_context(|| format!("invalid BN active furniture {key}")),
    }
}

/// BN saves a duration as an integer of turns and also reads "5 s".
fn seconds(object: &Value, key: &str, default: u32) -> Result<u32> {
    match object.get(key) {
        None => Ok(default),
        Some(v) => Ok(v
            .as_i64()
            .or_else(|| v.is_string().then(|| duration(v)).flatten())
            .with_context(|| format!("invalid BN active furniture {key}"))?
            .clamp(0, i64::from(u32::MAX)) as u32),
    }
}

/// A missing id, "" and "f_null" all mean that the furniture goes.
fn transform(object: &Value) -> Option<String> {
    object["transform"]["id"]
        .as_str()
        .filter(|&id| !id.is_empty() && id != "f_null")
        .map(str::to_owned)
}

fn target(object: &Value) -> Result<Option<Target>> {
    if object["linked"] != true {
        return Ok(None);
    }
    Ok(Some(Target {
        dimension: object["target_dim_id"].as_str().unwrap_or("").to_owned(),
        position: serde_json::from_value(object["target_pos"].clone())
            .context("invalid BN link target")?,
    }))
}

fn saved_state(kind: &str, o: &Value) -> Result<Option<TileState>> {
    let flag = |key: &str| o[key] == true;
    let text = |key: &str| o[key].as_str().filter(|s| !s.is_empty()).map(str::to_owned);
    // A negative power of a source or a charger moves nothing.
    let power = || number(o, "power", 0).map(|n| n.max(0) as u32);
    Ok(Some(match kind {
        "solar" => TileState::Solar { power: power()? },
        "wind" => TileState::Wind { power: power()? },
        "charger" => TileState::Charger { power: power()? },
        "steady_consumer" => TileState::Steady {
            power: number(o, "power", 0)?,
            every: seconds(o, "consume_every", 1)?,
            next: transform(o),
        },
        "charge_watcher" => TileState::Watcher {
            min_power: number(o, "min_power", 0)?,
            next: transform(o),
        },
        "countdown" => TileState::Countdown {
            ticks: number(o, "ticks", -1)?,
            timer: seconds(o, "timer", 5)?,
            next: transform(o),
        },
        "vehicle_connector" => TileState::Connector {
            vehicles: match o.get("connected_vehicles") {
                None => vec![],
                Some(v) => {
                    serde_json::from_value(v.clone()).context("invalid BN grid connector")?
                }
            },
        },
        "grid_link" => TileState::GridLink {
            linked: flag("linked"),
            paused: flag("paused"),
            target: target(o)?,
        },
        "portal" => TileState::Portal {
            linked: flag("linked"),
            bionic_tap: flag("allow_bionic_tap"),
            one_way: flag("one_way"),
            load_radius: number(o, "load_radius", 0)?,
            item_flag: text("linkable_item_flag"),
            special: text("dynamic_special"),
            target: target(o)?,
        },
        _ => return Ok(None),
    }))
}

/// The state that the current definition of the furniture gives.
fn defined(rules: &SiteRules) -> Option<TileState> {
    if let Some(device) = &rules.device {
        return Some(match device {
            Device::Battery { .. } => return None,
            Device::Solar { watts } => TileState::Solar { power: *watts },
            Device::Wind { watts } => TileState::Wind { power: *watts },
            Device::Charger { watts } => TileState::Charger { power: *watts },
            Device::Steady {
                kj,
                period,
                on_empty,
            } => TileState::Steady {
                power: *kj,
                every: *period,
                next: on_empty.clone().filter(|id| id != "f_null"),
            },
            Device::Watcher { min_kj, powered } => TileState::Watcher {
                min_power: i32::try_from(*min_kj).unwrap_or(i32::MAX),
                next: Some(powered.clone()),
            },
        });
    }
    Some(match rules.special.as_ref()? {
        ActiveSpecial::Connector => TileState::Connector { vehicles: vec![] },
        ActiveSpecial::Countdown { seconds, next } => TileState::Countdown {
            ticks: -1,
            timer: *seconds,
            next: next.clone(),
        },
        ActiveSpecial::GridLink => TileState::GridLink {
            linked: false,
            paused: false,
            target: None,
        },
        ActiveSpecial::Portal {
            bionic_tap,
            one_way,
            load_radius,
            item_flag,
            special,
        } => TileState::Portal {
            linked: false,
            bionic_tap: *bionic_tap,
            one_way: *one_way,
            load_radius: *load_radius,
            item_flag: item_flag.clone(),
            special: special.clone(),
            target: None,
        },
    })
}

impl super::Nearby {
    /// `submap::load`: compare each saved tile with the furniture of its
    /// square. Below submap version 30 a tile of another type becomes the
    /// definition and keeps only its clock. Version 30 keeps the saved one.
    pub(super) fn resolve_active_tiles(
        &mut self,
        tiles: Vec<RawTile>,
        inv: &mut Inventory<'_>,
    ) -> Result<()> {
        let mut furniture = HashMap::new();
        for chunk in &self.chunks {
            for (x, y, id) in &chunk.furniture {
                furniture.insert(offset(chunk.at, *x, *y)?, id.as_str());
            }
        }
        let conditions = self.conditions.as_mut().context("missing BN conditions")?;
        for raw in tiles {
            let rules = furniture
                .get(&raw.position)
                .and_then(|id| inv.data.furniture(id))
                .map(|f| &f.site);
            let kind = rules.and_then(SiteRules::active_kind);
            let last = number(
                &raw.object,
                "last_updated",
                i32::try_from(inv.turn).unwrap_or(i32::MAX),
            )?;
            let state = if kind == Some(raw.kind.as_str()) {
                if raw.kind == "battery" {
                    conditions.batteries.push(bank(raw.position, &raw.object)?);
                    continue;
                }
                let state = saved_state(&raw.kind, &raw.object)?;
                let now = rules.and_then(defined);
                let changed = match (&state, &now) {
                    (
                        Some(
                            TileState::Solar { .. }
                            | TileState::Wind { .. }
                            | TileState::Charger { .. }
                            | TileState::Steady { .. }
                            | TileState::Watcher { .. },
                        ),
                        _,
                    ) => state != now,
                    // The saved rest of a countdown is no parameter.
                    (
                        Some(TileState::Countdown { timer, next, .. }),
                        Some(TileState::Countdown {
                            timer: t, next: n, ..
                        }),
                    ) => (timer, next) != (t, n),
                    _ => false,
                };
                if changed {
                    inv.warnings
                        .insert("Some grid devices use the values of the current data.".into());
                }
                state
            } else if crate::world::bn_save::version::tile_follows_furniture(raw.version)
                && kind.is_some()
            {
                // A battery of the definition starts empty.
                rules.and_then(defined)
            } else if raw.kind == "battery" {
                conditions.batteries.push(bank(raw.position, &raw.object)?);
                continue;
            } else {
                let state = saved_state(&raw.kind, &raw.object)?.filter(TileState::is_link);
                if state.is_none() {
                    inv.warnings.insert(
                        "Other active furniture restarts from its current tile definition.".into(),
                    );
                }
                state
            };
            let Some(state) = state else {
                continue;
            };
            if state.is_link() {
                inv.warnings.insert(
                    "Portals and links to other grids are kept as records only. They do not work."
                        .into(),
                );
            }
            conditions.devices.push(ActiveTile {
                position: raw.position,
                last,
                state,
            });
        }
        conditions
            .devices
            .sort_unstable_by_key(|t| (t.position.y, t.position.x));
        Ok(())
    }
}
