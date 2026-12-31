//! BN's `vehicle::init_state` for a vehicle that mapgen makes: the fuel in its stores and the
//! damage of its parts. A part's health lives in the damage of its base item, so losses go
//! through that damage. Locks are not kept.

use super::super::{data::VehicleCatalog, decks::Finish, PartDefinition, Vehicle};
use crate::{random::Random, Catalog, Point};

/// A vehicle while it is being made. Every part keeps its own damage and charge until it
/// stands, so that a part that is removed takes its charge with it.
#[derive(Clone, Debug)]
pub(in crate::world) struct Draft {
    pub vehicle: Vehicle,
    /// One for each part.
    pub(super) wear: Vec<Wear>,
    /// The part that holds each item of `vehicle.cargo`, also in a game that
    /// does not keep compartments.
    pub(super) held: Vec<usize>,
    /// Cargo of removed parts, with the square where BN throws it.
    pub(super) spilled: Vec<(Point, u64)>,
    /// Lock already rolled by `Condition` (`place/notes.rs`).
    pub(super) locked: Option<bool>,
    /// Status from `place_vehicles` when `Condition` was not rolled.
    pub(super) status: Option<i64>,
    /// How the decks above this one are made.
    pub(super) finish: Finish,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Wear {
    /// Damage of the base item, from 0 to `max`.
    pub damage: u32,
    pub max: u32,
    pub battery_j: u64,
}

fn battery_kj(items: &Catalog, def: &PartDefinition) -> u32 {
    items
        .item_definition(&def.item)
        .and_then(|item| item.battery)
        .map_or(0, |b| b.capacity)
}

fn max_damage(items: &Catalog, def: &PartDefinition) -> u32 {
    let steps = items.item_definition(&def.item).map_or(4, |d| d.max_damage);
    steps.saturating_mul(1000).max(1)
}

impl Draft {
    /// Take a finished vehicle apart again: damage from the health, and the charge spread over
    /// the working batteries by their capacity, the rest into the first.
    pub fn of(vehicle: Vehicle, data: &VehicleCatalog, items: &Catalog) -> Self {
        let capacity = vehicle.capacity(data, items);
        let total = vehicle.battery_j.min(capacity);
        let mut wear: Vec<Wear> = vehicle
            .parts
            .iter()
            .map(|part| {
                let def = &data.parts()[&part.part];
                let max = max_damage(items, def);
                let durability = u64::from(def.durability.max(1));
                let health = u64::from(part.hp).min(durability);
                let damage = u64::from(max) - u64::from(max) * health / durability;
                let own = if part.hp > 0 {
                    u64::from(battery_kj(items, def)) * 1000
                } else {
                    0
                };
                Wear {
                    damage: damage as u32,
                    max,
                    battery_j: if capacity == 0 {
                        0
                    } else {
                        (u128::from(total) * u128::from(own) / u128::from(capacity)) as u64
                    },
                }
            })
            .collect();
        let rest = total - wear.iter().map(|w| w.battery_j).sum::<u64>();
        if let Some(first) = wear.iter_mut().find(|w| w.battery_j > 0) {
            first.battery_j += rest;
        }
        Self {
            vehicle,
            wear,
            held: vec![],
            spilled: vec![],
            locked: None,
            status: None,
            finish: Finish::Worn { fuel: 0, wear: 100 },
        }
    }

    /// The vehicle with `battery_j` as the sum over its batteries.
    pub fn finish(mut self) -> Vehicle {
        self.vehicle.battery_j = self.wear.iter().map(|w| w.battery_j).sum();
        self.vehicle
    }

    /// A broken part holds nothing.
    fn empty(&mut self, i: usize) {
        let part = &mut self.vehicle.parts[i];
        if part.hp == 0 {
            part.charges = 0;
            part.liquid = None;
            self.wear[i].battery_j = 0;
        }
    }

    fn sync(&mut self, i: usize, durability: u16) {
        let Wear { damage, max, .. } = self.wear[i];
        let lost = u64::from(durability) * u64::from(damage) / u64::from(max);
        self.vehicle.parts[i].hp = if damage >= max {
            0
        } else {
            durability - lost as u16
        };
        self.empty(i);
    }

    /// BN `set_hp`.
    pub(super) fn set_health(&mut self, i: usize, durability: u16, health: u32) {
        let max = self.wear[i].max;
        let part = u64::from(max) * u64::from(health.min(u32::from(durability)))
            / u64::from(durability.max(1));
        self.wear[i].damage = max - part as u32;
        self.sync(i, durability);
    }

    /// BN `mod_hp` with a loss of health.
    pub(super) fn hurt(&mut self, i: usize, durability: u16, loss: u32) {
        let Wear { damage, max, .. } = self.wear[i];
        let more = u64::from(max) * u64::from(loss) / u64::from(durability.max(1));
        self.wear[i].damage = (u64::from(damage) + more).min(u64::from(max)) as u32;
        self.sync(i, durability);
    }
}

impl Draft {
    /// BN `init_state`: an engine of a used vehicle gets faults of its item,
    /// always when the roll destroyed the engine and otherwise in one of three.
    /// The dice are separate, so that the rest of the vehicle stays as it was.
    pub(super) fn add_engine_faults(
        &mut self,
        destroyed: bool,
        data: &VehicleCatalog,
        items: &Catalog,
        rolls: &mut Random,
    ) {
        for part in &mut self.vehicle.parts {
            let def = &data.parts()[&part.part];
            if !def.flags.contains("ENGINE") {
                continue;
            }
            let Some(item) = items.item_definition(&def.item) else {
                continue;
            };
            let possible: Vec<&str> = item
                .faults
                .iter()
                .map(String::as_str)
                .filter(|&id| super::super::faults::engine_fault(id).is_some())
                .collect();
            if possible.is_empty() || !(destroyed || one_in(rolls, 3)) {
                continue;
            }
            loop {
                let fault = possible[rolls.below(possible.len() as u64) as usize];
                part.systems.faults.insert(fault.to_owned());
                if !one_in(rolls, 3) {
                    break;
                }
            }
        }
    }
}

/// What BN decides once for a new vehicle.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(in crate::world) struct Condition {
    /// Percent of the stores. The bonus of status 1 can carry it above 100.
    pub fuel: i32,
    status: i32,
    seats: bool,
    controls: bool,
    tank: bool,
    engine: bool,
    tires: bool,
    alarm: bool,
    pub locked: bool,
}

/// BN `rng(a, b)`.
fn rng(rolls: &mut Random, a: i32, b: i32) -> i32 {
    a + rolls.below((b - a) as u64 + 1) as i32
}

fn one_in(rolls: &mut Random, n: u64) -> bool {
    rolls.below(n) == 0
}

impl Condition {
    pub fn roll(fuel: i32, status: i32, rolls: &mut Random) -> Self {
        let mut c = Self {
            fuel: if fuel == -1 {
                rng(rolls, 1, 7)
            } else {
                fuel.clamp(0, 100)
            },
            status,
            ..Self::default()
        };
        // The lock decides which damage a lightly damaged vehicle can have.
        if status == 0 {
            c.locked = true;
        } else if status == -1 {
            c.locked = rng(rolls, 1, 100) <= 67;
            if one_in(rolls, 6) && c.locked {
                if one_in(rolls, 3) {
                    c.tank = true;
                } else if one_in(rolls, 2) {
                    c.engine = true;
                } else {
                    c.tires = true;
                }
            }
        } else if status == 1 {
            c.seats = rng(rolls, 1, 100) <= 5;
            c.controls = rng(rolls, 1, 100) <= 10;
            c.tank = rng(rolls, 1, 100) <= 8;
            c.engine = rng(rolls, 1, 100) <= 6;
            c.tires = rng(rolls, 1, 100) <= 37;
            // The lock of a disabled vehicle.
            c.locked = rng(rolls, 1, 100) <= 34;
            if c.engine {
                c.fuel += rng(rolls, 3, 12);
            }
            if c.controls {
                c.fuel += rng(rolls, 0, 7);
            }
            if c.tires {
                c.fuel += rng(rolls, 0, 18);
            }
        }
        c.alarm = !one_in(rolls, 3);
        c
    }

    /// The same condition for a deck above, with rolls of its own.
    pub(in super::super) fn finish_deck(
        &self,
        deck: Vehicle,
        data: &VehicleCatalog,
        items: &Catalog,
        seed: u64,
    ) -> Vehicle {
        let mut draft = Draft::of(deck, data, items);
        self.apply(&mut draft, data, items, &mut Random(seed));
        draft.finish()
    }

    /// Whether the vehicle is used and BN marked its engine as destroyed.
    pub(super) fn engine_wear(&self) -> Option<bool> {
        (self.status != 0).then_some(self.engine)
    }

    /// Fill the stores and damage the parts, in the order of the parts.
    pub fn apply(&self, v: &mut Draft, data: &VehicleCatalog, items: &Catalog, rolls: &mut Random) {
        let rate = crate::mapgen::spawn_rates::fuel_rate(items);
        let damage = crate::mapgen::spawn_rates::vehicle_rate(items, "VEHICLE_DAMAGE");
        // Of 4d8, BN breaks a part up to `broken` and leaves it whole from `unhurt` on.
        let (broken, unhurt) = ((8.0 * damage) as u32, (20.0 * damage) as u32);
        let has = |i: usize, v: &Draft, flag: &str| {
            data.parts()[&v.vehicle.parts[i].part].flags.contains(flag)
        };
        let wheels: Vec<usize> = (0..v.vehicle.parts.len())
            .filter(|&i| has(i, v, "WHEEL"))
            .collect();
        for i in 0..v.vehicle.parts.len() {
            let def = &data.parts()[&v.vehicle.parts[i].part];
            let battery = battery_kj(items, def);
            if battery > 0 {
                v.wear[i].battery_j = u64::from(battery_charge(battery, self.fuel, rolls)) * 1000;
            }
            if def.flags.contains("FLUIDTANK") {
                if let Some(fuel) = v.vehicle.parts[i].fuel.clone() {
                    let cap = super::super::tank_capacity(items, def, &fuel);
                    let size = items
                        .item_definition(&def.item)
                        .and_then(|d| d.container)
                        .map_or(0, |c| c.capacity_ml);
                    let stack = items.item_definition(&fuel).map_or(1, |d| d.stack_size);
                    let units = tank_charge(size, stack, self.fuel, rate, rolls);
                    v.vehicle.parts[i].charges = units.min(cap);
                }
            } else if let Some(fuel) = v.vehicle.parts[i].fuel.clone() {
                let cap = super::super::bunker_capacity(items, data, def, &fuel);
                if cap > 0 {
                    v.vehicle.parts[i].charges = bunker_charge(cap, self.fuel, rate, rolls);
                }
            }
            let durability = def.durability;
            if self.status == 0 {
                v.set_health(i, durability, u32::from(durability));
                continue;
            }
            let roll: u32 = (0..4).map(|_| 1 + rolls.below(8) as u32).sum();
            let health = if roll >= unhurt {
                u32::from(durability)
            } else if roll <= broken {
                0
            } else {
                (roll - broken) * u32::from(durability) / (unhurt - broken)
            };
            v.set_health(i, durability, health);
            if def.flags.contains("ENGINE") {
                let faults = items
                    .item_definition(&def.item)
                    .is_some_and(|d| !d.faults.is_empty());
                if self.engine && !faults {
                    v.set_health(i, durability, 0);
                }
            } else if self.seats && (has(i, v, "SEAT") || has(i, v, "SEATBELT"))
                || self.controls && (has(i, v, "CONTROLS") || has(i, v, "SECURITY"))
                || self.alarm && has(i, v, "SECURITY")
            {
                v.set_health(i, durability, 0);
            }
            if self.tank && (def.flags.contains("FLUIDTANK") || battery > 0) {
                v.set_health(i, durability, 0);
            }
            if def.flags.contains("SOLAR_PANEL") && one_in(rolls, 4) {
                v.set_health(i, durability, 0);
            }
            if def.flags.contains("WINDSHIELD") && one_in(rolls, 20) {
                v.set_health(i, durability, 0);
            }
            if !self.tires && !wheels.is_empty() && one_in(rolls, 20) {
                break_wheel(v, data, &wheels, rolls);
            }
        }
        // BN tries once for each wheel while the wheels are valid. Its test looks only at the
        // mounts, so it never changes. CRT leaves out BN's balance test: one wheel is enough
        // only if it is stable and the vehicle is small.
        let frames = v
            .vehicle
            .parts
            .iter()
            .filter(|p| data.parts()[&p.part].location == "structure")
            .count();
        let valid = match wheels.as_slice() {
            [] => false,
            [only] => has(*only, v, "STABLE") && frames <= 3,
            _ => true,
        };
        if self.tires && valid {
            for _ in 0..wheels.len() {
                break_wheel(v, data, &wheels, rolls);
            }
        }
        // A part that broke later holds nothing.
        for i in 0..v.vehicle.parts.len() {
            v.empty(i);
        }
    }
}

fn break_wheel(v: &mut Draft, data: &VehicleCatalog, wheels: &[usize], rolls: &mut Random) {
    let i = wheels[rolls.below(wheels.len() as u64) as usize];
    let durability = data.parts()[&v.vehicle.parts[i].part].durability;
    v.set_health(i, durability, 0);
}

/// The reactors of BN `init_state`: one in four starts switched on, and the
/// fuel follows the rolls of a battery. A broken one holds nothing.
pub(super) fn fill_reactors(
    v: &mut Vehicle,
    fuel_pct: i32,
    data: &VehicleCatalog,
    items: &Catalog,
    rolls: &mut Random,
) {
    for part in &mut v.parts {
        let def = &data.parts()[&part.part];
        let room = super::super::generators::capacity(items, def);
        let Some(fuel) = def.fuels.first().filter(|_| room > 0) else {
            continue;
        };
        part.systems.generator.on = one_in(rolls, 4);
        let charges = if part.hp == 0 {
            0
        } else {
            battery_charge(room, fuel_pct, rolls)
        };
        part.fuel = (charges > 0).then(|| fuel.clone());
        part.charges = charges;
    }
}

/// Whole kJ in one battery. BN reads a negative amount as a full one.
fn battery_charge(capacity_kj: u32, pct: i32, rolls: &mut Random) -> u32 {
    let capacity = i64::from(capacity_kj);
    let pct = i64::from(pct);
    let amount = if pct == 100 {
        capacity
    } else if one_in(rolls, 2) && pct > 0 {
        capacity * (pct + i64::from(rng(rolls, 0, 10))) / 100
    } else if one_in(rolls, 2) && pct > 0 {
        capacity * (pct - i64::from(rng(rolls, 0, 10))) / 100
    } else {
        capacity * pct / 100
    };
    if amount < 0 {
        capacity_kj
    } else {
        amount.min(capacity) as u32
    }
}

/// Units in a tank before damage. BN divides by 250 ml, whatever the liquid's volume is.
fn tank_charge(capacity_ml: u64, stack_size: u32, pct: i32, rate: f64, rolls: &mut Random) -> u32 {
    let stack = u64::from(stack_size.max(1));
    let units = u128::from(capacity_ml) * u128::from(u32::try_from(pct).unwrap_or(0)) / 100
        * u128::from(stack)
        / 250;
    let units = u64::try_from(units).unwrap_or(u64::MAX);
    let units = if rate < 1.0 {
        if rolls.uniform() < rate {
            units
        } else {
            0
        }
    } else {
        ((units as f64 * rate) as u64).min(capacity_ml)
    };
    // `ammo_set` cuts at the capacity of the tank in units.
    let most = capacity_ml.checked_div(250 / stack).unwrap_or(u64::MAX);
    u32::try_from(units.min(most)).unwrap_or(u32::MAX)
}

/// Units in a solid-fuel bunker before damage (BN `init_state` for `is_fuel_store`).
fn bunker_charge(capacity: u32, pct: i32, rate: f64, rolls: &mut Random) -> u32 {
    let pct = u32::try_from(pct).unwrap_or(0);
    let units = u64::from(capacity) * u64::from(pct) / 100;
    let units = if rate < 1.0 {
        if rolls.uniform() < rate {
            units
        } else {
            0
        }
    } else {
        (units as f64 * rate) as u64
    };
    u32::try_from(units).unwrap_or(u32::MAX).min(capacity)
}

#[cfg(test)]
mod tests;
