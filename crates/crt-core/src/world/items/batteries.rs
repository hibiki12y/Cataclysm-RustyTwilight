//! Battery magazines keep a charge level independent of the number of items.

use anyhow::{ensure, Result};
use serde::Serialize;

use super::{Outcome, World};
use crate::Point;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct BatteryState {
    pub capacity: u32,
    pub charges: u32,
    pub rechargeable: bool,
}

impl World<'_> {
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
        let (_, batch) = self.items.batch(id)?;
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
                && (self.battery(id).is_some_and(|b| charge <= b.capacity)
                    || self
                        .instance(id)
                        .and_then(|it| self.item_definition(it.kind))
                        .is_some_and(|def| def.tool_capacity > 0 && charge <= def.tool_capacity)),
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
