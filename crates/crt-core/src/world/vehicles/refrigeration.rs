//! BN vehicle::add_toggle_to_opts switches all available appliances of
//! one kind together. Contents still belong to an individual cargo part.
use super::{PartDefinition, Vehicle, VehicleCatalog, World};
use crate::{FoodStorage, FoodTemperature};
use anyhow::{ensure, Context, Result};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};

/// The first move without power and the compartments that were running.
pub(in crate::world) type Blackouts = BTreeMap<u32, (u64, BTreeSet<usize>)>;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Cooling {
    Fridge,
    Freezer,
}

#[derive(Clone, Debug)]
pub(in crate::world) struct HoldSnapshot {
    pub(in crate::world) vehicle: u32,
    pub(in crate::world) part: usize,
    pub(in crate::world) epoch: u64,
    pub(in crate::world) stamp: (u64, u64, u64, u64, usize),
    pub(in crate::world) working: bool,
    pub(in crate::world) capacity_ml: u64,
    pub(in crate::world) used_ml: u64,
    pub(in crate::world) members: BTreeSet<u64>,
}

impl HoldSnapshot {
    pub(in crate::world) fn room(&self) -> Option<(u64, usize)> {
        self.working.then_some((
            self.capacity_ml.saturating_sub(self.used_ml),
            self.members.len(),
        ))
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct CargoHold<'a> {
    /// Zero-based index into the ordered vehicle parts.
    pub part: usize,
    pub name: &'a str,
    pub cooling: Option<Cooling>,
    pub working: bool,
    pub enabled: bool,
    pub watts: u32,
    pub capacity_ml: u64,
    pub used_ml: u64,
    pub temperature: FoodTemperature,
    pub items: Vec<u64>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub food: BTreeMap<u64, crate::FoodState>,
}

impl CargoHold<'_> {
    fn fits(&self, volume: u64) -> bool {
        self.working
            && self.capacity_ml > 0
            && volume <= self.capacity_ml.saturating_sub(self.used_ml)
    }
}

impl PartDefinition {
    pub(super) fn cooler_for(&self, tanks: bool) -> Option<Cooling> {
        self.cooler()
            .filter(|_| tanks || !self.flags.contains("FLUIDTANK"))
    }

    pub(in crate::world) fn cooler(&self) -> Option<Cooling> {
        if !(self.flags.contains("CARGO") || self.flags.contains("FLUIDTANK"))
            || !self.flags.contains("ENABLED_DRAINS_EPOWER")
            || self.flags.contains("PERPETUAL")
            || self.epower >= 0
        {
            return None;
        }
        if self.flags.contains("FREEZER") {
            Some(Cooling::Freezer)
        } else if self.flags.contains("FRIDGE") {
            Some(Cooling::Fridge)
        } else {
            None
        }
    }
}

impl Vehicle {
    pub(super) fn cooling_watts(&self, data: &VehicleCatalog) -> u64 {
        self.cooling_parts
            .iter()
            .map(|&i| u64::from(data.parts()[&self.parts[i].part].epower.unsigned_abs()))
            .sum()
    }

    pub(super) fn switch_cooling(
        &mut self,
        data: &VehicleCatalog,
        kind: Cooling,
        powered: bool,
        tanks: bool,
    ) -> Result<()> {
        let parts = self
            .parts
            .iter()
            .enumerate()
            .filter_map(|(i, p)| {
                (p.hp > 0 && data.parts()[&p.part].cooler_for(tanks) == Some(kind)).then_some(i)
            })
            .collect::<Vec<_>>();
        ensure!(!parts.is_empty(), "no working refrigeration unit");
        let turn_on = !parts.iter().any(|i| self.cooling_parts.contains(i));
        ensure!(!turn_on || powered, "no vehicle power");
        for i in parts {
            if turn_on {
                self.cooling_parts.insert(i);
            } else {
                self.cooling_parts.remove(&i);
            }
        }
        Ok(())
    }

    /// CRT also lets the driver operate one physical appliance. BN's
    /// group switch above still turns a partially active group off.
    pub(super) fn switch_compartment(
        &mut self,
        data: &VehicleCatalog,
        part: usize,
        powered: bool,
        tanks: bool,
    ) -> Result<()> {
        ensure!(
            self.parts
                .get(part)
                .is_some_and(|p| p.hp > 0 && data.parts()[&p.part].cooler_for(tanks).is_some()),
            "no working cooler at this mount"
        );
        if !self.cooling_parts.remove(&part) {
            ensure!(powered, "no vehicle power");
            self.cooling_parts.insert(part);
        }
        Ok(())
    }

    pub(super) fn release_mount(&mut self, index: usize) -> Result<()> {
        ensure!(
            !self.cargo_parts.contains(&index),
            "empty this compartment first"
        );
        for part in &mut self.cargo_parts {
            if *part > index {
                *part -= 1;
            }
        }
        self.cooling_parts = self
            .cooling_parts
            .iter()
            .copied()
            .filter(|&i| i != index)
            .map(|i| if i > index { i - 1 } else { i })
            .collect();
        Ok(())
    }
}

impl World<'_> {
    pub fn enable_vehicle_refrigeration(&mut self) -> Result<()> {
        ensure!(
            self.elapsed_moves == 0 && self.food_temperature_enabled(),
            "vehicle refrigeration requires a new food temperature campaign"
        );
        let state = &mut self.fleet.as_mut().context("vehicles disabled")?.state;
        ensure!(
            !state.refrigeration && state.vehicles.is_empty(),
            "enable before placing vehicles"
        );
        state.refrigeration = true;
        Ok(())
    }

    pub fn vehicle_refrigeration_enabled(&self) -> bool {
        self.fleet.as_ref().is_some_and(|f| f.state.refrigeration)
    }

    /// Use the same mounted switches that BN stores on each vehicle part.
    /// Campaigns preceding this option retain their group controls.
    pub fn enable_compartment_cooling(&mut self) -> Result<()> {
        let state = &mut self.fleet.as_mut().context("vehicles disabled")?.state;
        ensure!(
            self.elapsed_moves == 0
                && state.refrigeration
                && !state.compartment_cooling
                && state.vehicles.is_empty(),
            "individual cooling requires a new refrigerated fleet"
        );
        state.compartment_cooling = true;
        Ok(())
    }

    pub fn compartment_cooling_enabled(&self) -> bool {
        self.fleet
            .as_ref()
            .is_some_and(|f| f.state.compartment_cooling)
    }

    pub(in crate::world) fn compartment_temperature(
        &self,
        v: &Vehicle,
        part: usize,
        enabled: bool,
    ) -> FoodTemperature {
        let mount = &v.parts[part];
        let def = &self.fleet.as_ref().expect("fleet").data.parts()[&mount.part];
        let mode = match def.cooler().filter(|_| enabled) {
            Some(Cooling::Freezer) => FoodStorage::Freezer,
            Some(Cooling::Fridge) => FoodStorage::Fridge,
            None if self.engine_heater_on(v) => FoodStorage::Heater,
            None => FoodStorage::Ambient,
        };
        let at = v.position(mount.offset).expect("validated vehicle mount");
        self.rotted(mode.at(self.ambient_temperature_at(&v.zone, at), false))
    }

    /// A cargo part that [`World::cargo_holds`] would list.
    fn cargo_part(&self, id: u32, part: usize) -> Option<(&Vehicle, &PartDefinition)> {
        let v = self
            .vehicle(id)
            .filter(|v| self.vehicle_refrigeration_enabled() && v.folded_item.is_none())?;
        let def = &self.fleet.as_ref()?.data.parts()[&v.parts.get(part)?.part];
        def.flags.contains("CARGO").then_some((v, def))
    }

    pub(in crate::world) fn is_cargo_hold(&self, id: u32, part: usize) -> bool {
        self.cargo_part(id, part).is_some()
    }

    pub(in crate::world) fn hold_has(&self, id: u32, part: usize, item: u64) -> bool {
        self.cargo_part(id, part).is_some_and(|(v, _)| {
            let index = v.cargo.iter().position(|&other| other == item);
            index.is_some_and(|index| v.cargo_parts[index] == part)
        })
    }

    /// Cached membership and room for a single cargo hold during a bulk transfer.
    pub(in crate::world) fn hold_snapshot(&self, id: u32, part: usize) -> Option<HoldSnapshot> {
        let (v, def) = self.cargo_part(id, part)?;
        let working = v.parts[part].hp > 0;
        let mut used_ml = 0_u64;
        let mut members = BTreeSet::new();
        for (&item, &index) in v.cargo.iter().zip(&v.cargo_parts) {
            if index == part {
                used_ml += self.cargo_size(item).expect("stored item");
                members.insert(item);
            }
        }
        Some(HoldSnapshot {
            vehicle: id,
            part,
            epoch: self.cargo_epoch(),
            stamp: self.cargo_size_stamp(),
            working,
            capacity_ml: def.size_ml,
            used_ml,
            members,
        })
    }

    /// The free volume and the number of items of a hold, without the climate
    /// and the food of every other one. None if it is broken.
    pub(in crate::world) fn hold_room(&self, id: u32, part: usize) -> Option<(u64, usize)> {
        let (v, def) = self.cargo_part(id, part)?;
        if v.parts[part].hp == 0 {
            return None;
        }
        let items = v.cargo.iter().zip(&v.cargo_parts);
        let (used, count) = items.filter(|&(_, &index)| index == part).fold(
            (0_u64, 0),
            |(used, count), (&item, _)| {
                (
                    used + self.cargo_size(item).expect("stored item"),
                    count + 1,
                )
            },
        );
        Some((def.size_ml.saturating_sub(used), count))
    }

    pub fn cargo_holds(&self, id: u32) -> Vec<CargoHold<'_>> {
        let Some(v) = self
            .vehicle(id)
            .filter(|v| self.vehicle_refrigeration_enabled() && v.folded_item.is_none())
        else {
            return Vec::new();
        };
        let data = &self.fleet.as_ref().expect("fleet").data;
        let mut rows = BTreeMap::new();
        for (i, p) in v.parts.iter().enumerate() {
            let def = &data.parts()[&p.part];
            if !def.flags.contains("CARGO") {
                continue;
            }
            let cooling = def.cooler();
            let enabled = v.cooling_parts.contains(&i);
            rows.insert(
                i,
                CargoHold {
                    part: i,
                    name: &p.part,
                    cooling,
                    working: p.hp > 0,
                    enabled,
                    watts: cooling.map_or(0, |_| def.epower.unsigned_abs()),
                    capacity_ml: def.size_ml,
                    used_ml: 0,
                    temperature: self.compartment_temperature(v, i, enabled),
                    items: vec![],
                    food: BTreeMap::new(),
                },
            );
        }
        for (&id, index) in v.cargo.iter().zip(&v.cargo_parts) {
            let row = rows.get_mut(index).expect("validated cargo compartment");
            row.used_ml += self.cargo_size(id).expect("stored item");
            row.items.push(id);
            if let Some(food) = self.cargo_food(id, row.temperature) {
                row.food.insert(id, food);
            }
        }
        rows.into_values().collect()
    }

    /// BN put_into_vehicle_or_drop considers only cargo on the avatar's tile.
    pub(in crate::world) fn stow_native_supply(&mut self, id: u64, volume: u64) -> Result<bool> {
        let Some(v) = self.vehicle_at(self.player) else {
            return Ok(false);
        };
        let Some(hold) = self
            .cargo_holds(v.id)
            .into_iter()
            .find(|h| v.position(v.parts[h.part].offset) == Some(self.player) && h.fits(volume))
        else {
            return Ok(false);
        };
        let (vehicle, part) = (v.id, hold.part);
        self.store_cargo(id)?;
        let v = self.vehicle_mut(vehicle);
        v.cargo.push(id);
        v.cargo_parts.push(part);
        Ok(true)
    }

    /// Stow an item of a map or the bag in a cargo part.
    pub(in crate::world) fn put_in_hold(
        &mut self,
        id: u64,
        vehicle: u32,
        part: usize,
    ) -> Result<()> {
        self.store_cargo(id)?;
        self.list_in_hold(id, vehicle, part);
        Ok(())
    }

    /// Give a stored item its place in a cargo part.
    pub(in crate::world) fn list_in_hold(&mut self, id: u64, vehicle: u32, part: usize) {
        let ages = self
            .items
            .cargo
            .get(&id)
            .map_or(true, |batch| self.food_in(id, batch));
        let before = self.cargo_epoch();
        let v = self.vehicle_mut(vehicle);
        v.cargo.push(id);
        v.cargo_parts.push(part);
        if !ages {
            let after = self.cargo_epoch();
            self.items.keep_cargo_epoch(before, after);
        }
    }

    /// Take an item off the lists of its hold. It stays stored until it is
    /// listed again or put down.
    pub(in crate::world) fn take_from_hold(&mut self, id: u64, vehicle: u32) -> Result<()> {
        let ages = self
            .items
            .cargo
            .get(&id)
            .map_or(true, |batch| self.food_in(id, batch));
        let before = self.cargo_epoch();
        let v = self.vehicle_mut(vehicle);
        let index = v.cargo.iter().position(|&item| item == id);
        let index = index.context("missing cargo")?;
        v.cargo.remove(index);
        v.cargo_parts.remove(index);
        if !ages {
            let after = self.cargo_epoch();
            self.items.keep_cargo_epoch(before, after);
        }
        Ok(())
    }

    pub(super) fn cargo_destination(
        &self,
        id: u32,
        item: u64,
        part: Option<usize>,
    ) -> Result<usize> {
        let size = self.cargo_size(item).context("missing cargo item")?;
        self.cargo_holds(id)
            .into_iter()
            .find(|h| part.map_or(true, |i| h.part == i) && h.fits(size))
            .map(|h| h.part)
            .context("no suitable cargo compartment")
    }

    pub(super) fn validate_compartments(&self, v: &Vehicle, data: &VehicleCatalog) -> Result<()> {
        if !self.vehicle_refrigeration_enabled() {
            ensure!(
                v.cargo_parts.is_empty() && v.cooling_parts.is_empty(),
                "unexpected compartment data"
            );
            return Ok(());
        }
        let powered = !v.cooling_parts.is_empty()
            && self.vehicle_network_charge_j(v.id).is_some_and(|j| j > 0);
        ensure!(
            v.cooling_parts.iter().all(|&i| {
                powered
                    && v.folded_item.is_none()
                    && v.parts.get(i).is_some_and(|p| {
                        p.hp > 0
                            && data.parts()[&p.part]
                                .cooler_for(self.tank_liquids_enabled())
                                .is_some()
                    })
            }),
            "invalid active vehicle cooler"
        );
        ensure!(
            v.cargo_parts.len() == v.cargo.len(),
            "missing cargo compartment"
        );
        let mut used = vec![0u64; v.parts.len()];
        for (&id, &i) in v.cargo.iter().zip(&v.cargo_parts) {
            let mount = v.parts.get(i).context("invalid cargo mount")?;
            let def = &data.parts()[&mount.part];
            let size = self.cargo_size(id).context("missing stored item")?;
            used[i] = used[i].checked_add(size).context("cargo volume overflow")?;
            ensure!(
                def.flags.contains("CARGO") && used[i] <= def.size_ml,
                "invalid compartment capacity"
            );
        }
        Ok(())
    }
}

/// An individual switch can control a cargo compartment or a liquid tank.
/// Keep the physical part index even when an appliance breaks.
#[derive(Clone, Copy, Debug, Serialize)]
pub struct CoolingUnit<'a> {
    pub part: usize,
    pub name: &'a str,
    pub cooling: Cooling,
    pub working: bool,
    pub enabled: bool,
    pub watts: u32,
    pub temperature: FoodTemperature,
}

impl World<'_> {
    /// Return switches in mount order without treating a tank as cargo space.
    pub fn vehicle_coolers(&self, id: u32) -> Vec<CoolingUnit<'_>> {
        let Some(v) = self
            .vehicle(id)
            .filter(|v| self.vehicle_refrigeration_enabled() && v.folded_item.is_none())
        else {
            return Vec::new();
        };
        let data = &self.fleet.as_ref().expect("fleet").data;
        let tanks = self.tank_liquids_enabled();
        v.parts
            .iter()
            .enumerate()
            .filter_map(|(part, mount)| {
                let def = &data.parts()[&mount.part];
                let cooling = def.cooler_for(tanks)?;
                let enabled = v.cooling_parts.contains(&part);
                Some(CoolingUnit {
                    part,
                    name: &mount.part,
                    cooling,
                    working: mount.hp > 0,
                    enabled,
                    watts: def.epower.unsigned_abs(),
                    temperature: self.compartment_temperature(v, part, enabled),
                })
            })
            .collect()
    }
}
