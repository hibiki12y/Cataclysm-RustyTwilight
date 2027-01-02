//! Battery magazines keep a charge level independent of the number of items.

use anyhow::{ensure, Result};
use serde::Serialize;

use super::{Batch, Item, Outcome, World};
use crate::Point;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct BatteryState {
    pub capacity: u32,
    pub charges: u32,
    pub rechargeable: bool,
}

/// The next actual gain, including catch-up and capacity clipping.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct CellRecharge {
    pub in_moves: u64,
    pub gain: u32,
}

impl Batch {
    /// Aggregate consecutive BN processing ticks, stopping at the first
    /// full charge. A full cell does not advance last_relic_process.
    fn recharge(&mut self, data: &crate::Catalog, from: u64, now: u64, carried: bool) {
        let Some(level) = &mut self.stored_charges else {
            return;
        };
        let Some(def) = data.definition_for_item(self.kind) else {
            return;
        };
        let (Some(rule), Some(cell)) = (def.self_charge, def.battery) else {
            return;
        };
        if *level >= cell.capacity {
            return;
        }
        if carried && self.relic_turn.is_none() {
            self.relic_turn = Some(0);
        }
        let ticks = now / rule.interval - from / rule.interval;
        if ticks == 0 {
            return;
        }
        let first = (from / rule.interval + 1) * rule.interval;
        let catch_up = match self.relic_turn {
            Some(0) => 1,
            last => (first.saturating_sub(last.unwrap_or(0)) / rule.interval).max(1),
        };
        let missing = cell.capacity - *level;
        let needed = u64::from(missing.div_ceil(rule.rate));
        let extra = (ticks - 1).min(needed.saturating_sub(catch_up));
        let added = (catch_up + extra).min(needed) * u64::from(rule.rate);
        *level += added.min(u64::from(missing)) as u32;
        self.relic_turn = Some(first + extra * rule.interval);
    }
}

impl World<'_> {
    /// The clock of a loose cell or of one that a craft holds.
    pub(super) fn check_relic_clock(&self, kind: Item, turn: u64) -> Result<()> {
        let relic = self.in_wave(crate::gates::ITEMS_RELIC_ACTIVE)
            && !self.map.catalog().recharges(kind).is_empty();
        ensure!(
            (relic
                || self.native_companion_actions_enabled()
                    && self
                        .item_definition(kind)
                        .is_some_and(|d| d.self_charge.is_some()))
                && turn <= self.companion_calendar().seconds(self.elapsed_moves),
            "invalid saved battery clock"
        );
        Ok(())
    }

    /// An EMP empties exposed tools with built-in battery power. Keep
    /// standalone batteries, detachable magazines and carried tools intact.
    pub(in crate::world) fn drain_ground_tools(&mut self, center: Point, radius: u16) {
        let mut drained = Vec::new();
        for (&first, batch) in &self.items.batches {
            let Some(at) = batch.position else { continue };
            let Some(d) = self.item_definition(batch.kind) else {
                continue;
            };
            if d.battery_powered
                && self.tool_capacity(first) > 0
                && batch.stored_charges.unwrap_or(d.tool_initial) > 0
                && self.exposed(center, at, radius).is_some()
            {
                drained.push((first, batch.units()));
            }
        }
        for (first, count) in drained {
            for offset in 0..count {
                self.items.isolate(first + u64::from(offset)).stored_charges = Some(0);
            }
        }
    }

    /// Installed packs share the cargo registry across all floors. Only
    /// loose ground items belong to parked maps. Visit each physical id once.
    pub(in crate::world) fn advance_mech_cells(&mut self, start: u64) {
        if !self.native_companion_actions_enabled() {
            return;
        }
        let calendar = self.companion_calendar();
        let from = calendar.seconds(start);
        let now = calendar.seconds(self.elapsed_moves);
        if now == from {
            return;
        }
        let data = self.map.catalog();
        let cells = data.timed_cells();
        let due = cells
            .iter()
            .any(|&(_, interval)| now / interval != from / interval);
        // BN remembers that the carrier processed this item even between
        // ticks. Do not walk the entire map when no such item is carried.
        let inside = self.nested_carried(cells);
        if !due && inside.is_empty() && !cells.iter().any(|&(kind, _)| self.count(kind) > 0) {
            return;
        }
        // Items inside others are processed like the outermost one.
        let nested: Vec<u64> = self.items.nested.batches().map(|(id, _)| id).collect();
        for id in nested {
            let carried = self.carries_root(id);
            if due || carried {
                let batch = self.items.nested.get_mut(id).expect("nested cell");
                batch.recharge(data, from, now, carried);
            }
        }
        for batch in self.items.batches.values_mut() {
            if due || batch.position.is_none() {
                batch.recharge(data, from, now, batch.position.is_none());
            }
        }
        if !due {
            return;
        }
        for batch in self.items.cargo.values_mut() {
            batch.recharge(data, from, now, false);
        }
        for floor in self.zones.parked.values_mut() {
            // Avoid copying a whole parked floor on unrelated actions.
            if floor.ground.batches.values().any(|b| {
                b.stored_charges.is_some()
                    && data
                        .definition_for_item(b.kind)
                        .and_then(|def| def.self_charge)
                        .is_some_and(|r| now / r.interval != from / r.interval)
            }) {
                for batch in std::sync::Arc::make_mut(floor).ground.batches.values_mut() {
                    batch.recharge(data, from, now, false);
                }
            }
        }
    }

    /// Whether the outermost item around `id` is in the pocket, not on a
    /// floor or in cargo.
    fn carries_root(&self, id: u64) -> bool {
        let root = self.items.nested.root(id);
        self.items
            .batches
            .get(&root)
            .is_some_and(|b| b.position.is_none())
    }

    /// Self-charging cells inside items in the pocket.
    fn nested_carried(&self, cells: &[(Item, u64)]) -> Vec<u64> {
        let all = self.items.nested.batches();
        all.filter(|(id, b)| cells.iter().any(|c| c.0 == b.kind) && self.carries_root(*id))
            .map(|(id, _)| id)
            .collect()
    }

    /// Whether `id` (`kind`) can be recharged by a charging station, matching
    /// BN `charger_tile`'s `can_recharge` (`RECHARGE` or `USE_UPS`, including
    /// inherited toolmod flags and `TOGGLE_UPS_CHARGING`).
    fn can_charger_recharge(&self, id: u64, kind: Item) -> bool {
        let Some(def) = self.item_definition(kind) else {
            return false;
        };
        if def.battery.is_some_and(|b| b.rechargeable)
            || def.flags.contains("RECHARGE")
            || def.flags.contains("USE_UPS")
        {
            return true;
        }
        if self.ups_enabled() && self.item_state(id).is_some_and(super::ups::state_draws) {
            return true;
        }
        self.toolmods_enabled()
            && self.toolmods(id).iter().any(|part| {
                self.map
                    .catalog()
                    .item_definition(&part.id)
                    .is_some_and(|d| d.flags.contains("RECHARGE") || d.flags.contains("USE_UPS"))
            })
    }

    /// Chargeable storage on `id` itself: `(is_battery, charges, capacity)`.
    /// Returns `None` for items with no battery or built-in tool reservoir.
    fn charger_reservoir(&self, id: u64, batch: Batch) -> Option<(bool, u32, u32)> {
        let def = self.item_definition(batch.kind)?;
        if let Some(cell) = def.battery {
            let charges = batch.stored_charges.unwrap_or(cell.initial);
            return Some((true, charges, cell.capacity));
        }
        if def.flags.contains("USES_BIONIC_POWER") {
            return None;
        }
        let capacity = self
            .fitted_kind(batch.kind, self.toolmods(id))
            .map_or(0, |tool| tool.capacity);
        if capacity == 0 {
            return None;
        }
        let charges = batch
            .stored_charges
            .unwrap_or(def.tool_initial.min(capacity));
        Some((false, charges, capacity))
    }

    /// Whether `id` (`kind`) is a cell-socketed tool whose own cell should
    /// still be visited when `USE_UPS` is toggled on the outer tool.
    fn charger_holds_cell(&self, id: u64, kind: Item) -> bool {
        self.fitted_kind(kind, self.toolmods(id))
            .is_some_and(|tool| tool.capacity == 0 && !tool.cells.is_empty())
    }

    /// First missing charge inside one top-level item in BN `visit_items` order.
    fn first_missing_in_outer(&self, first: u64, batch: Batch) -> Option<u64> {
        if self.can_charger_recharge(first, batch.kind) {
            if let Some((_, charges, capacity)) = self.charger_reservoir(first, batch) {
                return (charges < capacity).then(|| u64::from(capacity - charges));
            }
            if !self.charger_holds_cell(first, batch.kind) {
                return None;
            }
        } else if !super::nesting::visits_contents(self, batch.kind) {
            return None;
        }
        if batch.units() > 1 {
            return None;
        }
        if let Some(inst) = self.items.ammo.installed.get(&first) {
            if self.can_charger_recharge(inst.id, inst.batch.kind) {
                if let Some((_, charges, capacity)) = self.charger_reservoir(inst.id, inst.batch) {
                    if charges < capacity {
                        return Some(u64::from(capacity - charges));
                    }
                }
            }
        }
        let mut stack: Vec<u64> = self
            .items
            .nested
            .children(first)
            .iter()
            .rev()
            .copied()
            .collect();
        while let Some(id) = stack.pop() {
            let Some(&child) = self.items.nested.get(id) else {
                continue;
            };
            if self.can_charger_recharge(id, child.kind) {
                if let Some((_, charges, capacity)) = self.charger_reservoir(id, child) {
                    if charges < capacity {
                        return Some(u64::from(capacity - charges));
                    }
                    continue;
                }
                if !self.charger_holds_cell(id, child.kind) {
                    continue;
                }
            } else if !super::nesting::visits_contents(self, child.kind) {
                continue;
            }
            stack.extend(self.items.nested.children(id).iter().rev().copied());
        }
        None
    }

    /// Split and update the charged prefix of a top-level ground batch.
    fn charge_outer_batch(
        first: u64,
        batch: Batch,
        is_battery: bool,
        charges: u32,
        capacity: u32,
        left: &mut u64,
        updates: &mut Vec<(u64, Batch)>,
    ) {
        let missing = u64::from(capacity - charges);
        let added = (*left).min(missing * u64::from(batch.units()));
        *left -= added;
        let full = (added / missing) as u16;
        let extra = (added % missing) as u32;
        if full > 0 {
            if is_battery {
                updates.push((
                    first,
                    Batch {
                        count: full,
                        stored_charges: Some(capacity),
                        ..batch
                    },
                ));
            } else {
                // Non-battery tools require single-unit batches when storing explicit charges.
                for offset in 0..full {
                    updates.push((
                        first + u64::from(offset),
                        Batch {
                            count: 1,
                            stored_charges: Some(capacity),
                            ..batch
                        },
                    ));
                }
            }
        }
        if extra > 0 {
            updates.push((
                first + u64::from(full),
                Batch {
                    count: 1,
                    stored_charges: Some(charges + extra),
                    ..batch
                },
            ));
        }
        let remaining = batch.count - full - u16::from(extra > 0);
        if remaining > 0 {
            updates.push((
                first + u64::from(batch.count - remaining),
                Batch {
                    count: remaining,
                    ..batch
                },
            ));
        }
    }

    /// The room in the first rechargeable item on this square that is not full,
    /// in the order in which `charge_ground_cells` fills them.
    pub(in crate::world) fn first_missing_charge(&self, zone: &str, p: Point) -> Option<u64> {
        let (batches, tile) = if self.active_zone() == zone {
            (&self.items.batches, self.items.ground.get(&p)?)
        } else {
            let ground = &self.zones.parked[zone].ground;
            (&ground.batches, ground.stacks.get(&p)?)
        };
        if !self.in_wave(crate::gates::ITEMS_CHARGER_TARGETS) {
            return tile.batches.iter().find_map(|&first| {
                let batch = batches.get(&first)?;
                let cell = self.item_definition(batch.kind)?.battery?;
                let charges = batch.stored_charges?;
                (cell.rechargeable && charges < cell.capacity)
                    .then(|| u64::from(cell.capacity - charges))
            });
        }
        for &first in &tile.batches {
            let Some(&batch) = batches.get(&first) else {
                continue;
            };
            if let Some(missing) = self.first_missing_in_outer(first, batch) {
                return Some(missing);
            }
        }
        None
    }

    /// A working BN charging station can hold batteries, rechargeable/UPS tools,
    /// and items nested inside tools or containers. Fill them in physical id and
    /// BN visit order and bill only the energy accepted.
    pub(in crate::world) fn charge_ground_cells(
        &mut self,
        zone: &str,
        p: Point,
        budget: u64,
    ) -> u64 {
        if budget == 0 {
            return 0;
        }
        let active = self.active_zone() == zone;
        let modern = self.in_wave(crate::gates::ITEMS_CHARGER_TARGETS);
        let (batches, tile) = if active {
            let Some(tile) = self.items.ground.get(&p) else {
                return 0;
            };
            (&self.items.batches, tile)
        } else {
            let ground = &self.zones.parked[zone].ground;
            let Some(tile) = ground.stacks.get(&p) else {
                return 0;
            };
            (&ground.batches, tile)
        };
        let mut left = budget;
        let mut ground_updates = Vec::new();
        let mut installed_updates = Vec::new();
        let mut nested_updates = Vec::new();
        for &first in &tile.batches {
            if left == 0 {
                break;
            }
            let Some(&batch) = batches.get(&first) else {
                continue;
            };
            if !modern {
                let Some(cell) = self.item_definition(batch.kind).and_then(|def| def.battery)
                else {
                    continue;
                };
                let Some(charges) = batch.stored_charges else {
                    continue;
                };
                if !cell.rechargeable || charges >= cell.capacity {
                    continue;
                }
                Self::charge_outer_batch(
                    first,
                    batch,
                    true,
                    charges,
                    cell.capacity,
                    &mut left,
                    &mut ground_updates,
                );
                continue;
            }
            if self.can_charger_recharge(first, batch.kind) {
                if let Some((is_battery, charges, capacity)) = self.charger_reservoir(first, batch)
                {
                    if charges < capacity {
                        Self::charge_outer_batch(
                            first,
                            batch,
                            is_battery,
                            charges,
                            capacity,
                            &mut left,
                            &mut ground_updates,
                        );
                    }
                    continue;
                }
                if !self.charger_holds_cell(first, batch.kind) {
                    continue;
                }
            } else if !super::nesting::visits_contents(self, batch.kind) {
                continue;
            }
            if batch.units() > 1 {
                continue;
            }
            if let Some(inst) = self.items.ammo.installed.get(&first) {
                if self.can_charger_recharge(inst.id, inst.batch.kind) {
                    if let Some((_, charges, capacity)) =
                        self.charger_reservoir(inst.id, inst.batch)
                    {
                        if charges < capacity {
                            let missing = u64::from(capacity - charges);
                            let added = left.min(missing);
                            left -= added;
                            installed_updates.push((first, charges + added as u32));
                        }
                    }
                }
            }
            if left == 0 {
                break;
            }
            let mut stack: Vec<u64> = self
                .items
                .nested
                .children(first)
                .iter()
                .rev()
                .copied()
                .collect();
            while left > 0 {
                let Some(id) = stack.pop() else {
                    break;
                };
                let Some(&child) = self.items.nested.get(id) else {
                    continue;
                };
                if self.can_charger_recharge(id, child.kind) {
                    if let Some((_, charges, capacity)) = self.charger_reservoir(id, child) {
                        if charges < capacity {
                            let missing = u64::from(capacity - charges);
                            let added = left.min(missing);
                            left -= added;
                            nested_updates.push((id, charges + added as u32));
                        }
                        continue;
                    }
                    if !self.charger_holds_cell(id, child.kind) {
                        continue;
                    }
                } else if !super::nesting::visits_contents(self, child.kind) {
                    continue;
                }
                stack.extend(self.items.nested.children(id).iter().rev().copied());
            }
        }
        if !ground_updates.is_empty() {
            let (batches, stacks) = if active {
                (&mut self.items.batches, &mut self.items.ground)
            } else {
                let floor = self
                    .zones
                    .parked
                    .get_mut(zone)
                    .expect("charging station floor");
                let ground = &mut std::sync::Arc::make_mut(floor).ground;
                (&mut ground.batches, &mut ground.stacks)
            };
            let tile = stacks.get_mut(&p).expect("charging station tile");
            for &(id, batch) in &ground_updates {
                if !batches.contains_key(&id) {
                    tile.insert_id(id, batch.kind);
                }
            }
            batches.extend(ground_updates);
            tile.ensure_by_kind(batches);
        }
        for (holder, level) in installed_updates {
            self.items
                .ammo
                .installed
                .get_mut(&holder)
                .expect("installed charging cell")
                .batch
                .stored_charges = Some(level);
        }
        for (id, level) in nested_updates {
            self.items
                .nested
                .get_mut(id)
                .expect("nested charging item")
                .stored_charges = Some(level);
        }
        budget - left
    }

    /// Preview without advancing the physical cell's processing clock.
    pub fn next_mech_charge(&self, id: u64) -> Option<CellRecharge> {
        if !self.native_companion_actions_enabled() {
            return None;
        }
        let (mut batch, carried) = if let Some(&cell) = self.items.cargo.get(&id) {
            (cell, false)
        } else {
            let (_, cell) = self.items.batch(id)?;
            (cell, cell.position.is_none())
        };
        let level = batch.stored_charges?;
        let rule = self.item_definition(batch.kind)?.self_charge?;
        let calendar = self.companion_calendar();
        let next = calendar.next_tick(self.elapsed_moves, rule.interval)?;
        batch.recharge(
            self.map.catalog(),
            calendar.seconds(self.elapsed_moves),
            calendar.seconds(next),
            carried,
        );
        let gain = batch.stored_charges? - level;
        (gain > 0).then_some(CellRecharge {
            in_moves: next - self.elapsed_moves,
            gain,
        })
    }

    /// Install the scenario's charging station on a map square.
    pub fn set_charger(&mut self, position: Point) -> Result<()> {
        ensure!(self.map.at(position).is_some(), "charger outside map");
        self.charger = Some(position);
        Ok(())
    }

    pub fn near_charger(&self) -> bool {
        self.charger.is_some_and(|p| self.can_access_items(p)) || self.grid_charge_available() > 0
    }

    /// Query an individual cell, including a discharged one lying on the ground.
    pub fn battery(&self, id: u64) -> Option<BatteryState> {
        let outer = self.items.batch(id).map(|(_, batch)| batch);
        let batch = outer.or_else(|| self.items.nested.get(id).copied())?;
        let charges = batch.stored_charges?;
        let stats = self.item_definition(batch.kind)?.battery?;
        Some(BatteryState {
            capacity: stats.capacity,
            charges,
            rechargeable: stats.rechargeable,
        })
    }

    /// A portable autoclave can use the heavy storage battery on the floor.
    pub(in crate::world) fn draw_autoclave_power(&mut self, id: u64) -> Result<()> {
        let before = self
            .battery(id)
            .ok_or_else(|| anyhow::anyhow!("missing autoclave battery"))?
            .charges;
        ensure!(before >= 5000, "insufficient autoclave charge");
        self.items.isolate(id).stored_charges = Some(before - 5000);
        Ok(())
    }

    /// Initialize one starter cell or an integral tool before the first turn.
    pub fn set_initial_charge(&mut self, id: u64, charge: u32) -> Result<()> {
        ensure!(
            self.elapsed_moves == 0
                && !self.is_nested(id)
                && (self.battery(id).is_some_and(|b| charge <= b.capacity)
                    || self
                        .instance(id)
                        .and_then(|it| self.item_definition(it.kind))
                        .is_some_and(|_| {
                            self.tool_capacity(id) > 0 && charge <= self.tool_capacity(id)
                        })),
            "invalid starting charge"
        );
        self.items.isolate(id).stored_charges = Some(charge);
        Ok(())
    }

    /// BN limits ammo_set to magazine capacity and ammo_consume to available ammo.
    /// Compute the new level before touching the batch so failed actions are free.
    fn plan_battery(&self, id: u64, amount: u32, charge: bool) -> Result<(u32, Outcome), Outcome> {
        if self.hp == 0
            || amount == 0
            || self
                .instance(id)
                .ok_or(Outcome::Blocked)?
                .position
                .is_some()
        {
            return Err(Outcome::Blocked);
        }
        let cell = self.battery(id).ok_or(Outcome::NotBattery)?;
        if charge {
            if !cell.rechargeable {
                return Err(Outcome::NotRechargeable);
            }
            if cell.charges == cell.capacity {
                return Err(Outcome::BatteryFull);
            }
            if !self.near_charger() {
                return Err(Outcome::NoCharger);
            }
            let available = if self.charger.is_some_and(|p| self.can_access_items(p)) {
                u32::MAX
            } else {
                self.grid_charge_available()
            };
            let added = amount.min(cell.capacity - cell.charges).min(available);
            Ok((cell.charges + added, Outcome::Charged(added)))
        } else {
            if cell.charges == 0 {
                return Err(Outcome::BatteryEmpty);
            }
            let used = amount.min(cell.charges);
            Ok((cell.charges - used, Outcome::Discharged(used)))
        }
    }

    pub fn battery_preview(&self, id: u64, amount: u32, charge: bool) -> Outcome {
        match self.plan_battery(id, amount, charge) {
            Ok((_, outcome)) => outcome,
            Err(reason) => reason,
        }
    }

    pub(in crate::world) fn change_battery(
        &mut self,
        id: u64,
        amount: u32,
        charge: bool,
    ) -> Result<Outcome, Outcome> {
        let (level, outcome) = self.plan_battery(id, amount, charge)?;
        if let Outcome::Charged(added) = outcome {
            if !self.charger.is_some_and(|p| self.can_access_items(p)) {
                self.draw_grid_charge(added);
            }
        }
        self.items.isolate(id).stored_charges = Some(level);
        Ok(outcome)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{catalog::checkout::data, overmap::Vertical, BnSave, Calendar, MapSpec, Wave};
    use serde_json::{json, Value};
    use std::{
        fs,
        path::PathBuf,
        sync::atomic::{AtomicUsize, Ordering},
    };

    const MINUTE: u32 = 6_000;
    const CHARGER_WORLD_POS: Point = Point { x: 65, y: 66 };
    const PLAYER: Point = Point { x: 0, y: 0 };
    const CHARGER: Point = Point { x: 1, y: 0 };

    struct BnChargerFixture(PathBuf);

    impl Drop for BnChargerFixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    impl BnChargerFixture {
        fn new(items: Value, last_updated: i32, with_charger: bool) -> Self {
            static NEXT: AtomicUsize = AtomicUsize::new(0);
            let dir = std::env::temp_dir().join(format!(
                "crt-batteries-charger-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir_all(dir.join("maps/-1.-1.0")).unwrap();
            fs::create_dir_all(dir.join("maps/-1.-1.-1")).unwrap();
            let this = Self(dir);
            this.write(
                "test.sav",
                json!({
                    "turn": 123,
                    "player": {
                        "id": 1,
                        "name": "Explorer",
                        "abs_pos": [-7, -7, 0],
                        "str_max": 8,
                        "dex_max": 8,
                        "int_max": 8,
                        "per_max": 8,
                        "stamina": 8000
                    }
                }),
            );
            let mut layers = vec![json!([["field", 32399], ["house_01", 1]]); 21];
            layers[9] = json!([["solid_rock", 32399], ["basement", 1]]);
            this.write("o.-1.-1", json!({ "layers": layers }));
            let (furniture, active_furniture) = if with_charger {
                (
                    json!([[5, 6, "f_charger"], [6, 6, "f_battery"]]),
                    json!([
                        [6, 6], ["battery", { "stored": 500, "max_stored": 10000 }],
                        [5, 6], ["charger", { "power": 60, "last_updated": last_updated }]
                    ]),
                )
            } else {
                (
                    json!([[6, 6, "f_battery"]]),
                    json!([
                        [6, 6], ["battery", { "stored": 500, "max_stored": 10000 }]
                    ]),
                )
            };
            let top = json!([{
                "version": 30,
                "coordinates": [-1, -1, 0],
                "terrain": [["t_floor", 65], "t_stairs_down", ["t_floor", 78]],
                "furniture": furniture,
                "active_furniture": active_furniture,
                "items": [5, 6, items]
            }]);
            let cellar = json!([{
                "version": 30,
                "coordinates": [-1, -1, -1],
                "terrain": [["t_floor", 65], "t_stairs_up", ["t_floor", 78]]
            }]);
            fs::write(this.0.join("maps/-1.-1.0/-1.-1.0.map"), top.to_string()).unwrap();
            fs::write(
                this.0.join("maps/-1.-1.-1/-1.-1.-1.map"),
                cellar.to_string(),
            )
            .unwrap();
            this
        }

        fn write(&self, file: &str, row: Value) {
            fs::write(self.0.join(file), format!("# version 30\n{row}")).unwrap();
        }

        fn load(&self) -> BnSave {
            BnSave::load_world(&self.0.join("test.sav"), data()).unwrap()
        }
    }

    fn start_bn(save: &BnSave) -> World<'static> {
        let mut w = save.build_nearby(data()).unwrap();
        w.import_bn_save(save).unwrap();
        w.enable_settlement(save.calendar()).unwrap();
        w.enable_environment(save.calendar(), 81).unwrap();
        w.enable_lifecycle(81).unwrap();
        w.enable_senses(save.calendar()).unwrap();
        w.enable_layered_floors(None).unwrap();
        w.enable_vehicles(data().vehicle_catalog().unwrap(), save.calendar())
            .unwrap();
        save.populate_nearby(&mut w).unwrap();
        w.populate_residents(None, 81).unwrap();
        w.finish_start_observation().unwrap();
        w
    }

    fn charger_world(wave: Wave) -> World<'static> {
        let spec: MapSpec = serde_json::from_value(json!({
            "rows": [".C", ".."],
            "fill_ter": "t_floor",
            "furniture": { "C": "f_charger" }
        }))
        .unwrap();
        let mut w = World::new(spec.build(data()).unwrap(), PLAYER).unwrap();
        w.enable_wave(wave).unwrap();
        let noon = Calendar::new(0, 12, 14).unwrap();
        w.enable_senses(noon).unwrap();
        w.enable_settlement(noon).unwrap();
        w
    }

    fn roundtrip_map(w: &World<'static>, wave: Wave) -> World<'static> {
        let mut copy = charger_world(wave);
        let bytes = serde_json::to_vec(&w.snapshot().unwrap()).unwrap();
        copy.restore_snapshot(&serde_json::from_slice(&bytes).unwrap(), |_| unreachable!())
            .unwrap();
        copy
    }

    fn put_with_charge(w: &mut World<'static>, at: Point, id: &str, charges: u32) -> u64 {
        let item = w.place_single_by_id(at, id).unwrap();
        w.items.isolate(item).stored_charges = Some(charges);
        item
    }

    fn bn_cell(id: &str, charges: u32) -> Value {
        if charges == 0 {
            json!({ "typeid": id })
        } else {
            json!({
                "typeid": id,
                "contents": { "items": [{ "typeid": "battery", "charges": charges }] }
            })
        }
    }

    /// Recharges loose cells, RECHARGE/USE_UPS tools, and rechargeable cells nested inside
    /// tools or containers on an imported BN `f_charger`, skipping disposable cells and
    /// capacityless USE_UPS armor while billing only accepted kJ from the grid bank.
    #[test]
    fn f_charger_recharges_loose_tools_and_nested_cells_and_bills_only_accepted_energy() {
        let fixture = BnChargerFixture::new(
            json!([
                { "typeid": "smart_phone", "charges": 190 },
                { "typeid": "wrist_comp_budget", "charges": 592 },
                { "typeid": "flashlight", "contents": { "items": [bn_cell("light_battery_cell", 93)] } },
                { "typeid": "backpack", "contents": { "items": [bn_cell("medium_battery_cell", 495)] } },
                bn_cell("light_battery_cell", 97),
                bn_cell("light_disposable_cell", 0),
                { "typeid": "flashlight", "contents": { "items": [bn_cell("light_disposable_cell", 0)] } },
                { "typeid": "optical_cloak" }
            ]),
            123,
            true,
        );
        let save = fixture.load();
        let mut w = start_bn(&save);
        assert_eq!(w.grid().unwrap().stored_kj, 500);

        let ground: Vec<_> = w.ground_instances_at(CHARGER_WORLD_POS).collect();
        let phone = ground[0].id;
        let wrist = ground[1].id;
        let flashlight = ground[2].id;
        let light_cell = w.items.nested.children(flashlight)[0];
        let backpack = ground[3].id;
        let medium_cell = w.items.nested.children(backpack)[0];
        let loose_cell = ground[4].id;
        let loose_disp = ground[5].id;
        let disp_torch = ground[6].id;
        let nested_disp = w.items.nested.children(disp_torch)[0];

        // 10 minutes at 60 W supplies 36 kJ, but only 10 + 8 + 7 + 5 + 3 = 33 kJ is missing.
        // Only the 33 kJ actually accepted is billed from the 500 kJ bank.
        w.advance_time(10 * MINUTE).unwrap();
        assert_eq!(w.tool_charges(phone), Some(200));
        assert_eq!(w.tool_charges(wrist), Some(600));
        assert_eq!(w.battery(light_cell).unwrap().charges, 100);
        assert_eq!(w.battery(medium_cell).unwrap().charges, 500);
        assert_eq!(w.battery(loose_cell).unwrap().charges, 100);
        assert_eq!(w.battery(loose_disp).unwrap().charges, 0);
        assert_eq!(w.battery(nested_disp).unwrap().charges, 0);
        assert_eq!(w.grid().unwrap().stored_kj, 500 - 33);

        // Once every rechargeable item is full, another 10 minutes spends 0 kJ.
        w.advance_time(10 * MINUTE).unwrap();
        assert_eq!(w.grid().unwrap().stored_kj, 500 - 33);
        assert_eq!(w.first_missing_charge("valley", CHARGER_WORLD_POS), None);

        let mut restored = start_bn(&save);
        restored
            .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
            .unwrap();
        assert_eq!(restored.tool_charges(phone), Some(200));
        assert_eq!(restored.tool_charges(wrist), Some(600));
        assert_eq!(restored.battery(light_cell).unwrap().charges, 100);
        assert_eq!(restored.battery(medium_cell).unwrap().charges, 500);
        assert_eq!(restored.battery(loose_cell).unwrap().charges, 100);
        assert_eq!(restored.grid().unwrap().stored_kj, 500 - 33);

        // Control without f_charger: neither bank nor items change over 10 minutes.
        let control = BnChargerFixture::new(
            json!([{ "typeid": "smart_phone", "charges": 0 }]),
            123,
            false,
        );
        let control_save = control.load();
        let mut no_charger = start_bn(&control_save);
        let ctrl_phone = no_charger
            .ground_instances_at(CHARGER_WORLD_POS)
            .next()
            .unwrap()
            .id;
        assert_eq!(no_charger.grid().unwrap().chargers, 0);
        no_charger.advance_time(10 * MINUTE).unwrap();
        assert_eq!(no_charger.tool_charges(ctrl_phone), Some(0));
        assert_eq!(no_charger.grid().unwrap().stored_kj, 500);
    }

    /// Recharges items in BN physical id and DFS visit order across import catch-up
    /// (`last_updated: 0` with `smart_phone` before a loose cell), parked floors, and
    /// multi-level nested containers.
    #[test]
    fn f_charger_preserves_visit_order_catchup_and_parked_floors() {
        let fixture = BnChargerFixture::new(
            json!([
                { "typeid": "smart_phone", "charges": 0 },
                bn_cell("light_battery_cell", 0)
            ]),
            0,
            true,
        );
        let save = fixture.load();
        let mut w = start_bn(&save);
        let ground: Vec<_> = w.ground_instances_at(CHARGER_WORLD_POS).collect();
        let phone = ground[0].id;
        let loose = ground[1].id;
        // 123 s catch-up at 60 W = 7 kJ, applied to smart_phone (first in visit order),
        // leaving the loose cell after it at 0.
        assert_eq!(w.tool_charges(phone), Some(7));
        assert_eq!(w.battery(loose).unwrap().charges, 0);
        assert_eq!(w.grid().unwrap().stored_kj, 500 - 7);

        // Travel downstairs so valley is parked, then advance 10 minutes (36 kJ at 60 W):
        // parked f_charger continues charging smart_phone (7 -> 43) while loose stays 0.
        w.travel_native(Vertical::Down).unwrap();
        w.advance_time(10 * MINUTE).unwrap();
        w.travel_native(Vertical::Up).unwrap();
        assert_eq!(w.tool_charges(phone), Some(43));
        assert_eq!(w.battery(loose).unwrap().charges, 0);
        assert_eq!(w.grid().unwrap().stored_kj, 500 - 7 - 36);

        let mut resumed = start_bn(&save);
        resumed
            .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
            .unwrap();
        assert_eq!(resumed.tool_charges(phone), Some(43));
        assert_eq!(resumed.battery(loose).unwrap().charges, 0);
        assert_eq!(resumed.grid().unwrap().stored_kj, 500 - 7 - 36);

        // Multi-level nesting inside a backpack: flashlight -> light_battery_cell, then
        // nested smart_phone, then nested medium_battery_cell, all in DFS visit order.
        let mut nested = charger_world(Wave::CURRENT);
        let bag = nested.place_single_by_id(CHARGER, "backpack").unwrap();
        let torch = nested.place_single_by_id(CHARGER, "flashlight").unwrap();
        let inner_cell = put_with_charge(&mut nested, CHARGER, "light_battery_cell", 96);
        let inner_phone = put_with_charge(&mut nested, CHARGER, "smart_phone", 195);
        let inner_med = put_with_charge(&mut nested, CHARGER, "medium_battery_cell", 495);
        nested.nest_starting_item(torch, inner_cell).unwrap();
        nested.nest_starting_item(bag, torch).unwrap();
        nested.nest_starting_item(bag, inner_phone).unwrap();
        nested.nest_starting_item(bag, inner_med).unwrap();

        assert_eq!(nested.first_missing_charge("valley", CHARGER), Some(4));
        assert_eq!(nested.charge_ground_cells("valley", CHARGER, 11), 11);
        assert_eq!(nested.battery(inner_cell).unwrap().charges, 100);
        assert_eq!(nested.nested_tool_charges(inner_phone), Some(200));
        assert_eq!(nested.battery(inner_med).unwrap().charges, 497);
        assert_eq!(nested.first_missing_charge("valley", CHARGER), Some(3));
        assert_eq!(nested.charge_ground_cells("valley", CHARGER, 10), 3);
        assert_eq!(nested.battery(inner_med).unwrap().charges, 500);
        assert_eq!(nested.first_missing_charge("valley", CHARGER), None);

        let copy = roundtrip_map(&nested, Wave::CURRENT);
        assert_eq!(copy.battery(inner_cell).unwrap().charges, 100);
        assert_eq!(copy.nested_tool_charges(inner_phone), Some(200));
        assert_eq!(copy.battery(inner_med).unwrap().charges, 500);
    }

    /// Splits stacked ground tools into valid single-unit batches for snapshot restore,
    /// recharges a running tool's installed battery cell, and preserves legacy loose-cell-only
    /// behavior on pre-wave-78 saves (`0.284.0`).
    #[test]
    fn f_charger_handles_stacked_tools_running_tool_cell_and_legacy_wave() {
        // Stacked ground smart_phones (count = 2, default initial 160 / 200 each).
        let mut w = charger_world(Wave::CURRENT);
        let kind = data().item_kind("smart_phone").unwrap();
        w.place_item(CHARGER, kind, 2).unwrap();
        assert_eq!(w.first_missing_charge("valley", CHARGER), Some(40));
        assert_eq!(w.charge_ground_cells("valley", CHARGER, 80), 80);
        assert_eq!(w.tool_charges(1), Some(200));
        assert_eq!(w.tool_charges(2), Some(200));
        let restored = roundtrip_map(&w, Wave::CURRENT);
        assert_eq!(restored.tool_charges(1), Some(200));
        assert_eq!(restored.tool_charges(2), Some(200));

        // Running flashlight_on with its rechargeable cell in ammo.installed.
        let mut running = charger_world(Wave::CURRENT);
        let torch = running
            .place_single_by_id(CHARGER, "flashlight_on")
            .unwrap();
        let cell = put_with_charge(&mut running, CHARGER, "light_battery_cell", 90);
        running.nest_starting_item(torch, cell).unwrap();
        running.install_magazine(torch, cell);
        assert_eq!(running.first_missing_charge("valley", CHARGER), Some(10));
        assert_eq!(running.charge_ground_cells("valley", CHARGER, 25), 10);
        assert_eq!(
            running
                .items
                .ammo
                .installed
                .get(&torch)
                .unwrap()
                .batch
                .stored_charges,
            Some(100)
        );
        assert_eq!(running.first_missing_charge("valley", CHARGER), None);

        // Older release wave (0.284.0, wave 77) preserves legacy loose-cell-only behavior.
        let legacy_wave = Wave::of_release("0.284.0").unwrap();
        let mut old = charger_world(legacy_wave);
        let old_phone = put_with_charge(&mut old, CHARGER, "smart_phone", 0);
        let old_torch = old.place_single_by_id(CHARGER, "flashlight").unwrap();
        let old_nested = put_with_charge(&mut old, CHARGER, "light_battery_cell", 0);
        old.nest_starting_item(old_torch, old_nested).unwrap();
        let old_loose = put_with_charge(&mut old, CHARGER, "light_battery_cell", 0);
        assert_eq!(old.first_missing_charge("valley", CHARGER), Some(100));
        assert_eq!(old.charge_ground_cells("valley", CHARGER, 10), 10);
        assert_eq!(old.tool_charges(old_phone), Some(0));
        assert_eq!(old.battery(old_nested).unwrap().charges, 0);
        assert_eq!(old.battery(old_loose).unwrap().charges, 10);
    }
}
