//! BN `unfold_vehicle` items. A first use builds the vehicle of the item. A
//! vehicle that is not foldable by its parts remembers that item and folds back
//! into it (`vehicle::fold_up` with the `convertible` tag).
use super::{VehicleReport, World};
use crate::world::{gates, items::uses::UseDenial};
use crate::{Direction, Point};
use anyhow::{bail, ensure, Context, Result};
use serde_json::Value;
use std::collections::BTreeSet;

/// The parameters of one `unfold_vehicle` action. The texts are not kept.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(crate) struct UnfoldVehicle {
    pub vehicle: String,
    pub moves: u32,
    /// Items that must be carried. They are not used up.
    pub tools: BTreeSet<String>,
    pub full_battery: bool,
}

impl UnfoldVehicle {
    /// The action after this record, which keeps, replaces or extends the
    /// inherited actions.
    pub(crate) fn apply(record: &Value, old: Option<Self>) -> Option<Self> {
        let own = record.get("use_action");
        let list = own.or_else(|| record["extend"].get("use_action"));
        let found = list.and_then(|value| {
            let list = value
                .as_array()
                .map_or_else(|| std::slice::from_ref(value), Vec::as_slice);
            list.iter().find(|a| a["type"] == "unfold_vehicle")
        });
        let new = found.and_then(|a| {
            Some(Self {
                vehicle: a["vehicle_name"].as_str()?.to_owned(),
                moves: u32::try_from(a["moves"].as_i64().unwrap_or(0)).unwrap_or(0),
                tools: a["tools_needed"]
                    .as_object()
                    .map(|t| t.keys().cloned().collect())
                    .unwrap_or_default(),
                full_battery: a["full_battery"].as_bool().unwrap_or(false),
            })
        });
        match own {
            Some(_) => new,
            None => old.or(new),
        }
    }
}

impl World<'_> {
    fn unfold_rule(&self, item: u64) -> Option<&UnfoldVehicle> {
        if !self.in_wave(gates::VEH_WORKSHOP) || !self.vehicle_assembly_enabled() {
            return None;
        }
        let kind = self.instance(item)?.kind;
        self.item_definition(kind)?.unfold.as_ref()
    }

    /// Whether this item unfolds into a vehicle in this campaign.
    pub fn unfolds_vehicle(&self, item: u64) -> bool {
        self.unfold_rule(item).is_some()
    }

    /// Reachable `unfold_vehicle` items that are not already tracked as a
    /// folded in-world vehicle (so `$` -> `V` can deploy fresh items without
    /// duplicating entries from [`Self::folded_vehicles`]).
    pub fn unfoldable_items(&self) -> Vec<crate::ItemInstance> {
        if !self.in_wave(gates::VEH_WORKSHOP) || !self.vehicle_assembly_enabled() {
            return Vec::new();
        }
        let folded: BTreeSet<u64> = self
            .fleet
            .iter()
            .flat_map(|f| &f.state.vehicles)
            .filter_map(|v| v.folded_item)
            .collect();
        let mut items: Vec<_> = self
            .instances()
            .filter(|it| {
                !it.equipped
                    && !folded.contains(&it.id)
                    && self
                        .item_definition(it.kind)
                        .is_some_and(|d| d.unfold.is_some())
                    && it.position.map_or(true, |p| self.can_access_items(p))
            })
            .collect();
        items.sort_by_key(|it| it.id);
        items
    }

    /// Why the item cannot be unfolded, apart from the square.
    pub(in crate::world) fn unfold_denial(&self, item: u64) -> Result<(), UseDenial> {
        let Some(rule) = self.unfold_rule(item) else {
            return Ok(());
        };
        let swimming = self.boarded_vehicle().is_none()
            && self
                .map
                .at(self.player)
                .is_some_and(|c| c.terrain.flags.contains("DEEP_WATER"));
        if swimming {
            return Err(UseDenial::Underwater);
        }
        if self.ridden_animal().is_some() {
            return Err(UseDenial::Mounted);
        }
        let missing: Vec<String> = rule
            .tools
            .iter()
            .filter(|tool| {
                !self
                    .instances()
                    .any(|it| it.position.is_none() && self.item_id(it.kind) == tool.as_str())
            })
            .cloned()
            .collect();
        if missing.is_empty() {
            Ok(())
        } else {
            Err(UseDenial::MissingItems(missing))
        }
    }

    /// Unfold a carried or reachable item on the square `origin` beside the
    /// survivor. A refusal keeps the item and the time.
    pub fn unfold_item(&mut self, item: u64, origin: Point) -> Result<(u32, VehicleReport)> {
        ensure!(!self.grabbed(), "break the grab first");
        ensure!(
            self.hp > 0 && self.boarded_vehicle().is_none() && self.can_access_items(origin),
            "cannot unfold here"
        );
        let rule = self
            .unfold_rule(item)
            .context("this item does not unfold")?
            .clone();
        if let Err(denial) = self.unfold_denial(item) {
            bail!("cannot unfold now: {denial:?}");
        }
        let instance = self.instance(item).context("no such item")?;
        ensure!(
            instance.position.map_or(true, |p| self.can_access_items(p)),
            "item out of reach"
        );
        let kind = self.item_id(instance.kind).to_owned();
        let saved_parts = self
            .item_state(item)
            .and_then(|s| s.vars.get("folding_bicycle_parts"))
            .cloned();
        let packed = self
            .fleet
            .iter()
            .flat_map(|f| &f.state.vehicles)
            .find(|v| v.folded_item == Some(item))
            .cloned();
        let mut next = self.clone();
        next.dismiss_item(item);
        let id = if let Some(mut v) = packed {
            v.folded_item = None;
            v.origin = origin;
            v.zone = self.active_zone().to_owned();
            v.facing = Direction::East;
            ensure!(
                v.parts.iter().all(|p| v
                    .position(p.offset)
                    .is_some_and(|at| next.unfolding_room(&v, at))),
                "unfolding area blocked"
            );
            let id = v.id;
            *next.vehicle_mut(id) = v;
            next.refresh_vehicle_sight();
            id
        } else {
            let fuel = if rule.full_battery { 100 } else { 0 };
            let id = next.set_down_vehicle(
                &rule.vehicle,
                (origin, Direction::East),
                fuel,
                Self::unfolding_room,
            )?;
            if let Some(raw) = saved_parts.as_deref() {
                next.restore_folded_damage(id, raw);
            }
            let data = &next.fleet.as_ref().expect("fleet").data;
            let foldable = next
                .vehicle(id)
                .expect("spawned")
                .parts
                .iter()
                .all(|p| data.parts()[&p.part].flags.contains("FOLDABLE"));
            if !foldable {
                next.vehicle_mut(id).converts_to = Some(kind);
            }
            id
        };
        let report = self.finish_assembly(next, rule.moves)?;
        Ok((id, report))
    }
}

impl World<'_> {
    /// Restore part HP saved in BN `item_vars.folding_bicycle_parts` (both
    /// legacy space-separated integers and serialized part JSON objects).
    /// BN `unfold_vehicle_iuse::use` has an inverted `has_var` guard that skips
    /// this block; restoring matches the intended damage preservation.
    fn restore_folded_damage(&mut self, id: u32, raw: &str) {
        let Some(fleet) = &self.fleet else {
            return;
        };
        let data = fleet.data.clone();
        let items = self.map.catalog();
        let raw = raw.trim_start();
        let hps: Vec<Option<u16>> = if raw.as_bytes().first().is_some_and(u8::is_ascii_digit) {
            raw.split_whitespace()
                .filter_map(|tok| tok.parse::<i64>().ok())
                .map(|hp| Some(hp.clamp(0, i64::from(u16::MAX)) as u16))
                .collect()
        } else if let Ok(parts) = serde_json::from_str::<Vec<Value>>(raw) {
            parts
                .into_iter()
                .map(|src| {
                    if let Some(hp) = src.get("hp").and_then(Value::as_i64) {
                        return Some(hp.clamp(0, i64::from(u16::MAX)) as u16);
                    }
                    let damaged = src["base"]["damaged"].as_i64()?;
                    let part_id = src["id"].as_str()?;
                    let def = data.parts().get(part_id)?;
                    let max = items
                        .item_definition(&def.item)
                        .and_then(|d| d.durability)
                        .map_or(4, |d| d.max_damage)
                        .max(1)
                        .saturating_mul(1000);
                    let clamped = damaged.clamp(0, i64::from(max)) as u64;
                    let lost = u64::from(def.durability) * clamped / u64::from(max);
                    Some(def.durability.saturating_sub(lost as u16))
                })
                .collect()
        } else {
            return;
        };
        let v = self.vehicle_mut(id);
        for (dst, saved_hp) in v.parts.iter_mut().zip(hps) {
            if let Some(hp) = saved_hp {
                let dur = data.parts()[&dst.part].durability;
                dst.hp = hp.min(dur);
            }
        }
    }

    /// A saved `converts_to` names an item that unfolds. Its package is an
    /// ordinary item, so it may have been used up or packed away since.
    pub(super) fn converted_vehicle_ok(&self, v: &super::Vehicle) -> bool {
        let Some(kind) = &v.converts_to else {
            return true;
        };
        self.in_wave(gates::VEH_WORKSHOP)
            && self
                .map
                .catalog()
                .item_definition(kind)
                .is_some_and(|d| d.unfold.is_some())
            && v.folded_item
                .and_then(|item| self.instance(item))
                .map_or(true, |it| self.item_id(it.kind) == kind)
    }
}
