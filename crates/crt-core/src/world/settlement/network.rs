//! BN stores electricity in individual furniture batteries, never on a
//! connected component. Joining or splitting a network changes reachability
//! only. The charged banks stay on their original squares and floors.
use super::{index, point, Device, GridPower, Map, Point, Settlement, Site, World, SECOND};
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
    #[serde(skip)]
    roots: Arc<BTreeMap<Node, Node>>,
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
            roots: Arc::new(roots),
        })
    }

    pub(super) fn restore(
        source: Option<&Self>,
        saved: Option<&Self>,
        elapsed: u64,
    ) -> Result<Option<Self>> {
        ensure!(source.is_some() == saved.is_some(), "changed grid revision");
        let Some((original, updated)) = source.zip(saved) else {
            return Ok(None);
        };
        ensure!(
            elapsed > 0 || original.links == updated.links,
            "changed initial power links"
        );
        Self::build(Wiring {
            nodes: original.roots.keys().copied().collect(),
            links: updated.links.clone(),
        })
        .map(Some)
    }

    fn node(&self, map: &Map<'_>, p: Point) -> Option<Node> {
        let [x, y, z] = map.absolute_position(p)?;
        let node = [x.div_euclid(24), y.div_euclid(24), z];
        self.roots.contains_key(&node).then_some(node)
    }
}

impl Site {
    fn initial_banks(&self, map: &Map<'_>) -> BTreeMap<u32, u32> {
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

    pub(super) fn validate_banks(&self, map: &Map<'_>, native: bool, elapsed: u64) -> Result<()> {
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
                && (elapsed > 0 || *banks == expected)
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
struct Circuit {
    power: GridPower,
    banks: Vec<Bank>,
    devices: Vec<(String, u32, Device)>,
    chargers: Vec<(String, Point, u32)>,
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

    fn transfer(&mut self, settlement: &mut Settlement, amount: u64, charge: bool) {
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
            if used == 0 {
                continue;
            }
            if charge {
                b.stored_kj += used;
                self.power.stored_kj += u64::from(used);
            } else {
                b.stored_kj -= used;
                self.power.stored_kj -= u64::from(used);
            }
            left -= u64::from(used);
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

    fn tick(
        &mut self,
        settlement: &mut Settlement,
        minute: u64,
        switches: &mut Vec<(String, u32, String)>,
    ) {
        let now = minute * 60 * SECOND;
        let calendar = settlement.calendar;
        let ticks = |period: u32| calendar.ticks_between(now - 60 * SECOND, now, u64::from(period));
        let mut production = 0;
        if minute % 10 == 0 {
            production += self.power.solar_watts * 600 / 1000;
        }
        if minute % 5 == 0 {
            production += self.power.wind_watts * 300 / 1000;
        }
        for (_, _, d) in &self.devices {
            if let Device::Steady { kj, period, .. } = d {
                if *kj < 0 {
                    production += u64::from(kj.unsigned_abs()) * ticks(*period);
                }
            }
        }
        self.transfer(settlement, production, true);
        for (zone, i, device) in std::mem::take(&mut self.devices) {
            match device {
                Device::Steady {
                    kj,
                    period,
                    on_empty,
                } if kj > 0 => {
                    let cost = kj as u64 * ticks(period);
                    if let Some(name) = on_empty.filter(|_| self.power.stored_kj < cost) {
                        switches.push((zone, i, name));
                    }
                    self.transfer(settlement, cost, false);
                }
                Device::Watcher { min_kj, powered }
                    if self.power.stored_kj >= u64::from(min_kj) =>
                {
                    switches.push((zone, i, powered));
                }
                _ => {}
            }
        }
    }
}

impl World<'_> {
    pub(in crate::world) fn enable_native_networks(&mut self, wiring: &Wiring) -> Result<()> {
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
        s.networks = Some(Networks::build(wiring.clone())?);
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
        Ok(())
    }

    fn networks(&self) -> Option<&Networks> {
        self.settlement.as_ref()?.networks.as_ref()
    }

    pub fn has_native_networks(&self) -> bool {
        self.networks().is_some()
    }

    fn circuits(&self, now: u64) -> BTreeMap<Node, Circuit> {
        let mut rows = BTreeMap::<Node, Circuit>::new();
        let s = self.settlement.as_ref().expect("active settlement");
        let wiring = s.networks.as_ref().expect("native networks");
        let weather = self
            .environment
            .as_ref()
            .map(|e| self.map.catalog().weather_at(s.calendar, e.seed, now));
        let sun = s.calendar.at(now).solar_light;
        for (id, site) in &s.zones {
            let map = self.zone_map(id).expect("registered floor");
            for (&i, d) in &site.devices {
                let p = point(map, i);
                let Some(node) = wiring.node(map, p) else {
                    continue;
                };
                let c = rows.entry(wiring.roots[&node]).or_default();
                c.power.observe(map, p, d, sun, weather.as_ref());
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

    fn circuit_in(&self, zone: &str, at: Point) -> Option<(Node, Node, Circuit)> {
        let net = self.networks()?;
        let node = net.node(self.zone_map(zone)?, at)?;
        let root = net.roots[&node];
        Some((
            node,
            root,
            self.circuits(self.elapsed_moves)
                .remove(&root)
                .unwrap_or_default(),
        ))
    }

    /// The root of the network of this square and its stored energy.
    pub(super) fn native_store(&self, at: Point) -> Option<([i32; 3], u64)> {
        self.circuit_in(self.active_zone(), at)
            .map(|(_, root, c)| (root, c.power.stored_kj))
    }

    pub(super) fn native_power(&self, zone: &str, at: Point) -> Option<GridPower> {
        self.circuit_in(zone, at).map(|(_, _, c)| c.power)
    }

    /// Coordinates of nodes are absolute overmap tiles. Individual batteries
    /// use absolute map squares so that separate banks on one tile retain ids.
    pub fn network_info(&self, at: Point) -> Option<serde_json::Value> {
        let net = self.networks()?;
        let (node, root, c) = self.circuit_in(self.active_zone(), at)?;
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
        let (_, _, mut c) = self
            .circuit_in(zone.unwrap_or_else(|| self.active_zone()), p)
            .expect("connected device");
        debug_assert!(u64::from(amount) <= c.power.stored_kj);
        c.transfer(
            self.settlement.as_mut().expect("active settlement"),
            u64::from(amount),
            false,
        );
    }

    /// Connected parked floors must advance now. Re-entering a dormant floor
    /// cannot generate the same energy again or consume the same fuel twice.
    pub(super) fn advance_networks(&mut self, start: u64) -> bool {
        if !self.has_native_networks() {
            return false;
        }
        let mut changed = false;
        for minute in start / (60 * SECOND) + 1..=self.elapsed_moves / (60 * SECOND) {
            let mut rows = self.circuits(minute * 60 * SECOND);
            let mut switches = vec![];
            for c in rows.values_mut() {
                c.tick(
                    self.settlement.as_mut().expect("native settlement"),
                    minute,
                    &mut switches,
                );
                for (zone, p, watts) in std::mem::take(&mut c.chargers) {
                    // Carry fractional kJ across minute boundaries without
                    // adding a separate serializable timer for each tile.
                    let energy = |m| u128::from(m) * u128::from(watts) * 60 / 1000;
                    let limit = (energy(minute) - energy(minute - 1)) as u64;
                    let used = self.charge_ground_cells(&zone, p, limit.min(c.power.stored_kj));
                    c.transfer(
                        self.settlement.as_mut().expect("native settlement"),
                        used,
                        false,
                    );
                }
            }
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
    pub meter: bool,
}

impl World<'_> {
    pub fn wire_plan(&self, direction: usize) -> Option<WirePlan> {
        let offset = [
            [0, -1, 0],
            [1, 0, 0],
            [0, 1, 0],
            [-1, 0, 0],
            [0, 0, 1],
            [0, 0, -1],
        ];
        let [dx, dy, dz] = *offset.get(direction)?;
        let net = self.networks()?;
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
        let units = if current == other {
            0
        } else {
            net.roots
                .values()
                .filter(|&&r| r == current || r == other)
                .count() as u16
        };
        let meter = self
            .instances()
            .any(|it| it.position.is_none() && self.item_id(it.kind) == "voltmeter");
        Some(WirePlan {
            from,
            to,
            connected,
            units,
            meter,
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
        if plan.units > 0 {
            let req = recipes.resolve(&serde_json::json!({"using":"add_grid_connection"}))?;
            next.consume_requirements(recipes, &req, plan.units)?;
        }
        let net = self.networks().expect("native wiring");
        let mut links = net.links.clone();
        let edge = [plan.from.min(plan.to), plan.from.max(plan.to)];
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
        next.settlement.as_mut().expect("settlement").networks = Some(Networks::build(wiring)?);
        next.work(next.elapsed_cost(crate::MOVES_PER_TURN))?;
        *self = next;
        Ok(())
    }
}
