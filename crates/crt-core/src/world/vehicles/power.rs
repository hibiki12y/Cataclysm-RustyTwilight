//! A vehicle battery charge is one kJ. Keep fractional charges in joules.
//! The drive consumes one simulated second of power per driving action.
use super::{tank_capacity, Vehicle, VehicleCatalog, World};
use crate::{overmap::LevelCoord, Catalog, MOVES_PER_TURN};
use anyhow::{ensure, Context, Result};

impl World<'_> {
    pub(in crate::world) fn engine_heater_on(&self, vehicle: &Vehicle) -> bool {
        vehicle.engine_on
            && self.fleet.as_ref().is_some_and(|fleet| {
                vehicle
                    .working(&fleet.data)
                    .any(|(_, d)| d.flags.contains("E_HEATER"))
            })
    }
}

pub(super) enum Source {
    Battery(u64),
    Liquid(String, u32),
    Pedals,
}
impl Vehicle {
    pub(super) fn capacity(&self, data: &VehicleCatalog, items: &Catalog) -> u64 {
        self.working(data)
            .filter_map(|(_, def)| items.item_definition(&def.item)?.battery)
            .map(|b| u64::from(b.capacity) * 1000)
            .sum()
    }
    pub(super) fn lamp_watts(&self, data: &VehicleCatalog) -> u64 {
        self.working(data)
            .filter(|(_, d)| d.epower < 0 && d.flags.iter().any(|f| f.ends_with("_LIGHT")))
            .map(|(_, d)| u64::from(d.epower.unsigned_abs()))
            .sum()
    }
    pub(super) fn source(&self, data: &VehicleCatalog, tile_cost: u16) -> Option<Source> {
        let mut pedals = None;
        for (_, engine) in self
            .working(data)
            .filter(|(_, d)| d.flags.contains("ENGINE") && d.power > 0)
        {
            // A road tile costs two. Increase demand on rough ground.
            let demand = u64::from(engine.consumption.max(1)) * u64::from(tile_cost.max(2)) / 2;
            for fuel in &engine.fuels {
                match fuel.as_str() {
                    "muscle" => pedals = Some(Source::Pedals),
                    "battery" if self.battery_j >= demand => return Some(Source::Battery(demand)),
                    "battery" => {}
                    _ => {
                        if let Some(&energy) = data.0.fuel_j.get(fuel) {
                            let charges = demand.div_ceil(u64::from(energy));
                            if self.fuel(fuel) >= charges {
                                return Some(Source::Liquid(fuel.clone(), charges as u32));
                            }
                        }
                    }
                }
            }
        }
        pedals
    }
    pub(super) fn run_engine(
        &mut self,
        world: &mut World<'_>,
        data: &VehicleCatalog,
        source: Source,
    ) -> Result<()> {
        match source {
            Source::Battery(joules) => {
                self.battery_j -= joules;
                return Ok(());
            }
            Source::Liquid(id, mut charges) => {
                for part in self
                    .parts
                    .iter_mut()
                    .filter(|p| p.hp > 0 && p.fuel.as_ref() == Some(&id))
                {
                    let n = charges.min(part.charges);
                    charges -= n;
                    part.charges -= n;
                    if charges == 0 {
                        break;
                    }
                }
            }
            Source::Pedals => {
                if let Some(s) = world.survivor.as_mut() {
                    let rules = world.map.catalog().stamina_rules();
                    let burn = s
                        .move_burn(MOVES_PER_TURN * 2, rules, false)
                        .saturating_add(rules.regen);
                    s.stamina = s.stamina.checked_sub(burn).context("too tired to pedal")?;
                }
            }
        }
        let alternator: u64 = self
            .working(data)
            .filter(|(_, d)| d.flags.contains("ALTERNATOR") && d.epower > 0)
            .map(|(_, d)| d.epower as u64)
            .sum();
        self.battery_j =
            (self.battery_j + alternator).min(self.capacity(data, world.map.catalog()));
        Ok(())
    }
    pub(super) fn refill(
        &mut self,
        world: &mut World<'_>,
        data: &VehicleCatalog,
        item: u64,
        amount: u16,
    ) -> Result<u32> {
        let liquid = world.contents(item).context("expected a filled vessel")?;
        let fuel = world.item_id(liquid.kind);
        ensure!(
            data.0.fuel_j.contains_key(fuel)
                && self
                    .working(data)
                    .any(|(_, d)| d.flags.contains("ENGINE") && d.fuels.iter().any(|f| f == fuel)),
            "incompatible engine fuel"
        );
        let wanted = u32::from(amount.min(liquid.charges));
        let mut left = wanted;
        for part in &mut self.parts {
            if left == 0 {
                break;
            }
            if part.hp == 0 || (part.charges != 0 && part.fuel.as_deref() != Some(fuel)) {
                continue;
            }
            let capacity = tank_capacity(world.map.catalog(), &data.parts()[&part.part], fuel);
            let transfer = left.min(capacity.saturating_sub(part.charges));
            if transfer > 0 {
                part.fuel = Some(fuel.into());
                part.charges += transfer;
                left -= transfer;
            }
        }
        ensure!(left < wanted, "no compatible tank space");
        world.drain_vessel(item, (wanted - left) as u16)?;
        Ok(wanted - left)
    }
    pub(super) fn transfer(
        &mut self,
        world: &mut World<'_>,
        data: &VehicleCatalog,
        item: u64,
        amount: u32,
        charge: bool,
    ) -> Result<u32> {
        let cell = world.battery(item).context("not a battery")?;
        let n = if charge {
            u64::from(amount.min(cell.capacity - cell.charges)).min(self.charge())
        } else {
            u64::from(amount.min(cell.charges))
                .min((self.capacity(data, world.map.catalog()) - self.battery_j) / 1000)
        };
        ensure!(n > 0, "no transferable power");
        world.transfer_cell(item, n as u32, charge)?;
        if charge {
            self.battery_j -= n * 1000;
        } else {
            self.battery_j += n * 1000;
        }
        Ok(n as u32)
    }
}

impl World<'_> {
    /// Sample irradiance on aligned minute boundaries and account for all
    /// completed seconds, including a partial first or last minute.
    pub(in crate::world) fn advance_vehicle_power(
        &mut self,
        start: u64,
    ) -> super::refrigeration::Blackouts {
        let mut blackouts = super::refrigeration::Blackouts::new();
        let Some(mut fleet) = self.fleet.take() else {
            return blackouts;
        };
        let second = u64::from(MOVES_PER_TURN);
        let end = self.elapsed_moves / second;
        let data = &fleet.data;
        let mut darkened = false;
        for v in &mut fleet.state.vehicles {
            if v.folded_item.is_some() {
                continue;
            }
            let mut time = start / second;
            if time >= end {
                break;
            }
            let mut load = v.cooling_watts(data) + if v.lights_on { v.lamp_watts(data) } else { 0 };
            let Some(map) = self.zone_map(&v.zone) else {
                continue;
            };
            let panels: u64 = if map.elevation() < 0
                || LevelCoord::from_zone_id(&v.zone).is_some_and(|c| c.z < 0)
            {
                0
            } else {
                v.working(data)
                    .filter(|(p, d)| {
                        d.flags.contains("SOLAR_PANEL")
                            && d.epower > 0
                            && v.position(p.offset)
                                .and_then(|p| map.at(p))
                                .is_some_and(|c| !c.terrain.flags.contains("INDOORS"))
                    })
                    .map(|(_, d)| d.epower as u64)
                    .sum()
            };
            if panels == 0 && load == 0 {
                continue;
            }
            let capacity = v.capacity(data, map.catalog());
            while time < end {
                let minute = time / 60 * 60;
                let next = if panels == 0 {
                    end
                } else {
                    end.min(minute + 60)
                };
                let power = if panels == 0 {
                    0
                } else {
                    (panels as f64 * f64::from(fleet.calendar.at(minute * second).solar_light)
                        / 100.)
                        .round() as u64
                };
                let span = next - time;
                if power >= load {
                    v.battery_j = v
                        .battery_j
                        .saturating_add((power - load).saturating_mul(span))
                        .min(capacity);
                } else {
                    let draw = load - power;
                    let lit = span.min(v.battery_j.div_ceil(draw));
                    v.battery_j = v.battery_j.saturating_sub(draw.saturating_mul(lit));
                    if v.battery_j == 0 {
                        darkened |= v.lights_on;
                        if !v.cooling_parts.is_empty() {
                            blackouts.insert(
                                v.id,
                                ((time + lit) * second, std::mem::take(&mut v.cooling_parts)),
                            );
                        }
                        v.lights_on = false;
                        load = 0;
                        v.battery_j = power.saturating_mul(span - lit).min(capacity);
                    }
                }
                time = next;
            }
        }
        self.fleet = Some(fleet);
        if darkened {
            self.refresh_vehicle_sight();
        }
        blackouts
    }

    /// Modern campaigns account for electricity alongside the food clock.
    /// Retain the historical order for older replays and clear dead riders
    /// after the other world effects have acted on this turn.
    pub(in crate::world) fn finish_vehicle_turn(&mut self, start: u64) {
        if !self.vehicle_refrigeration_enabled() {
            self.advance_vehicle_power(start);
        }
        if let Some(mut fleet) = self.fleet.take() {
            // Accessories can spend the last charge needed for motion
            // after the driving action paid for its own engine work.
            if fleet.state.refrigeration {
                for v in &mut fleet.state.vehicles {
                    if v.speed != 0 && v.source(&fleet.data, 2).is_none() {
                        v.speed = 0;
                        v.engine_on = false;
                    }
                }
            }
            fleet
                .state
                .passengers
                .retain(|&id, _| self.npc(id).is_some_and(|n| n.alive()));
            self.fleet = Some(fleet);
        }
    }
}
