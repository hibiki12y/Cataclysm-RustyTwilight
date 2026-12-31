//! BN stores electricity in individual furniture batteries, never on a
//! connected component. Joining or splitting a network changes reachability
//! only. The charged banks stay on their original squares and floors.
//!
//! Imported worlds under the active tile rule first bring every device from
//! the clock that BN saved to the turn of the save, one device at a time in
//! BN's order, and switch furniture after the last grid. Running minutes keep
//! the released order instead (sources, consumers, chargers, switches), at the
//! boundaries of BN's calendar.
use super::tiles::{self, Span, Wind};
use super::{index, point, Device, GridPower, Map, Point, Settlement, Site, World, SECOND};
use crate::{
    catalog::ActiveSpecial,
    map::conditions::{ActiveTile, TileState},
    world::{
        gates,
        vehicles::{Banks, Fleet, Links, Pool, Step, Store},
    },
    Calendar, Weather,
};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

type Node = [i32; 3];
type Edge = [Node; 2];

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::world) struct Wiring {
    pub nodes: BTreeSet<Node>,
    pub links: Vec<Edge>,
}

fn adjacent(a: Node, b: Node) -> bool {
    a.into_iter()
        .zip(b)
        .map(|(x, y)| u64::from(x.abs_diff(y)))
        .sum::<u64>()
        == 1
}

impl Wiring {
    pub(in crate::world) fn validate(&self) -> Result<()> {
        ensure!(
            self.nodes.len() <= 25 * super::super::bn_save::MAX_AREAS
                && self.links.windows(2).all(|p| p[0] < p[1])
                && self.links.iter().all(|&[a, b]| a < b
                    && self.nodes.contains(&a)
                    && self.nodes.contains(&b)
                    && adjacent(a, b)),
            "invalid BN power network"
        );
        Ok(())
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Networks {
    links: Vec<Edge>,
    /// True for connections made in a new game without imported BN banks.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    local: bool,
    #[serde(skip)]
    roots: Arc<BTreeMap<Node, Node>>,
    /// Overmap tiles whose forest halves the wind.
    #[serde(skip)]
    forest: Arc<BTreeSet<Node>>,
    /// Elapsed moves up to which the vehicle power step has run the grids.
    #[serde(skip)]
    paid: u64,
}

impl Networks {
    fn build(wiring: Wiring) -> Result<Self> {
        wiring.validate()?;
        let mut neighbors = BTreeMap::<Node, Vec<Node>>::new();
        for &[a, b] in &wiring.links {
            neighbors.entry(a).or_default().push(b);
            neighbors.entry(b).or_default().push(a);
        }
        let mut roots = BTreeMap::new();
        for origin in wiring.nodes {
            if roots.contains_key(&origin) {
                continue;
            }
            let mut queue = vec![origin];
            roots.insert(origin, origin);
            while let Some(p) = queue.pop() {
                for &other in neighbors.get(&p).into_iter().flatten() {
                    if roots.insert(other, origin).is_none() {
                        queue.push(other);
                    }
                }
            }
        }
        Ok(Self {
            links: wiring.links,
            local: false,
            roots: Arc::new(roots),
            forest: Arc::default(),
            paid: 0,
        })
    }

    fn build_local(links: Vec<Edge>) -> Result<Self> {
        let mut nodes = BTreeSet::new();
        for &[a, b] in &links {
            nodes.insert(a);
            nodes.insert(b);
        }
        let mut net = Self::build(Wiring { nodes, links })?;
        net.local = true;
        Ok(net)
    }

    pub(super) fn is_local(&self) -> bool {
        self.local
    }

    pub(super) fn restore(
        source: Option<&Self>,
        saved: Option<&Self>,
        elapsed: u64,
        local_wiring: bool,
    ) -> Result<Option<Self>> {
        if source.is_none() && saved.is_some_and(|n| n.local) {
            ensure!(
                local_wiring && elapsed > 0,
                "local power wiring requires wave rules and elapsed time"
            );
            let updated = saved.expect("checked local");
            ensure!(!updated.links.is_empty(), "empty local power network");
            return Ok(Some(Self::build_local(updated.links.clone())?));
        }
        ensure!(source.is_some() == saved.is_some(), "changed grid revision");
        let Some((original, updated)) = source.zip(saved) else {
            return Ok(None);
        };
        ensure!(!updated.local, "unexpected local power network");
        ensure!(
            elapsed > 0 || original.links == updated.links,
            "changed initial power links"
        );
        let mut restored = Self::build(Wiring {
            nodes: original.roots.keys().copied().collect(),
            links: updated.links.clone(),
        })?;
        restored.forest = original.forest.clone();
        Ok(Some(restored))
    }

    fn node(&self, map: &Map<'_>, p: Point) -> Option<Node> {
        let [x, y, z] = map.absolute_position(p)?;
        let node = [x.div_euclid(24), y.div_euclid(24), z];
        self.roots.contains_key(&node).then_some(node)
    }
}

impl Site {
    pub(super) fn initial_banks(&self, map: &Map<'_>) -> BTreeMap<u32, u32> {
        let mut banks = self
            .devices
            .iter()
            .filter(|(_, d)| matches!(d, Device::Battery { .. }))
            .map(|(&i, _)| (i, 0))
            .collect::<BTreeMap<_, _>>();
        for battery in map.conditions.iter().flat_map(|c| &c.batteries) {
            if let Some(n) = banks.get_mut(&index(map, battery.position)) {
                *n = battery.stored;
            }
        }
        banks
    }

    /// `caught_up` banks differ from the import at the start. They are
    /// compared with the fresh world instead.
    pub(super) fn validate_banks(
        &self,
        map: &Map<'_>,
        native: bool,
        elapsed: u64,
        caught_up: bool,
    ) -> Result<()> {
        ensure!(
            self.banks.is_some() == native,
            "missing or unexpected power banks"
        );
        let Some(banks) = &self.banks else {
            return Ok(());
        };
        let expected = self.initial_banks(map);
        ensure!(
            self.stored_kj == 0
                && expected.keys().eq(banks.keys())
                && (elapsed > 0 || caught_up || *banks == expected)
                && banks.iter().all(
                    |(i, n)| matches!(&self.devices[i],Device::Battery{capacity} if n<=capacity)
                ),
            "invalid grid battery state"
        );
        Ok(())
    }
}

#[derive(Debug, Serialize)]
struct Bank {
    position: Node,
    stored_kj: u32,
    capacity_kj: u32,
    #[serde(skip)]
    zone: String,
    #[serde(skip)]
    tile: u32,
}

#[derive(Debug, Default)]
pub(in crate::world) struct Circuit {
    power: GridPower,
    banks: Vec<Bank>,
    devices: Vec<(String, u32, Device)>,
    chargers: Vec<(String, Point, u32)>,
    /// Rated watts of each panel and current watts of each turbine. BN
    /// rounds them one by one.
    panels: Vec<u32>,
    turbines: Vec<u64>,
    /// Weather-dependent devices cached so `run_networks` can refresh
    /// solar/wind without rebuilding `Circuits` or `Links` every minute.
    weather_sites: Vec<(String, Point, Node, Device)>,
}

impl Circuit {
    /// Match the C++ submap order, then the active-furniture order within
    /// each 12×12 submap. The two directions use the same bank order.
    fn order(&mut self) {
        self.banks.sort_by_key(|b| {
            let [x, y, z] = b.position;
            (x.div_euclid(12), y.div_euclid(12), z, x, y)
        });
    }

    /// Returns what did not fit, or what the banks could not pay.
    fn shift(&mut self, amount: u64, charge: bool) -> u64 {
        let mut left = amount;
        for b in &mut self.banks {
            if left == 0 {
                break;
            }
            let free = if charge {
                b.capacity_kj - b.stored_kj
            } else {
                b.stored_kj
            };
            let used = left.min(u64::from(free)) as u32;
            if charge {
                b.stored_kj += used;
                self.power.stored_kj += u64::from(used);
            } else {
                b.stored_kj -= used;
                self.power.stored_kj -= u64::from(used);
            }
            left -= u64::from(used);
        }
        left
    }

    fn commit(&self, settlement: &mut Settlement) {
        for b in &self.banks {
            settlement
                .zones
                .get_mut(&b.zone)
                .expect("bank zone")
                .banks
                .as_mut()
                .expect("native banks")
                .insert(b.tile, b.stored_kj);
        }
    }
}

pub(in crate::world) type Circuits = BTreeMap<Node, Circuit>;

impl Banks for Circuits {
    fn stored(&self, root: Node) -> u64 {
        self.get(&root).map_or(0, |c| c.power.stored_kj)
    }

    fn free(&self, root: Node) -> u64 {
        self.get(&root).map_or(0, |c| {
            c.banks
                .iter()
                .map(|b| u64::from(b.capacity_kj - b.stored_kj))
                .sum()
        })
    }

    fn shift(&mut self, root: Node, kj: u64, charge: bool) {
        if let Some(c) = self.get_mut(&root) {
            c.shift(kj, charge);
        }
    }
}

/// The grids of one moment together with the vehicles that hang on them.
/// Without a cable and a connector list every path is the banks alone.
pub(super) struct Grids {
    rows: Circuits,
    links: Links,
    capacities: Vec<u64>,
}

impl Grids {
    /// The walk from the vehicle through which this grid draws and stores.
    fn outside(&self, root: Node) -> Option<Vec<Step>> {
        let front = self.links.front(root)?;
        Some(self.links.walk(Store::Vehicle(front)))
    }

    fn pool<'p>(&'p mut self, fleet: &'p mut Fleet) -> Pool<'p> {
        Pool::over(fleet, &self.capacities, &mut self.rows)
    }

    /// Joules beyond the own banks that a walk can reach. The rest of a kJ
    /// in the cable to this grid counts.
    fn beyond(&mut self, fleet: Option<&mut Fleet>, root: Node) -> u64 {
        let Some((order, fleet)) = self.outside(root).zip(fleet) else {
            return 0;
        };
        let banks = if order.iter().any(|s| s.0 == Store::Grid(root)) {
            self.rows.stored(root).saturating_mul(1000)
        } else {
            0
        };
        self.pool(fleet).reach(&order).saturating_sub(banks)
    }

    /// The most that a draw on this grid can get.
    fn payable(&mut self, fleet: Option<&mut Fleet>, root: Node) -> u64 {
        self.rows.stored(root) + self.beyond(fleet, root) / 1000
    }

    /// What BN's `get_resource` reads: once a vehicle is found, the sum
    /// that a walk from it reaches, also when that is less than the banks.
    fn available(&mut self, fleet: Option<&mut Fleet>, root: Node) -> u64 {
        match self.outside(root).zip(fleet) {
            Some((order, fleet)) => self.pool(fleet).reach(&order) / 1000,
            None => self.rows.stored(root),
        }
    }

    /// The banks first, then the vehicles. Returns the rest.
    fn transfer(
        &mut self,
        settlement: &mut Settlement,
        fleet: Option<&mut Fleet>,
        root: Node,
        amount: u64,
        charge: bool,
    ) -> u64 {
        // A grid can have no device, only a connector.
        let row = self.rows.entry(root).or_default();
        let mut left = row.shift(amount, charge);
        row.commit(settlement);
        // The banks are now empty or full, so a step back to this grid
        // moves only the rest of a kJ in its cable.
        let Some((order, fleet)) = self.outside(root).zip(fleet).filter(|_| left > 0) else {
            return left;
        };
        let mut pool = self.pool(fleet);
        if charge {
            let kj = left.min(pool.room(&order) / 1000);
            pool.store(&order, kj * 1000);
            left -= kj;
        } else {
            let kj = left.min(pool.reach(&order) / 1000);
            pool.draw(&order, kj * 1000);
            left -= kj;
        }
        for &(store, _) in &order {
            if let Store::Grid(other) = store {
                if let Some(c) = self.rows.get(&other) {
                    c.commit(settlement);
                }
            }
        }
        left
    }

    fn tick(
        &mut self,
        settlement: &mut Settlement,
        fleet: Option<&mut Fleet>,
        root: Node,
        minute: u64,
        switches: &mut Vec<(String, u32, String)>,
    ) {
        let now = minute * 60 * SECOND;
        let calendar = settlement.calendar;
        let ticks = |period: u32| calendar.ticks_between(now - 60 * SECOND, now, u64::from(period));
        let c = &self.rows[&root];
        let mut production = 0;
        if minute % 10 == 0 {
            production += c.power.solar_watts * 600 / 1000;
        }
        if minute % 5 == 0 {
            production += c.power.wind_watts * 300 / 1000;
        }
        for (_, _, d) in &c.devices {
            if let Device::Steady { kj, period, .. } = d {
                if *kj < 0 {
                    production += u64::from(kj.unsigned_abs()) * ticks(*period);
                }
            }
        }
        self.consume(settlement, fleet, root, production, ticks, switches);
    }

    /// One calendar minute of the active tile rule, over (`from`, `to`].
    fn calendar_tick(
        &mut self,
        settlement: &mut Settlement,
        fleet: Option<&mut Fleet>,
        root: Node,
        (from, to): (u64, u64),
        sunlight: f32,
        switches: &mut Vec<(String, u32, String)>,
    ) {
        let calendar = settlement.calendar;
        let ticks = |period: u32| calendar.ticks_between(from, to, u64::from(period));
        let c = &self.rows[&root];
        let mut production = 0;
        if ticks(600) > 0 {
            production += c
                .panels
                .iter()
                .map(|&w| tiles::solar_kj(w, sunlight))
                .sum::<u64>();
        }
        if ticks(300) > 0 {
            production += c
                .turbines
                .iter()
                .map(|&w| tiles::wind_kj(w, 1))
                .sum::<u64>();
        }
        for (_, _, d) in &c.devices {
            if let Device::Steady { kj, period, .. } = d {
                if *kj < 0 {
                    production += u64::from(kj.unsigned_abs()) * ticks(*period);
                }
            }
        }
        self.consume(settlement, fleet, root, production, ticks, switches);
    }

    fn consume(
        &mut self,
        settlement: &mut Settlement,
        mut fleet: Option<&mut Fleet>,
        root: Node,
        production: u64,
        ticks: impl Fn(u32) -> u64,
        switches: &mut Vec<(String, u32, String)>,
    ) {
        self.transfer(settlement, fleet.as_deref_mut(), root, production, true);
        let devices = std::mem::take(&mut self.rows.get_mut(&root).expect("grid").devices);
        for (zone, i, device) in &devices {
            match device {
                Device::Steady {
                    kj,
                    period,
                    on_empty,
                } if *kj > 0 => {
                    let cost = *kj as u64 * ticks(*period);
                    let paid = self.payable(fleet.as_deref_mut(), root);
                    if let Some(name) = on_empty.as_ref().filter(|_| paid < cost) {
                        switches.push((zone.clone(), *i, name.clone()));
                    }
                    self.transfer(settlement, fleet.as_deref_mut(), root, cost, false);
                }
                Device::Watcher { min_kj, powered }
                    if self.available(fleet.as_deref_mut(), root) >= u64::from(*min_kj) =>
                {
                    switches.push((zone.clone(), *i, powered.clone()));
                }
                _ => {}
            }
        }
        self.rows.get_mut(&root).expect("grid").devices = devices;
    }
}

impl World<'_> {
    pub(in crate::world) fn enable_native_networks(
        &mut self,
        wiring: &Wiring,
        forest: BTreeSet<Node>,
    ) -> Result<()> {
        let modern = self.in_wave(gates::B_ACTIVE_TILES);
        let Some(s) = &mut self.settlement else {
            return Ok(());
        };
        ensure!(
            s.networks.is_none() && self.elapsed_moves == 0,
            "power networks already initialized"
        );
        let mut hash = crate::fingerprint::Fingerprint::new();
        hash.record(&(s.rules, wiring))?;
        s.rules = hash.finish();
        if modern {
            s.rules = self.map.catalog().tile_hash(s.rules)?;
        }
        let mut networks = Networks::build(wiring.clone())?;
        networks.forest = Arc::new(forest);
        s.networks = Some(networks);
        let active = self.zones.active.as_deref().unwrap_or("valley");
        for (id, site) in &mut s.zones {
            let map = if id == active {
                &self.map
            } else {
                &self.zones.parked[id].map
            };
            site.banks = Some(site.initial_banks(map));
            site.stored_kj = 0;
        }
        if modern {
            self.catch_up_tiles();
        }
        Ok(())
    }

    /// Sum of BN's sunlight samples over the turns (`from`, `to`), with the
    /// weather of this campaign.
    fn sunlight_between(&self, from: i64, to: i64) -> f32 {
        let s = self.settlement.as_ref().expect("settlement");
        let data = self.map.catalog();
        // Absolute time: turn zero is the start of the first spring.
        let Ok(absolute) = Calendar::new(0, 0, s.calendar.season_days()) else {
            return 0.0;
        };
        tiles::sunlight(from, to, |turn| {
            let Some(moves) = u64::try_from(turn).ok().and_then(|t| t.checked_mul(SECOND)) else {
                return 0.0;
            };
            let modifier = self.environment.as_ref().map_or(0.0, |e| {
                f32::from(data.weather_at(absolute, e.seed, moves).light_modifier)
            });
            absolute.at(moves).solar_light + modifier
        })
    }

    /// The wind that a turbine on this square sees.
    fn wind_at(&self, map: &Map<'_>, p: Point, node: Node, weather: Option<&Weather>) -> Wind {
        let blocked = weather.is_some_and(|w| {
            let upwind = tiles::upwind(w.wind_degrees);
            p.neighbor(upwind)
                .and_then(|p| map.at(p))
                .is_some_and(|c| crate::world::items::has_flag(c, "BLOCK_WIND"))
        });
        Wind {
            global: weather.map_or(1.0, |w| f64::from(w.wind_kmh) / 3.6),
            z: node[2],
            forest: self.networks().is_some_and(|n| n.forest.contains(&node)),
            blocked,
        }
    }

    /// BN's first update after the load: every device runs once from its
    /// saved clock to the turn of the save, with its saved parameters. A
    /// square without a record was never behind.
    fn catch_up_tiles(&mut self) {
        type Key = (i32, i32, i32, i32, i32);
        let calendar = self.settlement.as_ref().expect("settlement").calendar;
        let now = calendar.seconds(0) as i64;
        let weather = self
            .environment
            .as_ref()
            .map(|e| self.map.catalog().weather_at(calendar, e.seed, 0));
        let mut all = self.grids(0);
        let mut grids = BTreeMap::<Node, Vec<(Key, String, u32)>>::new();
        let s = self.settlement.as_ref().expect("settlement");
        let net = s.networks.as_ref().expect("native networks");
        for (id, site) in &s.zones {
            let map = self.zone_map(id).expect("registered floor");
            for &i in site.devices.keys().chain(site.countdowns.keys()) {
                let p = point(map, i);
                let Some(node) = net.node(map, p) else {
                    continue;
                };
                let [x, y, z] = map.absolute_position(p).expect("native square");
                let key = (x.div_euclid(12), y.div_euclid(12), z, x, y);
                grids
                    .entry(net.roots[&node])
                    .or_default()
                    .push((key, id.clone(), i));
            }
        }
        let mut samples = BTreeMap::new();
        let mut switches = Vec::<(String, u32, Option<String>)>::new();
        for (root, mut devices) in grids {
            devices.sort();
            all.rows.entry(root).or_default();
            for (_, zone, i) in devices {
                let map = self.zone_map(&zone).expect("registered floor");
                let p = point(map, i);
                let record = map.conditions.as_ref().and_then(|c| {
                    let at = c
                        .devices
                        .binary_search_by_key(&(p.y, p.x), |t| (t.position.y, t.position.x))
                        .ok()?;
                    Some(c.devices[at].clone())
                });
                let site = &self.settlement.as_ref().expect("settlement").zones[&zone];
                let record = record.or_else(|| {
                    let state = match (site.devices.get(&i), site.countdowns.get(&i)) {
                        (Some(Device::Watcher { min_kj, powered }), _) => TileState::Watcher {
                            min_power: i32::try_from(*min_kj).unwrap_or(i32::MAX),
                            next: Some(powered.clone()),
                        },
                        (None, Some(ActiveSpecial::Countdown { seconds, next })) => {
                            TileState::Countdown {
                                ticks: -1,
                                timer: *seconds,
                                next: next.clone(),
                            }
                        }
                        _ => return None,
                    };
                    Some(ActiveTile {
                        position: p,
                        last: i32::try_from(now).unwrap_or(i32::MAX),
                        state,
                    })
                });
                let Some(ActiveTile { last, state, .. }) = record else {
                    continue;
                };
                let span = Span {
                    last: i64::from(last),
                    now,
                };
                let node = self
                    .networks()
                    .and_then(|n| n.node(map, p))
                    .expect("connected square");
                match state {
                    TileState::Solar { power } => {
                        if let Some((from, to)) = span.solar() {
                            let sun = *samples
                                .entry(from)
                                .or_insert_with(|| self.sunlight_between(from, to));
                            let kj = tiles::solar_kj(power, sun);
                            self.grid_transfer(&mut all, root, kj, true);
                        }
                    }
                    TileState::Wind { power } => {
                        let wind = self.wind_at(map, p, node, weather.as_ref());
                        let kj = tiles::wind_kj(tiles::wind_watts(power, wind), span.ticks(300));
                        self.grid_transfer(&mut all, root, kj, true);
                    }
                    TileState::Charger { power } => {
                        let paid = all.payable(self.fleet.as_mut(), root);
                        let budget = tiles::charger_kj(power, now - span.last).min(paid);
                        // BN spends the whole budget on the first cell that
                        // needs charge, also when the cell is full before.
                        if let Some(missing) = self.first_missing_charge(&zone, p) {
                            self.charge_ground_cells(&zone, p, budget.min(missing));
                            self.grid_transfer(&mut all, root, budget, false);
                        }
                    }
                    TileState::Steady { power, every, next } => {
                        let amount = i64::from(power).saturating_mul(span.ticks(i64::from(every)));
                        let rest =
                            self.grid_transfer(&mut all, root, amount.unsigned_abs(), amount < 0);
                        if rest > 0 && next.is_some() {
                            switches.push((zone, i, next));
                        }
                    }
                    TileState::Watcher { min_power, next } => {
                        let there = all.available(self.fleet.as_mut(), root);
                        // BN also queues a missing transform, which removes
                        // the furniture.
                        if there as i64 >= i64::from(min_power) {
                            switches.push((zone, i, next));
                        }
                    }
                    TileState::Countdown { ticks, timer, next } => {
                        let left = tiles::remaining(ticks, timer, now - span.last);
                        if left <= 0 {
                            switches.push((zone, i, next));
                        } else {
                            let site = self
                                .settlement
                                .as_mut()
                                .and_then(|s| s.zones.get_mut(&zone))
                                .expect("registered site");
                            site.timers.insert(i, left as u64);
                            site.start_timers.insert(i, left as u64);
                        }
                    }
                    // Vehicles and other grids are out of reach.
                    TileState::Connector { .. }
                    | TileState::GridLink { .. }
                    | TileState::Portal { .. } => {}
                }
            }
        }
        let active = self.zones.active.as_deref().unwrap_or("valley").to_owned();
        let mut changed = false;
        for (id, i, name) in switches {
            let map = if id == active {
                changed = true;
                &mut self.map
            } else {
                &mut Arc::make_mut(self.zones.parked.get_mut(&id).expect("registered floor")).map
            };
            let next = match name.as_deref() {
                None | Some("f_null") => None,
                Some(name) => match map.catalog().furniture(name) {
                    Some(next) => Some(next),
                    None => continue,
                },
            };
            let p = point(map, i);
            let mut cell = map.at(p).expect("device square");
            cell.furniture = next;
            // The start of the game, not work of the player: no edit.
            let old = map.rebuild_tile(p, cell);
            self.settlement
                .as_mut()
                .and_then(|s| s.zones.get_mut(&id))
                .expect("registered site")
                .update_fixture(i, old, cell);
        }
        if self.has_grid_links() {
            self.reconcile_vehicle_power();
        }
        if changed {
            self.refresh_senses();
        }
    }

    /// The absolute overmap tile of a BN square, joined to its grid.
    pub(in crate::world) fn grid_root(&self, [x, y, z]: [i32; 3]) -> Option<Node> {
        let node = [x.div_euclid(24), y.div_euclid(24), z];
        self.networks()?.roots.get(&node).copied()
    }

    pub(in crate::world) fn grid_energy(&self, root: Node) -> Option<(u64, u64)> {
        let power = self.circuits(self.elapsed_moves).get(&root)?.power;
        Some((power.stored_kj, power.capacity_kj))
    }

    pub(super) fn native_grids(&self, now: u64) -> Grids {
        self.grids(now)
    }

    fn grids(&self, now: u64) -> Grids {
        let links = self
            .fleet
            .as_ref()
            .filter(|_| self.has_grid_links())
            .map(|f| self.resolve_links(&f.state));
        let capacities = links
            .as_ref()
            .map_or_else(Vec::new, |_| self.battery_capacities());
        Grids {
            rows: self.circuits(now),
            links: links.unwrap_or_default(),
            capacities,
        }
    }

    fn grid_transfer(&mut self, grids: &mut Grids, root: Node, amount: u64, charge: bool) -> u64 {
        grids.transfer(
            self.settlement.as_mut().expect("native grid"),
            self.fleet.as_mut(),
            root,
            amount,
            charge,
        )
    }

    pub(in crate::world) fn commit_banks(&mut self, rows: &Circuits) {
        let settlement = self.settlement.as_mut().expect("native grid");
        for row in rows.values() {
            row.commit(settlement);
        }
    }

    fn networks(&self) -> Option<&Networks> {
        self.settlement
            .as_ref()?
            .networks
            .as_ref()
            .filter(|n| !n.local)
    }

    fn wiring_networks(&self) -> Option<&Networks> {
        self.settlement.as_ref()?.networks.as_ref()
    }

    pub fn has_native_networks(&self) -> bool {
        self.networks().is_some()
    }

    pub(in crate::world) fn circuits(&self, now: u64) -> Circuits {
        let mut rows = BTreeMap::<Node, Circuit>::new();
        let s = self.settlement.as_ref().expect("active settlement");
        let wiring = s.networks.as_ref().expect("native networks");
        let weather = self
            .environment
            .as_ref()
            .map(|e| self.map.catalog().weather_at(s.calendar, e.seed, now));
        let sun = s.calendar.at(now).solar_light;
        let modern = self.in_wave(gates::B_ACTIVE_TILES);
        for (id, site) in &s.zones {
            let map = self.zone_map(id).expect("registered floor");
            for (&i, d) in &site.devices {
                let p = point(map, i);
                let Some(node) = wiring.node(map, p) else {
                    continue;
                };
                let c = rows.entry(wiring.roots[&node]).or_default();
                match d {
                    // BN asks for no open sky.
                    Device::Solar { watts } if modern => {
                        c.panels.push(*watts);
                        let light = if sun > 0.0 {
                            (sun + weather
                                .as_ref()
                                .map_or(0.0, |w| f32::from(w.light_modifier)))
                            .max(0.0)
                        } else {
                            0.0
                        };
                        c.power.solar_watts += (*watts as f32 * light / 100.0) as u64;
                    }
                    Device::Wind { watts } if modern => {
                        let wind = self.wind_at(map, p, node, weather.as_ref());
                        let now = tiles::wind_watts(*watts, wind);
                        c.turbines.push(now);
                        c.power.wind_watts += now;
                    }
                    _ => c.power.observe(map, p, d, sun, weather.as_ref()),
                }
                match d {
                    Device::Solar { .. } if !modern => {
                        c.weather_sites.push((id.clone(), p, node, d.clone()));
                    }
                    Device::Wind { .. } => {
                        c.weather_sites.push((id.clone(), p, node, d.clone()));
                    }
                    _ => {}
                }
                match d {
                    Device::Battery { capacity } => {
                        let stored = site.banks.as_ref().expect("native bank")[&i];
                        c.power.stored_kj += u64::from(stored);
                        c.power.capacity_kj += u64::from(*capacity);
                        c.banks.push(Bank {
                            position: map.absolute_position(p).expect("native square"),
                            stored_kj: stored,
                            capacity_kj: *capacity,
                            zone: id.clone(),
                            tile: i,
                        });
                    }
                    Device::Charger { watts } => c.chargers.push((id.clone(), p, *watts)),
                    Device::Steady { .. } | Device::Watcher { .. } => {
                        c.devices.push((id.clone(), i, d.clone()))
                    }
                    _ => {}
                }
            }
        }
        for c in rows.values_mut() {
            c.order();
        }
        rows
    }

    fn grid_node(&self, zone: &str, at: Point) -> Option<(Node, Node)> {
        let net = self.networks()?;
        let node = net.node(self.zone_map(zone)?, at)?;
        Some((node, net.roots[&node]))
    }

    /// The root of the network of this square and the energy that a tool there
    /// can draw, with that of linked vehicles.
    pub(super) fn native_store(&self, at: Point) -> Option<([i32; 3], u64)> {
        let zone = self.active_zone();
        let (_, root) = self.grid_node(zone, at)?;
        Some((root, self.native_power(zone, at)?.available_kj()))
    }

    fn refresh_circuit_weather(&self, rows: &mut Circuits, now: u64, modern: bool) {
        let s = self.settlement.as_ref().expect("active settlement");
        let weather = self
            .environment
            .as_ref()
            .map(|e| self.map.catalog().weather_at(s.calendar, e.seed, now));
        let sun = s.calendar.at(now).solar_light;
        for c in rows.values_mut() {
            if c.weather_sites.is_empty() {
                continue;
            }
            if modern {
                c.turbines.clear();
                c.power.wind_watts = 0;
            } else {
                c.power.solar_watts = 0;
                c.power.wind_watts = 0;
            }
            for (id, p, node, d) in &c.weather_sites {
                let map = self.zone_map(id).expect("registered floor");
                match d {
                    Device::Wind { watts } if modern => {
                        let wind = self.wind_at(map, *p, *node, weather.as_ref());
                        let w = tiles::wind_watts(*watts, wind);
                        c.turbines.push(w);
                        c.power.wind_watts += w;
                    }
                    _ => c.power.observe(map, *p, d, sun, weather.as_ref()),
                }
            }
        }
    }

    pub(super) fn native_power_from(
        &self,
        grids: &Grids,
        zone: &str,
        at: Point,
    ) -> Option<GridPower> {
        let (_, root) = self.grid_node(zone, at)?;
        let mut power = grids
            .rows
            .get(&root)
            .map_or(GridPower::default(), |c| c.power);
        if grids.links.front(root).is_some() {
            let order = grids.outside(root).expect("front vehicle");
            let state = &self.fleet.as_ref().expect("linked").state;
            power.vehicles_kj = Some(self.walk_charge_j(state, &grids.rows, &order) / 1000);
        }
        Some(power)
    }

    pub(super) fn native_power(&self, zone: &str, at: Point) -> Option<GridPower> {
        let (_, root) = self.grid_node(zone, at)?;
        let mut grids = self.grids(self.elapsed_moves);
        let mut power = grids.rows.entry(root).or_default().power;
        if grids.links.front(root).is_some() {
            let order = grids.outside(root).expect("front vehicle");
            let state = &self.fleet.as_ref().expect("linked").state;
            power.vehicles_kj = Some(self.walk_charge_j(state, &grids.rows, &order) / 1000);
        }
        Some(power)
    }

    /// Coordinates of nodes are absolute overmap tiles. Individual batteries
    /// use absolute map squares so that separate banks on one tile retain ids.
    pub fn network_info(&self, at: Point) -> Option<serde_json::Value> {
        let net = self.networks()?;
        let (node, root) = self.grid_node(self.active_zone(), at)?;
        let c = self
            .circuits(self.elapsed_moves)
            .remove(&root)
            .unwrap_or_default();
        let members = net
            .roots
            .iter()
            .filter_map(|(n, r)| (*r == root).then_some(n))
            .collect::<Vec<_>>();
        Some(
            serde_json::json!({"node":node,"members":members,"links":net.links,"banks":c.banks,"grid":c.power}),
        )
    }

    pub(super) fn draw_native(&mut self, zone: Option<&str>, p: Point, amount: u32) {
        let (_, root) = self
            .grid_node(zone.unwrap_or_else(|| self.active_zone()), p)
            .expect("connected device");
        let mut grids = self.grids(self.elapsed_moves);
        let rest = self.grid_transfer(&mut grids, root, u64::from(amount), false);
        debug_assert_eq!(rest, 0);
        if self.has_grid_links() {
            self.reconcile_vehicle_power();
        }
    }

    /// As [`World::draw_native`], into the batteries.
    pub(super) fn charge_native(&mut self, p: Point, amount: u64) {
        let Some((_, root)) = self.grid_node(self.active_zone(), p) else {
            return;
        };
        let mut grids = self.grids(self.elapsed_moves);
        self.grid_transfer(&mut grids, root, amount, true);
        if self.has_grid_links() {
            self.reconcile_vehicle_power();
        }
    }

    /// Connected parked floors must advance now. Re-entering a dormant floor
    /// cannot generate the same energy again or consume the same fuel twice.
    pub(super) fn advance_networks(&mut self, start: u64) -> bool {
        let Some(paid) = self.networks().map(|n| n.paid) else {
            return false;
        };
        self.run_networks(start.max(paid), self.elapsed_moves)
    }

    /// The grid minutes of the vehicle power step, which the settlement step
    /// then skips.
    pub(in crate::world) fn advance_linked_grids(&mut self, start: u64, end: u64) {
        if self.run_networks(start, end) {
            self.refresh_senses();
        }
        self.reconcile_vehicle_power();
        if let Some(net) = self.settlement.as_mut().and_then(|s| s.networks.as_mut()) {
            net.paid = end;
        }
    }

    fn run_networks(&mut self, start: u64, end: u64) -> bool {
        let minute_moves = 60 * SECOND;
        let calendar = self.settlement.as_ref().expect("settlement").calendar;
        let modern = self.in_wave(gates::B_ACTIVE_TILES);
        let mut changed = false;
        let mut time = start;
        let mut cached: Option<Grids> = None;
        let mut cached_roots: Vec<Node> = Vec::new();
        // Chargers count elapsed minutes. Under the active tile rule
        // everything else follows the minutes of the calendar.
        while let Some(elapsed) = (time / minute_moves + 1).checked_mul(minute_moves) {
            let boundary = modern.then(|| calendar.next_tick(time, 60)).flatten();
            time = boundary.map_or(elapsed, |b| b.min(elapsed));
            if time > end {
                break;
            }
            let minute = time / minute_moves;
            let mut grids = match cached.take() {
                Some(mut g) => {
                    let need_weather = if modern {
                        boundary == Some(time)
                            && calendar.ticks_between(time.saturating_sub(minute_moves), time, 300)
                                > 0
                    } else {
                        minute % 5 == 0 || minute % 10 == 0
                    };
                    if need_weather {
                        self.refresh_circuit_weather(&mut g.rows, time, modern);
                    }
                    g
                }
                None => {
                    let g = self.grids(time);
                    cached_roots = g.rows.keys().copied().collect();
                    g
                }
            };
            let mut switches = vec![];
            // Every panel of this boundary shares one sum.
            let sunlight = if boundary == Some(time) && calendar.seconds(time) % 600 == 0 {
                let to = calendar.seconds(time) as i64;
                self.sunlight_between(to - 600, to)
            } else {
                0.0
            };
            for &root in &cached_roots {
                let settlement = self.settlement.as_mut().expect("native settlement");
                let fleet = self.fleet.as_mut();
                if !modern {
                    grids.tick(settlement, fleet, root, minute, &mut switches);
                } else if boundary == Some(time) {
                    grids.calendar_tick(
                        settlement,
                        fleet,
                        root,
                        (time.saturating_sub(minute_moves), time),
                        sunlight,
                        &mut switches,
                    );
                }
                if time != elapsed {
                    continue;
                }
                let chargers =
                    std::mem::take(&mut grids.rows.get_mut(&root).expect("grid").chargers);
                for (zone, p, watts) in &chargers {
                    // Carry fractional kJ across minute boundaries without
                    // adding a separate serializable timer for each tile.
                    let energy = |m| u128::from(m) * u128::from(*watts) * 60 / 1000;
                    let limit = (energy(minute) - energy(minute - 1)) as u64;
                    let paid = grids.payable(self.fleet.as_mut(), root);
                    let used = self.charge_ground_cells(zone, *p, limit.min(paid));
                    self.grid_transfer(&mut grids, root, used, false);
                }
                grids.rows.get_mut(&root).expect("grid").chargers = chargers;
            }
            let switched = !switches.is_empty();
            let settlement = self.settlement.as_mut().expect("native settlement");
            let active = self.zones.active.as_deref().unwrap_or("valley");
            for (id, i, name) in switches {
                let map = if id == active {
                    changed = true;
                    &mut self.map
                } else {
                    &mut Arc::make_mut(self.zones.parked.get_mut(&id).expect("registered floor"))
                        .map
                };
                let Some(next) = map.catalog().furniture(&name) else {
                    continue;
                };
                let p = point(map, i);
                let mut cell = map.at(p).expect("device square");
                cell.furniture = Some(next);
                settlement
                    .zones
                    .get_mut(&id)
                    .expect("registered site")
                    .set_tile(map, p, cell);
            }
            if !switched {
                cached = Some(grids);
            }
        }
        changed
    }
}

/// Same orthogonal choices as the BN voltmeter. A cycle does not expand
/// the network, and removing a wire neither creates nor refunds materials.
#[derive(Clone, Debug, Serialize)]
pub struct WirePlan {
    pub from: Node,
    pub to: Node,
    pub connected: bool,
    pub units: u16,
    /// The tiles of the network here and of the one there.
    #[serde(skip)]
    pub sizes: [u16; 2],
    pub meter: bool,
    /// Power needed when no carried voltmeter can do the job.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bionic_cost_j: Option<u64>,
}

impl World<'_> {
    pub fn wire_plan(&self, direction: usize) -> Option<WirePlan> {
        let [dx, dy, dz] = *crate::world::items::uses::wiring::WIRE_OFFSETS.get(direction)?;
        let cost = self.voltmeter_cost_j();
        let meter = cost.is_some_and(|cost| self.bionic_power_j() >= cost);
        let bionic_cost_j = cost.filter(|&cost| cost > 0);
        if let Some(net) = self.networks() {
            let from = net.node(&self.map, self.player)?;
            let to = [from[0] + dx, from[1] + dy, from[2] + dz];
            let &other = net.roots.get(&to)?;
            let current = net.roots[&from];
            let connected = net
                .links
                .binary_search(&[from.min(to), from.max(to)])
                .is_ok();
            if !connected
                && (from[0].div_euclid(180) != to[0].div_euclid(180)
                    || from[1].div_euclid(180) != to[1].div_euclid(180))
            {
                return None;
            }
            let size = |root| net.roots.values().filter(|&&r| r == root).count() as u16;
            let sizes = [size(current), size(other)];
            let units = if current == other {
                0
            } else {
                sizes[0] + sizes[1]
            };
            return Some(WirePlan {
                from,
                to,
                connected,
                units,
                sizes,
                meter,
                bionic_cost_j,
            });
        }
        if !self.local_wiring_enabled() || self.settlement.is_none() {
            return None;
        }
        let from = crate::world::items::uses::wiring::wire_node_at(&self.map, self.player)?;
        let to = [from[0] + dx, from[1] + dy, from[2] + dz];
        let local = self.wiring_networks();
        let edge = [from.min(to), from.max(to)];
        let connected = local.is_some_and(|n| n.links.binary_search(&edge).is_ok());
        if !connected && !crate::world::items::uses::wiring::valid_local_wire_edge(from, to) {
            return None;
        }
        let component = |node: Node| -> (Option<Node>, u16) {
            let Some(root) = local.and_then(|n| n.roots.get(&node).copied()) else {
                return (None, 1);
            };
            let size = local
                .map(|n| n.roots.values().filter(|&&r| r == root).count() as u16)
                .unwrap_or(1);
            (Some(root), size)
        };
        let (left_root, left_size) = component(from);
        let (right_root, right_size) = component(to);
        let units = if left_root.is_some() && left_root == right_root {
            0
        } else {
            left_size.saturating_add(right_size)
        };
        Some(WirePlan {
            from,
            to,
            connected,
            units,
            sizes: [left_size, right_size],
            meter,
            bionic_cost_j,
        })
    }

    /// The cost is the BN add_grid_connection requirement multiplied by
    /// the number of OMTs in the two formerly separate networks.
    pub fn toggle_wire(
        &mut self,
        direction: usize,
        recipes: &crate::crafting::RecipeCatalog,
    ) -> Result<()> {
        let plan = self
            .wire_plan(direction)
            .context("no saved power network in that direction")?;
        ensure!(
            self.hp > 0 && plan.meter,
            "carry a voltmeter to change wiring"
        );
        let mut next = self.clone();
        if let Some(cost) = plan.bionic_cost_j {
            next.drain_bionic_power_j(cost);
        }
        if plan.units > 0 {
            let req = recipes.resolve(&serde_json::json!({"using":"add_grid_connection"}))?;
            next.consume_requirements(recipes, &req, plan.units)?;
        }
        let edge = [plan.from.min(plan.to), plan.from.max(plan.to)];
        if let Some(net) = self.networks() {
            let mut links = net.links.clone();
            match links.binary_search(&edge) {
                Ok(i) => {
                    links.remove(i);
                }
                Err(i) => links.insert(i, edge),
            }
            let wiring = Wiring {
                nodes: net.roots.keys().copied().collect(),
                links,
            };
            let mut networks = Networks::build(wiring)?;
            networks.forest = net.forest.clone();
            next.settlement.as_mut().expect("settlement").networks = Some(networks);
            if next.has_grid_links() {
                next.reconcile_vehicle_power();
            }
        } else {
            let mut links = self
                .wiring_networks()
                .map_or_else(Vec::new, |n| n.links.clone());
            match links.binary_search(&edge) {
                Ok(i) => {
                    links.remove(i);
                }
                Err(i) => links.insert(i, edge),
            }
            next.settlement.as_mut().expect("settlement").networks = if links.is_empty() {
                None
            } else {
                Some(Networks::build_local(links)?)
            };
        }
        next.work(next.elapsed_cost(crate::MOVES_PER_TURN))?;
        *self = next;
        Ok(())
    }
}
