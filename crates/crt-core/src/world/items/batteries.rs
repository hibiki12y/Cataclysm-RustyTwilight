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

    /// The room in the first loose cell on this square that is not full, in
    /// the order in which `charge_ground_cells` fills them.
    pub(in crate::world) fn first_missing_charge(&self, zone: &str, p: Point) -> Option<u64> {
        let batches = if self.active_zone() == zone {
            &self.items.batches
        } else {
            &self.zones.parked[zone].ground.batches
        };
        batches.values().find_map(|batch| {
            let cell = self.item_definition(batch.kind)?.battery?;
            let charges = batch.stored_charges?;
            (batch.position == Some(p) && cell.rechargeable && charges < cell.capacity)
                .then(|| u64::from(cell.capacity - charges))
        })
    }

    /// A working BN charging station can hold several different batteries.
    /// Fill them in physical id order and bill only the energy accepted.
    /// Split only the affected prefixes, retaining all ids across floors.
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
        let batches = if active {
            &self.items.batches
        } else {
            &self.zones.parked[zone].ground.batches
        };
        let mut left = budget;
        let mut updates = vec![];
        for (&first, &batch) in batches {
            if left == 0 {
                break;
            }
            if batch.position != Some(p) {
                continue;
            }
            let Some(cell) = self.item_definition(batch.kind).and_then(|def| def.battery) else {
                continue;
            };
            let Some(charges) = batch.stored_charges else {
                continue;
            };
            if !cell.rechargeable || charges >= cell.capacity {
                continue;
            }
            let missing = u64::from(cell.capacity - charges);
            let added = left.min(missing * u64::from(batch.units()));
            left -= added;
            let full = (added / missing) as u16;
            let extra = (added % missing) as u32;
            if full > 0 {
                updates.push((
                    first,
                    Batch {
                        count: full,
                        stored_charges: Some(cell.capacity),
                        ..batch
                    },
                ));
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
        if !updates.is_empty() {
            let batches = if active {
                &mut self.items.batches
            } else {
                let floor = self
                    .zones
                    .parked
                    .get_mut(zone)
                    .expect("charging station floor");
                &mut std::sync::Arc::make_mut(floor).ground.batches
            };
            batches.extend(updates);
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
