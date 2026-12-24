//! Power cables between parked vehicles and imported power grids.
//!
//! BN keeps two directed relations. A cable part on a vehicle leads to the
//! grid at its target square. A grid connector keeps the pivot squares of
//! the vehicles that it feeds from and fills. Either can exist alone, so
//! reachability is a walk over stores and not a set of components.
#[cfg(test)]
mod tests;
use super::{refrigeration::Blackouts, Fleet, State, Vehicle, World};
use crate::{catalog::ActiveSpecial, world::settlement::Circuits, Point, MOVES_PER_TURN};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashSet};

/// An overmap tile; the root of a grid stands for the whole grid.
pub(in crate::world) type Node = [i32; 3];
/// An absolute BN map square.
type Abs = [i32; 3];

/// Vehicle to grid. One row per physical cable; the spool is its identity.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GridCable {
    pub vehicle: u32,
    pub mount: [i16; 2],
    pub target: Abs,
    pub item: u64,
    pub cable: String,
    /// How many vehicle cables of this vehicle stand before it in part order.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub rank: u16,
    /// What is left of the last kJ that the vehicle took from a grid, or
    /// what it has collected towards the next one, in joules.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub carry_j: u16,
}

fn is_zero(n: &u16) -> bool {
    *n == 0
}

/// Grid to vehicle: the saved list of one connector.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GridEntry {
    pub connector: Abs,
    pub vehicles: Vec<Abs>,
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(in crate::world) enum Store {
    Vehicle(u32),
    Grid(Node),
}

/// A store and, for a grid, the cable by which the walk came to it.
pub(in crate::world) type Step = (Store, Option<usize>);

/// Both relations, resolved against one fleet.
#[derive(Debug, Default)]
pub(in crate::world) struct Links {
    /// Vehicle cables of each vehicle, in attachment order.
    cars: Vec<Vec<u32>>,
    /// Grid cables of each vehicle: rank, cable and root.
    cables: BTreeMap<u32, Vec<(u16, usize, Node)>>,
    /// Vehicles of each grid, in the order in which a walk visits them.
    entries: BTreeMap<Node, Vec<u32>>,
    /// The one vehicle through which a grid itself draws and stores.
    front: BTreeMap<Node, u32>,
}

impl Links {
    pub(in crate::world) fn new(cars: Vec<Vec<u32>>) -> Self {
        Self {
            cars,
            ..Self::default()
        }
    }

    pub(in crate::world) fn front(&self, root: Node) -> Option<u32> {
        self.front.get(&root).copied()
    }

    /// Vehicles that hold a grid cable.
    pub(in crate::world) fn cabled(&self) -> impl Iterator<Item = u32> + '_ {
        self.cables.keys().copied()
    }

    /// Breadth first, each store once. A vehicle follows its cables in part
    /// order, vehicle and grid targets mixed.
    pub(in crate::world) fn walk(&self, start: Store) -> Vec<Step> {
        let mut found: Vec<Step> = vec![(start, None)];
        let mut seen = BTreeSet::from([start]);
        let mut i = 0;
        while i < found.len() {
            let mut next = Vec::new();
            match found[i].0 {
                Store::Vehicle(id) => {
                    let cars = self.cars.get(id as usize).map_or(&[][..], Vec::as_slice);
                    let grids = self.cables.get(&id).map_or(&[][..], Vec::as_slice);
                    for k in 0..=cars.len() {
                        next.extend(
                            grids
                                .iter()
                                .filter(|g| usize::from(g.0).min(cars.len()) == k)
                                .map(|&(_, cable, root)| (Store::Grid(root), Some(cable))),
                        );
                        next.extend(cars.get(k).map(|&car| (Store::Vehicle(car), None)));
                    }
                }
                Store::Grid(root) => next.extend(
                    self.entries
                        .get(&root)
                        .into_iter()
                        .flatten()
                        .map(|&car| (Store::Vehicle(car), None)),
                ),
            }
            found.extend(next.into_iter().filter(|step| seen.insert(step.0)));
            i += 1;
        }
        found
    }
}

/// The batteries of the grids, in kJ.
pub(in crate::world) trait Banks {
    fn stored(&self, root: Node) -> u64;
    fn free(&self, root: Node) -> u64;
    /// The caller has checked that the amount is there, or fits.
    fn shift(&mut self, root: Node, kj: u64, charge: bool);
}

/// Every store that a walk can name. Vehicles count joules. A grid moves
/// whole kJ and leaves the rest in the cable that reached it.
pub(in crate::world) struct Pool<'p> {
    pub vehicles: &'p mut [Vehicle],
    /// Battery capacity of each vehicle in joules.
    pub capacities: &'p [u64],
    pub banks: &'p mut Circuits,
    pub cables: &'p mut [GridCable],
}

impl<'p> Pool<'p> {
    pub(in crate::world) fn over(
        fleet: &'p mut Fleet,
        capacities: &'p [u64],
        banks: &'p mut Circuits,
    ) -> Self {
        let state = &mut fleet.state;
        Self {
            vehicles: &mut state.vehicles,
            capacities,
            banks,
            cables: state
                .cables
                .as_mut()
                .map_or(&mut [], |c| c.grid.as_mut_slice()),
        }
    }

    fn available(&self, (store, cable): Step) -> u64 {
        match store {
            Store::Vehicle(id) => self.vehicles[id as usize - 1].battery_j,
            Store::Grid(root) => self
                .banks
                .stored(root)
                .saturating_mul(1000)
                .saturating_add(cable.map_or(0, |i| u64::from(self.cables[i].carry_j))),
        }
    }

    fn free(&self, (store, cable): Step) -> u64 {
        match store {
            Store::Vehicle(id) => self.capacities[id as usize - 1]
                .saturating_sub(self.vehicles[id as usize - 1].battery_j),
            Store::Grid(root) => self
                .banks
                .free(root)
                .saturating_mul(1000)
                .saturating_sub(cable.map_or(0, |i| u64::from(self.cables[i].carry_j))),
        }
    }

    pub(in crate::world) fn reach(&self, order: &[Step]) -> u64 {
        order
            .iter()
            .map(|&step| self.available(step))
            .fold(0, u64::saturating_add)
    }

    pub(in crate::world) fn room(&self, order: &[Step]) -> u64 {
        order
            .iter()
            .map(|&step| self.free(step))
            .fold(0, u64::saturating_add)
    }

    /// Returns what the stores could not pay.
    pub(in crate::world) fn draw(&mut self, order: &[Step], mut joules: u64) -> u64 {
        for &step in order {
            if joules == 0 {
                break;
            }
            match step {
                (Store::Vehicle(id), _) => {
                    let v = &mut self.vehicles[id as usize - 1];
                    let used = joules.min(v.battery_j);
                    v.battery_j -= used;
                    joules -= used;
                }
                (Store::Grid(root), cable) => {
                    let mut carry = cable.map_or(0, |i| u64::from(self.cables[i].carry_j));
                    let used = joules.min(carry);
                    carry -= used;
                    joules -= used;
                    let kj = joules.div_ceil(1000).min(self.banks.stored(root));
                    self.banks.shift(root, kj, false);
                    let used = joules.min(kj * 1000);
                    carry += kj * 1000 - used;
                    joules -= used;
                    if let Some(i) = cable {
                        self.cables[i].carry_j = carry as u16;
                    }
                }
            }
        }
        joules
    }

    /// Returns what did not fit.
    pub(in crate::world) fn store(&mut self, order: &[Step], mut joules: u64) -> u64 {
        for &step in order {
            if joules == 0 {
                break;
            }
            let used = joules.min(self.free(step));
            match step {
                (Store::Vehicle(id), _) => self.vehicles[id as usize - 1].battery_j += used,
                (Store::Grid(root), cable) => {
                    let carry = cable.map_or(0, |i| u64::from(self.cables[i].carry_j));
                    let total = carry + used;
                    self.banks.shift(root, total / 1000, true);
                    if let Some(i) = cable {
                        self.cables[i].carry_j = (total % 1000) as u16;
                    }
                }
            }
            joules -= used;
        }
        joules
    }
}

/// The order of BN's `contents`: submaps, then their squares.
fn contents_order([x, y, z]: Abs) -> [i32; 5] {
    [x.div_euclid(12), y.div_euclid(12), z, x, y]
}

/// BN's `flat_contents`: overmap tiles, in each the submaps base, east,
/// south and south-east, then the squares.
fn flat_order([x, y, z]: Abs) -> [i32; 7] {
    let sub = |n: i32| n.rem_euclid(24) / 12;
    [x.div_euclid(24), y.div_euclid(24), z, sub(y), sub(x), x, y]
}

impl<'a> World<'a> {
    fn grid_state(&self) -> Option<(&[GridCable], &[GridEntry])> {
        let cables = self.fleet.as_ref()?.state.cables.as_ref()?;
        Some((&cables.grid, &cables.entries))
    }

    pub(in crate::world) fn has_grid_links(&self) -> bool {
        self.grid_state()
            .is_some_and(|(cables, entries)| !cables.is_empty() || !entries.is_empty())
    }

    pub fn grid_cables(&self) -> &[GridCable] {
        self.grid_state().map_or(&[], |s| s.0)
    }

    pub fn grid_entries(&self) -> &[GridEntry] {
        self.grid_state().map_or(&[], |s| s.1)
    }

    /// The banks of the grid that this cable leads to, stored and capacity.
    /// `None` when its target is outside the import.
    pub fn grid_cable_energy(&self, item: u64) -> Option<(u64, u64)> {
        let cable = self.grid_cables().iter().find(|c| c.item == item)?;
        self.grid_energy(self.grid_root(cable.target)?)
    }

    /// The grid cables that the import placed, also those that have dropped
    /// since. A drive can report one dropped spool for each.
    pub fn imported_grid_cables(&self) -> usize {
        self.fleet.as_ref().map_or(0, |f| f.imported_grid)
    }

    /// The floor and square of an absolute BN square.
    fn imported_square(&self, [x, y, z]: Abs) -> Option<(&str, Point)> {
        self.visited_zones().find_map(|id| {
            let map = self.zone_map(id)?;
            let [ox, oy, oz] = map.native.as_ref()?.origin;
            let p = Point {
                x: u16::try_from(x.checked_sub(ox)?).ok()?,
                y: u16::try_from(y.checked_sub(oy)?).ok()?,
            };
            (z == oz && map.at(p).is_some()).then_some((id, p))
        })
    }

    pub(in crate::world) fn pivot_square(&self, v: &Vehicle) -> Option<Abs> {
        self.zone_map(&v.zone)?.absolute_position(v.origin)
    }

    /// BN's `find_vehicle`: first any vehicle with a part on the square,
    /// only then the one whose pivot it is.
    fn vehicle_on(&self, state: &State, abs: Abs) -> Option<u32> {
        let (zone, at) = self.imported_square(abs)?;
        let mut here = state
            .vehicles
            .iter()
            .filter(|v| v.folded_item.is_none() && v.zone == zone);
        here.clone()
            .find(|v| v.occupies(at))
            .or_else(|| here.find(|v| v.origin == at))
            .map(|v| v.id)
    }

    pub(in crate::world) fn resolve_links(&self, state: &State) -> Links {
        let mut links = state.car_links();
        let Some(cables) = state.cables.as_ref() else {
            return links;
        };
        for (i, c) in cables.grid.iter().enumerate() {
            if let Some(root) = self.grid_root(c.target) {
                links
                    .cables
                    .entry(c.vehicle)
                    .or_default()
                    .push((c.rank, i, root));
            }
        }
        let mut entries = cables
            .entries
            .iter()
            .filter_map(|e| Some((self.grid_root(e.connector)?, e)))
            .collect::<Vec<_>>();
        entries.sort_by_key(|(_, e)| contents_order(e.connector));
        for &(root, e) in &entries {
            if let Some(car) = e.vehicles.iter().find_map(|&at| self.vehicle_on(state, at)) {
                links.front.entry(root).or_insert(car);
            }
        }
        entries.sort_by_key(|(_, e)| flat_order(e.connector));
        for (root, e) in entries {
            links.entries.entry(root).or_default().extend(
                e.vehicles
                    .iter()
                    .filter_map(|&at| self.vehicle_on(state, at)),
            );
        }
        links
    }

    /// Battery capacity of each vehicle in joules.
    pub(in crate::world) fn battery_capacities(&self) -> Vec<u64> {
        let Some(fleet) = self.fleet.as_ref() else {
            return Vec::new();
        };
        fleet
            .state
            .vehicles
            .iter()
            .map(|v| v.capacity(&fleet.data, self.map.catalog()))
            .collect()
    }

    /// The energy that a walk from this vehicle can use, in joules, when a
    /// grid cable or a connector leads it to a grid or another vehicle.
    pub(in crate::world) fn linked_charge_j(&self, state: &State, id: u32) -> Option<u64> {
        state.cables.as_ref().filter(|c| !c.grid.is_empty())?;
        let order = self.resolve_links(state).walk(Store::Vehicle(id));
        if order.iter().all(|s| matches!(s.0, Store::Vehicle(_))) {
            return None;
        }
        Some(self.walk_charge_j(state, &self.circuits(self.elapsed_moves), &order))
    }

    /// The energy in the stores of one walk, in joules.
    pub(in crate::world) fn walk_charge_j(
        &self,
        state: &State,
        banks: &Circuits,
        order: &[Step],
    ) -> u64 {
        let cables = state.cables.as_ref().map_or(&[][..], |c| &c.grid);
        order.iter().fold(0, |sum: u64, &(store, cable)| {
            sum.saturating_add(match store {
                Store::Vehicle(id) => state.vehicles[id as usize - 1].battery_j,
                Store::Grid(root) => banks
                    .stored(root)
                    .saturating_mul(1000)
                    .saturating_add(cable.map_or(0, |i| u64::from(cables[i].carry_j))),
            })
        })
    }

    /// Lights and coolers need energy somewhere within reach.
    pub(in crate::world) fn vehicle_supplied(&self, state: &State, v: &Vehicle) -> bool {
        v.battery_j != 0
            || self
                .linked_charge_j(state, v.id)
                .map_or_else(|| state.supplied(v), |j| j != 0)
    }

    /// Charge or discharge a hand cell through a vehicle that reaches a grid.
    /// `None` when it reaches none.
    pub(in crate::world) fn linked_cell_transfer(
        &mut self,
        id: u32,
        item: u64,
        amount: u32,
        charge_cell: bool,
    ) -> Result<Option<u32>> {
        let cell = self.battery(item).context("not a battery")?;
        let state = &self.fleet.as_ref().context("vehicles disabled")?.state;
        if self.linked_charge_j(state, id).is_none() {
            return Ok(None);
        }
        let order = self.resolve_links(state).walk(Store::Vehicle(id));
        let capacities = self.battery_capacities();
        let mut banks = self.circuits(self.elapsed_moves);
        let limit = if charge_cell {
            cell.capacity - cell.charges
        } else {
            cell.charges
        };
        let mut next = state.clone();
        let cables = next.cables.as_mut().expect("linked");
        let mut pool = Pool {
            vehicles: &mut next.vehicles,
            capacities: &capacities,
            banks: &mut banks,
            cables: &mut cables.grid,
        };
        let there = if charge_cell {
            pool.reach(&order)
        } else {
            pool.room(&order)
        };
        let n = u64::from(amount.min(limit)).min(there / 1000);
        ensure!(n > 0, "no transferable power");
        if charge_cell {
            pool.draw(&order, n * 1000);
        } else {
            pool.store(&order, n * 1000);
        }
        self.transfer_cell(item, n as u32, charge_cell)?;
        self.fleet.as_mut().expect("enabled").state = next;
        self.commit_banks(&banks);
        self.reconcile_vehicle_power();
        Ok(Some(n as u32))
    }

    /// The entries of a connector go with its furniture. The cable stays on
    /// its vehicle and still uses the grid.
    pub(in crate::world) fn prune_grid_entries(&mut self) {
        let gone = self
            .grid_entries()
            .iter()
            .filter(|e| {
                self.imported_square(e.connector).is_some_and(|(zone, at)| {
                    !self
                        .zone_map(zone)
                        .and_then(|m| m.at(at))
                        .and_then(|c| c.furniture)
                        .is_some_and(|f| matches!(f.site.special, Some(ActiveSpecial::Connector)))
                })
            })
            .map(|e| e.connector)
            .collect::<Vec<_>>();
        if gone.is_empty() {
            return;
        }
        if let Some(c) = self.fleet.as_mut().and_then(|f| f.state.cables.as_mut()) {
            c.entries.retain(|e| !gone.contains(&e.connector));
        }
        self.reconcile_vehicle_power();
    }

    /// BN removes the first entry of the connector that equals the pivot.
    fn remove_grid_entry(&mut self, connector: Abs, pivot: Abs) {
        let Some(cables) = self.fleet.as_mut().and_then(|f| f.state.cables.as_mut()) else {
            return;
        };
        if let Some(entry) = cables.entries.iter_mut().find(|e| e.connector == connector) {
            if let Some(i) = entry.vehicles.iter().position(|&v| v == pivot) {
                entry.vehicles.remove(i);
            }
        }
        cables.entries.retain(|e| !e.vehicles.is_empty());
    }

    /// Take these spools off their vehicles and their connectors.
    pub(in crate::world) fn detach_grid_cables(&mut self, items: &[u64]) {
        for &item in items {
            let Some(c) = self.grid_cables().iter().find(|c| c.item == item) else {
                continue;
            };
            let (vehicle, target) = (c.vehicle, c.target);
            if let Some(pivot) = self.vehicle(vehicle).and_then(|v| self.pivot_square(v)) {
                self.remove_grid_entry(target, pivot);
            }
            if let Some(cables) = self.fleet.as_mut().and_then(|f| f.state.cables.as_mut()) {
                cables.grid.retain(|c| c.item != item);
            }
        }
    }

    /// The coolers that the import held back until the grid cables could be
    /// followed. The caller reconciles the power afterwards.
    pub(in crate::world) fn switch_on_grid_coolers(&mut self, coolers: Vec<(u32, Vec<usize>)>) {
        for (id, parts) in coolers {
            let vehicles = &mut self.fleet.as_mut().expect("enabled").state.vehicles;
            if let Some(v) = vehicles.iter_mut().find(|v| v.id == id) {
                v.cooling_parts.extend(parts);
            }
        }
    }

    pub(in crate::world) fn import_grid_cable(&mut self, cable: GridCable) -> Result<()> {
        ensure!(
            self.vehicle_cables_enabled(),
            "BN vehicle cables require cable rules"
        );
        self.spool(&cable.cable).context("invalid BN power cable")?;
        self.store_cargo(cable.item)?;
        let fleet = self.fleet.as_mut().expect("enabled");
        fleet.imported_grid += 1;
        fleet
            .state
            .cables
            .as_mut()
            .expect("enabled")
            .grid
            .push(cable);
        Ok(())
    }

    /// The connector lists of every imported floor.
    pub(in crate::world) fn import_grid_entries(&mut self) {
        use crate::map::conditions::TileState;
        let mut entries = Vec::new();
        for id in self.visited_zones() {
            let Some(map) = self.zone_map(id) else {
                continue;
            };
            for tile in map.conditions.iter().flat_map(|c| &c.devices) {
                let TileState::Connector { vehicles } = &tile.state else {
                    continue;
                };
                if let Some(connector) = map.absolute_position(tile.position) {
                    if !vehicles.is_empty() {
                        entries.push(GridEntry {
                            connector,
                            vehicles: vehicles.clone(),
                        });
                    }
                }
            }
        }
        entries.sort_by_key(|e| e.connector);
        if let Some(cables) = self.fleet.as_mut().and_then(|f| f.state.cables.as_mut()) {
            cables.entries = entries;
        }
    }

    /// What the import could not connect: a connector list that names no
    /// vehicle, and a cable to a grid that was not imported.
    pub(in crate::world) fn unlinked_grids(&self, nodes: &BTreeSet<Node>) -> (bool, bool) {
        let Some(state) = self.fleet.as_ref().map(|f| &f.state) else {
            return (false, false);
        };
        let entry = self
            .grid_entries()
            .iter()
            .flat_map(|e| &e.vehicles)
            .any(|&at| self.vehicle_on(state, at).is_none());
        let cable = self.grid_cables().iter().any(|c| {
            let [x, y, z] = c.target;
            !nodes.contains(&[x.div_euclid(24), y.div_euclid(24), z])
        });
        (entry, cable)
    }

    pub(super) fn validate_grid_links(
        &self,
        saved: &State,
        cargo: &mut HashSet<u64>,
    ) -> Result<()> {
        let Some(cables) = saved.cables.as_ref() else {
            return Ok(());
        };
        let (fresh, lists) = self.grid_state().context("vehicle cable rules changed")?;
        ensure!(
            self.elapsed_moves > 0 || cables.grid == fresh && cables.entries == lists,
            "changed original grid cable"
        );
        // BN saves a car that has just started and not yet moved, so a cable
        // can hang on a moving one. Every drive drops the cable first, so a
        // car that still holds one stands where the import put it.
        let mut rest = fresh.iter();
        for c in &cables.grid {
            let v = c
                .vehicle
                .checked_sub(1)
                .and_then(|i| saved.vehicles.get(i as usize))
                .filter(|v| v.folded_item.is_none())
                .context("missing cable endpoint")?;
            // The import order is kept, and a removed vehicle cable can only
            // lower the rank.
            let original = rest
                .find(|o| {
                    (o.vehicle, o.mount, o.target, o.item, &o.cable)
                        == (c.vehicle, c.mount, c.target, c.item, &c.cable)
                })
                .context("unknown grid cable")?;
            ensure!(
                c.rank <= original.rank
                    && self.vehicle(c.vehicle).is_some_and(|o| {
                        (&o.zone, o.origin, o.facing) == (&v.zone, v.origin, v.facing)
                    }),
                "moved vehicle or changed order of a grid cable"
            );
            let cars = saved
                .cables
                .iter()
                .flat_map(|c| c.links())
                .filter(|l| l.a == c.vehicle || l.b == c.vehicle)
                .count();
            ensure!(
                v.parts.iter().any(|p| p.offset == c.mount)
                    && usize::from(c.rank) <= cars
                    && c.carry_j < 1000
                    && cargo.insert(c.item)
                    && self
                        .cargo_item(c.item)
                        .is_some_and(|it| it.count == 1 && self.item_id(it.kind) == c.cable),
                "invalid grid cable or physical spool"
            );
        }
        ensure!(
            cables
                .entries
                .windows(2)
                .all(|w| w[0].connector < w[1].connector)
                && cables.entries.iter().all(|e| !e.vehicles.is_empty()
                    && lists.iter().any(|o| {
                        let mut rest = o.vehicles.iter();
                        o.connector == e.connector
                            && e.vehicles.iter().all(|v| rest.any(|o| o == v))
                    })),
            "invalid grid connector list"
        );
        Ok(())
    }

    /// With a grid link BN's order within one turn matters: vehicles run up
    /// to each grid minute, then the grid. So one long action gives the same
    /// result as many short ones.
    pub(in crate::world) fn advance_linked_power(&mut self, start: u64) -> Blackouts {
        let second = u64::from(MOVES_PER_TURN);
        let calendar = self.fleet.as_ref().expect("linked fleet").calendar;
        let end = self.elapsed_moves;
        let mut blackouts = Blackouts::new();
        let mut time = start;
        loop {
            let elapsed = (time / (60 * second) + 1).saturating_mul(60 * second);
            let next = calendar
                .next_tick(time, 60)
                .map_or(elapsed, |b| b.min(elapsed))
                .min(end);
            for (id, dark) in self.advance_vehicle_span(time, next) {
                blackouts.entry(id).or_insert(dark);
            }
            let cooling = self
                .vehicles()
                .filter(|v| !v.cooling_parts.is_empty())
                .map(|v| (v.id, v.cooling_parts.clone()))
                .collect::<Vec<_>>();
            self.advance_linked_grids(time, next);
            for (id, parts) in cooling {
                if self.vehicle(id).is_some_and(|v| v.cooling_parts.is_empty()) {
                    blackouts.entry(id).or_insert((next, parts));
                }
            }
            time = next;
            if time >= end {
                return blackouts;
            }
        }
    }
}
