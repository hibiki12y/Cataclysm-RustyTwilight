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
        self.charger.is_some_and(|p| self.can_access_items(p))
    }

    /// Query an individual cell, including a discharged one lying on the ground.
    pub fn battery(&self, id: u64) -> Option<BatteryState> {
        let (_, batch) = self.items.batch(id)?;
        let charges = batch.battery_charges?;
        let stats = self.item_definition(batch.kind)?.battery?;
        Some(BatteryState {
            capacity: stats.capacity,
            charges,
            rechargeable: stats.rechargeable,
        })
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
            let added = amount.min(cell.capacity - cell.charges);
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
        self.items.isolate(id).battery_charges = Some(level);
        Ok(outcome)
    }
}
