//! Electrical connections between parked vehicles. A cable carries current
//! both ways. Draw from (or charge) the local battery first, then visit each
//! remote chassis once in order of attachment, breadth first.
use super::{
    grid::{Pool, Step, Store},
    refrigeration::Blackouts,
    systems::Systems,
    Fleet, State, Vehicle, World,
};
use crate::{world::settlement::Circuits, MOVES_PER_TURN};
use anyhow::{ensure, Context, Result};
use std::collections::BTreeSet;

/// Both directions use joules. Only transfers to handheld cells must round
/// down to whole kJ, and only after adding the entire network's reserves.
#[derive(Clone, Copy)]
enum Flow<'a> {
    Draw,
    Store(&'a [u64]),
}

impl Flow<'_> {
    fn available(self, v: &Vehicle) -> u64 {
        match self {
            Self::Draw => v.battery_j,
            Self::Store(capacities) => capacities[v.id as usize - 1].saturating_sub(v.battery_j),
        }
    }

    fn apply(self, vehicles: &mut [Vehicle], order: &[u32], mut joules: u64) -> u64 {
        for &id in order {
            if joules == 0 {
                break;
            }
            let v = &mut vehicles[id as usize - 1];
            let amount = joules.min(self.available(v));
            match self {
                Self::Draw => v.battery_j -= amount,
                Self::Store(_) => v.battery_j += amount,
            }
            joules -= amount;
        }
        joules
    }
}

impl State {
    /// Check only after validating identities and both cable endpoints.
    pub(super) fn supplied(&self, v: &Vehicle) -> bool {
        v.battery_j != 0
            || self
                .cables
                .as_ref()
                .and_then(|c| c.members(v.id))
                .is_some_and(|members| {
                    members
                        .iter()
                        .any(|&id| self.vehicles[id as usize - 1].battery_j > 0)
                })
    }

    fn reserve(&self, order: &[u32], flow: Flow<'_>) -> u64 {
        order
            .iter()
            .map(|&id| flow.available(&self.vehicles[id as usize - 1]))
            .fold(0, u64::saturating_add)
    }
}

impl World<'_> {
    /// Draw starter energy: own batteries first, then cabled vehicles in
    /// order. Returns the amount that could not be supplied.
    pub(super) fn draw_vehicle_power(&mut self, id: u32, joules: u64) -> u64 {
        let Some(fleet) = self.fleet.as_mut() else {
            return joules;
        };
        let order = fleet.state.power_order(id);
        Flow::Draw.apply(&mut fleet.state.vehicles, &order, joules)
    }

    /// Total energy reachable from this vehicle, including fractional kJ.
    pub fn vehicle_network_charge_j(&self, id: u32) -> Option<u64> {
        let v = self.vehicle(id).filter(|v| v.folded_item.is_none())?;
        let state = &self.fleet.as_ref()?.state;
        if let Some(joules) = self.linked_charge_j(state, id) {
            return Some(joules);
        }
        Some(
            state
                .cables
                .as_ref()
                .and_then(|c| c.members(id))
                .map_or(v.battery_j, |members| state.reserve(members, Flow::Draw)),
        )
    }

    /// Called after a cable, battery or mount changes outside the clock.
    /// A disconnected appliance never switches itself back on.
    pub(in crate::world) fn reconcile_vehicle_power(&mut self) {
        // Asked first: a grid cable reaches batteries outside the fleet.
        let supplied = self.fleet.as_ref().map_or_else(Vec::new, |f| {
            f.state
                .vehicles
                .iter()
                .map(|v| self.vehicle_supplied(&f.state, v))
                .collect()
        });
        let Some(fleet) = self.fleet.as_mut() else {
            return;
        };
        let systems = Systems::of(self.wave);
        let mut darkened = false;
        for (v, powered) in fleet.state.vehicles.iter_mut().zip(supplied) {
            let running = systems.load(v, &fleet.data) > 0;
            if !v.lights_on && v.cooling_parts.is_empty() && !running {
                continue;
            }
            v.cooling_parts
                .retain(|&part| powered && v.parts[part].hp > 0);
            if v.lights_on && (!powered || v.lamp_watts(&fleet.data) == 0) {
                v.lights_on = false;
                darkened = true;
            }
            if running && !powered {
                systems.dark(v);
                darkened = true;
            }
        }
        if darkened {
            self.refresh_vehicle_sight();
        }
    }

    /// Take joules from the batteries that this vehicle can reach, and
    /// return what they could not give.
    pub(in crate::world) fn draw_vehicle_power(&mut self, id: u32, joules: u64) -> u64 {
        let Some(fleet) = self.fleet.as_mut() else {
            return joules;
        };
        let order = fleet.state.power_order(id);
        let missing = Flow::Draw.apply(&mut fleet.state.vehicles, &order, joules);
        self.reconcile_vehicle_power();
        missing
    }

    pub(super) fn transfer_vehicle_power(
        &mut self,
        id: u32,
        item: u64,
        amount: u32,
        charge_cell: bool,
    ) -> Result<u32> {
        if let Some(n) = self.linked_cell_transfer(id, item, amount, charge_cell)? {
            return Ok(n);
        }
        let cell = self.battery(item).context("not a battery")?;
        let fleet = self.fleet.as_ref().context("vehicles disabled")?;
        let order = fleet.state.power_order(id);
        let mut capacities = Vec::new();
        let (flow, limit) = if charge_cell {
            (Flow::Draw, cell.capacity - cell.charges)
        } else {
            fleet.capacities(self, &order, &mut capacities);
            (Flow::Store(&capacities), cell.charges)
        };
        let n = u64::from(amount.min(limit)).min(fleet.state.reserve(&order, flow) / 1000);
        ensure!(n > 0, "no transferable power");
        self.transfer_cell(item, n as u32, charge_cell)?;
        let state = &mut self.fleet.as_mut().expect("enabled").state;
        let rest = flow.apply(&mut state.vehicles, &order, n * 1000);
        ensure!(rest == 0, "vehicle power changed during transfer");
        Ok(n as u32)
    }
}

struct Accessory {
    order: Vec<u32>,
    watts: u64,
}

/// A chassis with solar panels, with a source of some system, or with both.
struct Generator {
    vehicle: u32,
    order: Vec<u32>,
    panels: u64,
}

impl Fleet {
    /// Each fill visits only its connected vehicles. A draw needs no
    /// capacity lookup, even if other zones have thousands of parked cars.
    fn capacities(&self, world: &World<'_>, members: &[u32], result: &mut Vec<u64>) {
        result.resize(self.state.vehicles.len(), 0);
        for &id in members {
            let i = id as usize - 1;
            result[i] = self.state.vehicles[i].capacity(&self.data, world.map.catalog());
        }
    }

    /// Resolve each connected component independently. Keep stable fleet
    /// order for simultaneous loads (BN uses vehicle pointer order). Drain
    /// before solar charging so a depleted fridge stays off after sunrise.
    pub(super) fn advance_networks(
        &mut self,
        world: &World<'_>,
        start: u64,
        end: u64,
        blackouts: &mut Blackouts,
        linked: &BTreeSet<u32>,
    ) -> bool {
        let Some(cables) = self.state.cables.as_ref().filter(|_| start < end) else {
            return false;
        };
        let systems = world.systems();
        let generators = world.in_wave(crate::world::gates::VEH_GENERATORS);
        let mut darkened = false;
        let mut capacities = Vec::new();
        let second = u64::from(MOVES_PER_TURN);
        for component in cables.components() {
            if component.iter().any(|id| linked.contains(id)) {
                continue;
            }
            let mut loads = Vec::new();
            let mut panels = Vec::new();
            for &id in component {
                let v = &self.state.vehicles[id as usize - 1];
                let watts = v.accessory_watts(&self.data, systems);
                if watts > 0 {
                    loads.push(Accessory {
                        order: self.state.power_order(id),
                        watts,
                    });
                }
                let watts = v.panel_watts(world, &self.data);
                let supply = systems.supply(world, v, &self.data, start / 60 * 60);
                if watts > 0 || supply.is_some() {
                    panels.push(Generator {
                        vehicle: id,
                        order: self.state.power_order(id),
                        panels: watts,
                    });
                }
            }
            let reactors = component
                .iter()
                .copied()
                .filter(|&id| {
                    let v = &self.state.vehicles[id as usize - 1];
                    generators && super::generators::running(v, &self.data)
                })
                .collect::<Vec<_>>();
            if !panels.is_empty() || !reactors.is_empty() {
                self.capacities(world, component, &mut capacities);
            }
            let mut time = start;
            while time < end && !(loads.is_empty() && panels.is_empty() && reactors.is_empty()) {
                let minute = time / 60 * 60;
                let next = if panels.is_empty() {
                    end
                } else {
                    end.min(minute + 60)
                };
                let scale = if panels.is_empty() {
                    0.0
                } else {
                    f64::from(self.calendar.at(minute * second).solar_light)
                };
                let given = panels
                    .iter()
                    .map(|p| {
                        let v = &self.state.vehicles[p.vehicle as usize - 1];
                        let supply = systems.supply(world, v, &self.data, minute);
                        ((p.panels as f64 * scale / 100.).round() as u64)
                            .saturating_add(supply.unwrap_or(0))
                    })
                    .collect::<Vec<_>>();
                let mut reserve = self.state.reserve(component, Flow::Draw);
                let generation = given.iter().any(|&w| w > 0);
                if !generation && loads.is_empty() && reactors.is_empty() {
                    time = next;
                    continue;
                }
                while time < next {
                    // With a single source or load, bulk work gives exactly
                    // the same battery order and cutoff as individual ticks.
                    let span = if !reactors.is_empty() {
                        1
                    } else if !generation && loads.len() == 1 {
                        (next - time).min(reserve.div_ceil(loads[0].watts).max(1))
                    } else if loads.is_empty() && panels.len() <= 1 {
                        next - time
                    } else {
                        1
                    };
                    let mut short = 0_u64;
                    for load in &loads {
                        let draw = load.watts.saturating_mul(span);
                        short = short.saturating_add(Flow::Draw.apply(
                            &mut self.state.vehicles,
                            &load.order,
                            draw,
                        ));
                        reserve = reserve.saturating_sub(draw);
                    }
                    time += span;
                    // A reactor first covers what the batteries could not.
                    let mut made = 0_u64;
                    for &id in &reactors {
                        let missing = component.iter().fold(short, |sum, &other| {
                            let v = &self.state.vehicles[other as usize - 1];
                            sum.saturating_add(Flow::Store(&capacities).available(v))
                        });
                        let v = &mut self.state.vehicles[id as usize - 1];
                        let given = super::generators::react(v, &self.data, missing);
                        made = made.saturating_add(given);
                        let order = self.state.power_order(id);
                        let charge = given.saturating_sub(short);
                        let left = Flow::Store(&capacities).apply(
                            &mut self.state.vehicles,
                            &order,
                            charge,
                        );
                        reserve = reserve.saturating_add(charge - left);
                    }
                    if reserve == 0 && !loads.is_empty() && (made == 0 || made < short) {
                        for &id in component {
                            let v = &mut self.state.vehicles[id as usize - 1];
                            darkened |= v.lights_on;
                            v.lights_on = false;
                            systems.dark(v);
                            if !v.cooling_parts.is_empty() {
                                blackouts.insert(
                                    id,
                                    (time * second, std::mem::take(&mut v.cooling_parts)),
                                );
                            }
                        }
                        loads.clear();
                    }
                    for (panel, &watts) in panels.iter().zip(&given) {
                        let charge = watts.saturating_mul(span);
                        let left = Flow::Store(&capacities).apply(
                            &mut self.state.vehicles,
                            &panel.order,
                            charge,
                        );
                        reserve = reserve.saturating_add(charge - left);
                    }
                    if !generation && loads.is_empty() && reactors.is_empty() {
                        break;
                    }
                }
                time = next;
            }
        }
        darkened
    }
}

impl Fleet {
    /// Vehicles with a grid cable, and all that their walks reach, run
    /// together second by second: they share the batteries of the grids.
    /// Returns those vehicles, the changed banks and whether sight changed.
    pub(super) fn advance_grid_vehicles(
        &mut self,
        world: &World<'_>,
        start: u64,
        end: u64,
        blackouts: &mut Blackouts,
    ) -> (BTreeSet<u32>, Option<Circuits>, bool) {
        let mut members = BTreeSet::new();
        let mut darkened = false;
        if self
            .state
            .cables
            .as_ref()
            .map_or(true, |c| c.grid.is_empty())
        {
            return (members, None, darkened);
        }
        let links = world.resolve_links(&self.state);
        for id in links.cabled() {
            for (store, _) in links.walk(Store::Vehicle(id)) {
                if let Store::Vehicle(id) = store {
                    members.insert(id);
                    members.extend(self.state.power_order(id));
                }
            }
        }
        if start >= end || members.is_empty() {
            return (members, None, darkened);
        }
        let systems = world.systems();
        let second = u64::from(MOVES_PER_TURN);
        let mut capacities = vec![0; self.state.vehicles.len()];
        let mut loads = Vec::<(u32, Vec<Step>, u64)>::new();
        let mut panels = Vec::<(u32, Vec<Step>, u64)>::new();
        let generators = world.in_wave(crate::world::gates::VEH_GENERATORS);
        let mut reactors = Vec::<(u32, Vec<Step>)>::new();
        for &id in &members {
            let v = &self.state.vehicles[id as usize - 1];
            capacities[id as usize - 1] = v.capacity(&self.data, world.map.catalog());
            let order = links.walk(Store::Vehicle(id));
            let watts = v.accessory_watts(&self.data, systems);
            if watts > 0 {
                loads.push((id, order.clone(), watts));
            }
            let watts = v.panel_watts(world, &self.data);
            if watts > 0
                || systems
                    .supply(world, v, &self.data, start / 60 * 60)
                    .is_some()
            {
                panels.push((id, order.clone(), watts));
            }
            if generators && super::generators::running(v, &self.data) {
                reactors.push((id, order));
            }
        }
        if loads.is_empty() && panels.is_empty() && reactors.is_empty() {
            return (members, None, darkened);
        }
        let mut banks = world.circuits(start * second);
        let cables = self.state.cables.as_mut().expect("checked");
        let mut time = start;
        while time < end {
            let minute = time / 60 * 60;
            let next = end.min(minute + 60);
            let scale = if panels.is_empty() {
                0.0
            } else {
                f64::from(self.calendar.at(minute * second).solar_light)
            };
            let given = panels
                .iter()
                .map(|(id, _, watts)| {
                    let v = &self.state.vehicles[*id as usize - 1];
                    let supply = systems.supply(world, v, &self.data, minute);
                    ((*watts as f64 * scale / 100.).round() as u64)
                        .saturating_add(supply.unwrap_or(0))
                })
                .collect::<Vec<_>>();
            while time < next {
                let mut pool = Pool {
                    vehicles: &mut self.state.vehicles,
                    capacities: &capacities,
                    banks: &mut banks,
                    cables: &mut cables.grid,
                };
                let mut unpaid = loads
                    .iter()
                    .map(|(id, order, watts)| (*id, pool.draw(order, *watts)))
                    .collect::<Vec<_>>();
                time += 1;
                // A reactor covers what the batteries of its vehicles and
                // grids could not pay, and then fills all of them.
                let mut fed = BTreeSet::new();
                for (reactor, order) in &reactors {
                    let near = |id| order.iter().any(|&(at, _)| at == Store::Vehicle(id));
                    let mut short = unpaid
                        .iter_mut()
                        .filter(|(id, _)| near(*id))
                        .collect::<Vec<_>>();
                    let missing = short
                        .iter()
                        .fold(pool.room(order), |sum, (_, n)| sum.saturating_add(*n));
                    let v = &mut pool.vehicles[*reactor as usize - 1];
                    let mut made = super::generators::react(v, &self.data, missing);
                    if made == 0 {
                        continue;
                    }
                    for (id, joules) in &mut short {
                        let paid = made.min(*joules);
                        *joules -= paid;
                        made -= paid;
                        if *joules == 0 {
                            fed.insert(*id);
                        }
                    }
                    pool.store(order, made);
                }
                loads.retain(|(id, order, _)| {
                    if fed.contains(id) || pool.reach(order) > 0 {
                        return true;
                    }
                    let v = &mut pool.vehicles[*id as usize - 1];
                    darkened |= v.lights_on;
                    v.lights_on = false;
                    systems.dark(v);
                    if !v.cooling_parts.is_empty() {
                        blackouts
                            .insert(*id, (time * second, std::mem::take(&mut v.cooling_parts)));
                    }
                    false
                });
                for ((_, order, _), &watts) in panels.iter().zip(&given) {
                    pool.store(order, watts);
                }
            }
        }
        (members, Some(banks), darkened)
    }
}
