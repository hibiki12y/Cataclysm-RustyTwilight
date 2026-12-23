//! Each POWER_TRANSFER part in BN has a matching remote endpoint. CRT
//! keeps a single physical spool in the cargo registry for the pair.
use super::{
    grid::{GridCable, GridEntry, Links},
    State, Vehicle, VehicleReport, World, MAX_VEHICLES,
};
use crate::{catalog::duration, fingerprint::Fingerprint, Outcome, MOVES_PER_TURN};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
    sync::{Arc, OnceLock},
};

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct CableOption {
    pub other: u32,
    pub item: u64,
    pub cable: String,
    pub disconnect: bool,
    pub distance: u32,
    pub reach: u32,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VehicleCable {
    pub a: u32,
    pub b: u32,
    pub mount_a: [i16; 2],
    pub mount_b: [i16; 2],
    pub item: u64,
    pub cable: String,
    pub reach: u32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Cables {
    rules: u64,
    links: Vec<VehicleCable>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(super) grid: Vec<GridCable>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(super) entries: Vec<GridEntry>,
    /// A snapshot contains only physical links. Clones share the derived
    /// topology until a cable is attached, removed or dropped on departure.
    #[serde(skip)]
    index: OnceLock<Arc<CableIndex>>,
}

#[derive(Debug, Default)]
struct CableIndex {
    neighbors: Vec<Vec<u32>>,
    group: Vec<usize>,
    components: Vec<Vec<u32>>,
}

impl CableIndex {
    fn build(links: &[VehicleCable]) -> Self {
        let mut index = Self::default();
        for link in links {
            let last = link.a.max(link.b) as usize;
            if last > MAX_VEHICLES || link.a == 0 || link.b == 0 {
                continue;
            }
            if index.neighbors.len() <= last {
                index.neighbors.resize_with(last + 1, Vec::new);
            }
            index.neighbors[link.a as usize].push(link.b);
            index.neighbors[link.b as usize].push(link.a);
        }
        let mut seen = vec![false; index.neighbors.len()];
        index.group.resize(seen.len(), usize::MAX);
        for root in 1..seen.len() {
            if seen[root] || index.neighbors[root].is_empty() {
                continue;
            }
            let mut members = index.visit(root as u32, &mut seen);
            // Simultaneous accessory loads run in fleet order. Transfers
            // still use the attachment order in each neighbor list.
            members.sort_unstable();
            for &id in &members {
                index.group[id as usize] = index.components.len();
            }
            index.components.push(members);
        }
        index
    }

    fn visit(&self, id: u32, seen: &mut [bool]) -> Vec<u32> {
        let mut queue = vec![id];
        seen[id as usize] = true;
        let mut i = 0;
        while i < queue.len() {
            for &next in &self.neighbors[queue[i] as usize] {
                if let Some(mark) = seen.get_mut(next as usize) {
                    if !*mark {
                        *mark = true;
                        queue.push(next);
                    }
                }
            }
            i += 1;
        }
        queue
    }
}

impl Cables {
    fn index(&self) -> &CableIndex {
        self.index
            .get_or_init(|| Arc::new(CableIndex::build(&self.links)))
    }

    pub(super) fn members(&self, id: u32) -> Option<&[u32]> {
        if self.links.is_empty() {
            return None;
        }
        let index = self.index();
        let group = *index.group.get(id as usize)?;
        index.components.get(group).map(Vec::as_slice)
    }

    pub(super) fn components(&self) -> &[Vec<u32>] {
        if self.links.is_empty() {
            &[]
        } else {
            &self.index().components
        }
    }

    pub(super) fn links(&self) -> &[VehicleCable] {
        &self.links
    }

    /// Remove vehicle cables. A grid cable keeps its place among the parts.
    fn unlink(&mut self, gone: impl Fn(&VehicleCable) -> bool) {
        for grid in &mut self.grid {
            let before = self
                .links
                .iter()
                .filter(|c| c.other(grid.vehicle).is_some())
                .take(usize::from(grid.rank))
                .filter(|c| gone(c))
                .count();
            grid.rank -= before as u16;
        }
        self.links_mut().retain(|c| !gone(c));
    }

    fn links_mut(&mut self) -> &mut Vec<VehicleCable> {
        self.index.take();
        &mut self.links
    }
}

impl VehicleCable {
    fn other(&self, id: u32) -> Option<u32> {
        if self.a == id {
            Some(self.b)
        } else {
            (self.b == id).then_some(self.a)
        }
    }
    fn mount(&self, id: u32) -> [i16; 2] {
        if self.a == id {
            self.mount_a
        } else {
            self.mount_b
        }
    }
}

impl State {
    /// The vehicle cables as the start of a walk that also visits grids.
    pub(super) fn car_links(&self) -> Links {
        Links::new(
            self.cables
                .as_ref()
                .map_or_else(Vec::new, |c| c.index().neighbors.clone()),
        )
    }

    /// The first visit wins, including in a cycle. Preserve attachment order
    /// within each depth, independent of hash iteration or the driver's id.
    pub(in crate::world) fn power_order(&self, id: u32) -> Vec<u32> {
        self.cable_order(id, self.vehicles.len())
    }

    fn cable_order(&self, id: u32, vehicles: usize) -> Vec<u32> {
        let Some(cables) = self.cables.as_ref().filter(|c| c.members(id).is_some()) else {
            return vec![id];
        };
        let index = cables.index();
        let size = index.neighbors.len().min(vehicles + 1);
        if id as usize >= size {
            return vec![id];
        }
        index.visit(id, &mut vec![false; size])
    }
}

struct Mounts {
    local: [i16; 2],
    remote: [i16; 2],
    distance: u32,
}

impl World<'_> {
    pub(super) fn spool(&self, cable: &str) -> Option<(u32, u32)> {
        let part = self.fleet.as_ref()?.data.parts().get(cable)?;
        let item = self.map.catalog().item_definition(cable)?;
        if part.item != cable
            || !part.flags.contains("POWER_TRANSFER")
            || !item.flags.contains("CABLE_SPOOL")
            || !item.use_actions.contains("CABLE_ATTACH")
            || item.count_by_charges
            || item.tool_capacity == 0
        {
            return None;
        }
        let moves = match part.requirements["removal"].get("time") {
            Some(n) if n.is_u64() => u32::try_from(n.as_u64()?).ok()?,
            Some(time) => u32::try_from(duration(time)?)
                .ok()?
                .checked_mul(MOVES_PER_TURN)?,
            None => MOVES_PER_TURN,
        };
        Some((item.tool_capacity, moves))
    }

    pub fn enable_vehicle_cables(&mut self) -> Result<()> {
        let fleet = self.fleet.as_ref().context("vehicles disabled")?;
        ensure!(
            self.hp > 0
                && self.elapsed_moves == 0
                && fleet.state.vehicles.is_empty()
                && fleet.state.cables.is_none(),
            "enable power cables before placing vehicles"
        );
        let mut hash = Fingerprint::new();
        for name in fleet.data.parts().keys() {
            if let Some(rule) = self.spool(name) {
                hash.record(&(name, rule))?;
            }
        }
        self.fleet.as_mut().expect("enabled").state.cables = Some(Cables {
            rules: hash.finish(),
            links: vec![],
            grid: vec![],
            entries: vec![],
            index: OnceLock::new(),
        });
        Ok(())
    }

    pub fn vehicle_cables_enabled(&self) -> bool {
        self.fleet
            .as_ref()
            .is_some_and(|f| f.state.cables.is_some())
    }

    /// Both an installed spool and a recovered item use the same rule.
    pub fn is_vehicle_cable(&self, id: u64) -> bool {
        self.vehicle_cables_enabled()
            && self
                .instance(id)
                .or_else(|| self.cargo_item(id))
                .is_some_and(|it| it.count == 1 && self.spool(self.item_id(it.kind)).is_some())
    }

    pub fn vehicle_cables(&self) -> &[VehicleCable] {
        self.fleet
            .as_ref()
            .and_then(|f| f.state.cables.as_ref())
            .map_or(&[], |c| &c.links)
    }

    fn cables_mut(&mut self) -> &mut Vec<VehicleCable> {
        self.fleet
            .as_mut()
            .and_then(|f| f.state.cables.as_mut())
            .expect("cables enabled")
            .links_mut()
    }

    fn cables_state_mut(&mut self) -> &mut Cables {
        self.fleet
            .as_mut()
            .and_then(|f| f.state.cables.as_mut())
            .expect("cables enabled")
    }

    pub fn vehicle_has_cables(&self, id: u32) -> bool {
        self.fleet
            .as_ref()
            .and_then(|f| f.state.cables.as_ref())
            .is_some_and(|c| c.members(id).is_some() || c.grid.iter().any(|g| g.vehicle == id))
    }

    /// The local clip must be reachable. For each other parked chassis,
    /// choose its nearest mount, breaking ties by original part order.
    fn cable_mounts(&self, a: &Vehicle, b: &Vehicle) -> Option<Mounts> {
        let mut seen = HashSet::new();
        let mut best: Option<Mounts> = None;
        for part in &a.parts {
            let p = a.position(part.offset)?;
            if self.player.x.abs_diff(p.x) > 1
                || self.player.y.abs_diff(p.y) > 1
                || !seen.insert(part.offset)
            {
                continue;
            }
            for other in &b.parts {
                let distance = u32::from(self.distance_to(p, b.position(other.offset)?));
                if best.as_ref().map_or(true, |pair| distance < pair.distance) {
                    best = Some(Mounts {
                        local: part.offset,
                        remote: other.offset,
                        distance,
                    });
                }
            }
        }
        best
    }

    pub fn vehicle_cable_options(&self, id: u32) -> Vec<CableOption> {
        let mut result = Vec::new();
        let Some(v) = self.vehicle(id).filter(|v| {
            self.vehicle_cables_enabled()
                && self.hp > 0
                && !self.grabbed()
                && v.speed == 0
                && self.nearby(v)
                && self.boarded_vehicle().map_or(true, |other| other.id == id)
        }) else {
            return result;
        };
        let mut connected = HashSet::new();
        for link in self.vehicle_cables() {
            let Some(other) = link.other(id) else {
                continue;
            };
            connected.insert(other);
            let Some(from) = v.position(link.mount(id)) else {
                continue;
            };
            let Some(to) = self
                .vehicle(other)
                .and_then(|b| b.position(link.mount(other)))
            else {
                continue;
            };
            if from.x.abs_diff(self.player.x) <= 1 && from.y.abs_diff(self.player.y) <= 1 {
                result.push(CableOption {
                    other,
                    item: link.item,
                    cable: link.cable.clone(),
                    disconnect: true,
                    distance: u32::from(self.distance_to(from, to)),
                    reach: link.reach,
                });
            }
        }
        // A grid cable has no far vehicle: it names its own.
        for c in self.grid_cables().iter().filter(|c| c.vehicle == id) {
            let Some(from) = v.position(c.mount) else {
                continue;
            };
            if from.x.abs_diff(self.player.x) <= 1 && from.y.abs_diff(self.player.y) <= 1 {
                result.push(CableOption {
                    other: id,
                    item: c.item,
                    cable: c.cable.clone(),
                    disconnect: true,
                    distance: 0,
                    reach: self.spool(&c.cable).map_or(0, |s| s.0),
                });
            }
        }
        if self.vehicle_cables().len() >= MAX_VEHICLES {
            return result;
        }
        let spools = self
            .instances()
            .filter_map(|it| {
                if it.position.is_some()
                    || it.equipped
                    || it.count != 1
                    || self.conjured_seconds(it.id).is_some()
                {
                    return None;
                }
                let cable = self.item_id(it.kind);
                let (reach, _) = self.spool(cable)?;
                Some((it.id, cable, reach))
            })
            .collect::<Vec<_>>();
        if spools.is_empty() {
            return result;
        }
        for remote in self.vehicles().filter(|b| {
            b.id != id && b.zone == v.zone && b.speed == 0 && !connected.contains(&b.id)
        }) {
            let Some(pair) = self.cable_mounts(v, remote) else {
                continue;
            };
            for &(item, cable, reach) in &spools {
                if pair.distance <= reach {
                    result.push(CableOption {
                        other: remote.id,
                        item,
                        cable: cable.into(),
                        disconnect: false,
                        distance: pair.distance,
                        reach,
                    });
                }
            }
        }
        result
    }

    pub fn vehicle_cable_action(&mut self, id: u32, option: CableOption) -> Result<VehicleReport> {
        ensure!(
            self.vehicle_cable_options(id).contains(&option),
            "invalid or stale cable choice"
        );
        let mut next = self.clone();
        next.clear_action_feedback();
        next.reset_aim();
        let mut report = VehicleReport::default();
        let moves = if option.disconnect {
            next.retrieve_cargo(option.item)?;
            if option.other == id {
                next.detach_grid_cables(&[option.item]);
            } else {
                next.cables_state_mut().unlink(|c| c.item == option.item);
            }
            report.produced.push(option.item);
            self.spool(&option.cable).context("invalid cable")?.1
        } else {
            let pair = self
                .cable_mounts(
                    self.vehicle(id).context("missing vehicle")?,
                    self.vehicle(option.other)
                        .context("missing cable destination")?,
                )
                .context("mount out of reach")?;
            next.store_cargo(option.item)?;
            next.cables_mut().push(VehicleCable {
                a: id,
                b: option.other,
                mount_a: pair.local,
                mount_b: pair.remote,
                item: option.item,
                cable: option.cable,
                reach: option.reach,
            });
            // BN's set_cable_active charges 15 moves for each clip.
            30
        };
        next.reconcile_vehicle_power();
        let elapsed = moves.saturating_add(next.trap_delay());
        next.advance_clock(Outcome::Waited, elapsed, elapsed, next.load());
        report.elapsed = next.elapsed_moves - self.elapsed_moves;
        *self = next;
        Ok(report)
    }

    /// UNMOUNT_ON_MOVE drops one spool at the departing mount, including
    /// on a zone crossing. Remove the remote end before drawing power again.
    pub(in crate::world) fn shed_vehicle_cables(&mut self, id: u32) -> Vec<u64> {
        let Some(v) = self.vehicle(id).filter(|_| self.vehicle_has_cables(id)) else {
            return vec![];
        };
        let zone = v.zone.clone();
        let grid = self
            .grid_cables()
            .iter()
            .filter(|c| c.vehicle == id)
            .map(|c| (c.item, v.position(c.mount).expect("mounted cable")))
            .collect::<Vec<_>>();
        let mut drops = self
            .vehicle_cables()
            .iter()
            .filter(|c| c.other(id).is_some())
            .map(|c| (c.item, v.position(c.mount(id)).expect("mounted cable")))
            .collect::<Vec<_>>();
        self.detach_grid_cables(&grid.iter().map(|g| g.0).collect::<Vec<_>>());
        drops.extend(grid);
        self.cables_state_mut().unlink(|c| c.other(id).is_some());
        for &(item, at) in &drops {
            self.drop_stored_items(&zone, at, std::iter::once(item));
        }
        self.reconcile_vehicle_power();
        drops.into_iter().map(|(item, _)| item).collect()
    }

    /// Native cooling switches are read before the fleet has been installed.
    pub(in crate::world) fn imported_cable_power(&self, area: &[Vehicle], id: u32) -> bool {
        let Some(first) = area.first() else {
            return false;
        };
        self.fleet.as_ref().is_some_and(|fleet| {
            fleet
                .state
                .cable_order(id, MAX_VEHICLES)
                .into_iter()
                .any(|source| {
                    source
                        .checked_sub(first.id)
                        .and_then(|i| area.get(i as usize))
                        .is_some_and(|v| v.battery_j > 0)
                })
        })
    }

    pub(in crate::world) fn import_vehicle_cable(&mut self, mut link: VehicleCable) -> Result<()> {
        ensure!(
            self.vehicle_cables_enabled(),
            "BN vehicle cables require cable rules"
        );
        link.reach = self.spool(&link.cable).context("invalid BN power cable")?.0;
        self.store_cargo(link.item)?;
        self.cables_mut().push(link);
        Ok(())
    }

    pub(super) fn validate_vehicle_cables(
        &self,
        saved: &State,
        cargo: &mut HashSet<u64>,
    ) -> Result<()> {
        let rules = self.fleet.as_ref().and_then(|f| f.state.cables.as_ref());
        ensure!(
            rules.map(|c| c.rules) == saved.cables.as_ref().map(|c| c.rules),
            "vehicle cable rules changed"
        );
        let Some(cables) = saved.cables.as_ref() else {
            return Ok(());
        };
        ensure!(
            cables.links.len() <= MAX_VEHICLES,
            "too many vehicle cables"
        );
        if self.elapsed_moves == 0 && self.map.native.is_some() {
            // Even another reachable mount can redirect the next draw.
            // Before the first action both clips and each battery still
            // belong to the imported fleet.
            ensure!(
                cables.links == self.vehicle_cables()
                    && self.vehicles().all(|original| saved
                        .vehicles
                        .get(original.id as usize - 1)
                        .is_some_and(|v| v.battery_j == original.battery_j)),
                "changed original vehicle cable or battery"
            );
        }
        let endpoint = |id: u32| {
            id.checked_sub(1)
                .and_then(|i| saved.vehicles.get(i as usize))
                .filter(|v| v.folded_item.is_none() && v.speed == 0)
                .context("missing or moving cable endpoint")
        };
        let mut pairs = HashSet::new();
        for link in &cables.links {
            let a = endpoint(link.a)?;
            let b = endpoint(link.b)?;
            let p = a.position(link.mount_a).context("cable outside map")?;
            let q = b.position(link.mount_b).context("cable outside map")?;
            ensure!(
                a.id != b.id
                    && a.zone == b.zone
                    && a.occupies(p)
                    && b.occupies(q)
                    && pairs.insert((a.id.min(b.id), a.id.max(b.id)))
                    && self
                        .spool(&link.cable)
                        .is_some_and(|(reach, _)| reach == link.reach)
                    && u32::from(self.distance_to(p, q)) <= link.reach
                    && cargo.insert(link.item)
                    && self
                        .cargo_item(link.item)
                        .is_some_and(|it| it.count == 1 && self.item_id(it.kind) == link.cable),
                "invalid vehicle cable or physical spool"
            );
        }
        self.validate_grid_links(saved, cargo)
    }
}
