//! Each POWER_TRANSFER part in BN has a matching remote endpoint. CRT
//! keeps a single physical spool in the cargo registry for the pair.
use super::{
    grid::{GridCable, GridEntry, Links},
    towing,
    towing::Pull,
    State, Vehicle, VehiclePart, VehicleReport, World, MAX_PARTS, MAX_VEHICLES,
};
use crate::{
    catalog::duration, fingerprint::Fingerprint, world::gates, Outcome, Point, MOVES_PER_TURN,
};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeSet,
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
    /// A tow line instead of a power cable.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub tow: bool,
}

/// One vehicle pulls another. Each end is a part of the cable's kind, and the
/// cable itself is in the cargo registry.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TowLine {
    pub tower: u32,
    pub towed: u32,
    pub item: u64,
    pub cable: String,
    /// The end of the towed vehicle that its hook was on when it was tied.
    pub(super) pull: Pull,
}

impl TowLine {
    pub fn involves(&self, id: u32) -> bool {
        self.tower == id || self.towed == id
    }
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
    /// At most one line for each vehicle, in either role.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    tows: Vec<TowLine>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(super) grid: Vec<GridCable>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(super) entries: Vec<GridEntry>,
    /// A snapshot contains only physical links. Clones share the derived
    /// topology until a cable is attached, removed or dropped on departure.
    #[serde(skip)]
    index: OnceLock<Arc<CableIndex>>,
    /// The decks of one vehicle share their power without a cable.
    #[serde(skip)]
    joins: Vec<[u32; 2]>,
}

#[derive(Debug, Default)]
struct CableIndex {
    neighbors: Vec<Vec<u32>>,
    group: Vec<usize>,
    components: Vec<Vec<u32>>,
}

impl CableIndex {
    fn build(joins: &[[u32; 2]], links: &[VehicleCable]) -> Self {
        let mut index = Self::default();
        let cables = links.iter().map(|link| [link.a, link.b]);
        for [a, b] in joins.iter().copied().chain(cables) {
            let last = a.max(b) as usize;
            if last > MAX_VEHICLES || a == 0 || b == 0 {
                continue;
            }
            if index.neighbors.len() <= last {
                index.neighbors.resize_with(last + 1, Vec::new);
            }
            index.neighbors[a as usize].push(b);
            index.neighbors[b as usize].push(a);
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
            .get_or_init(|| Arc::new(CableIndex::build(&self.joins, &self.links)))
    }

    pub(super) fn members(&self, id: u32) -> Option<&[u32]> {
        if self.links.is_empty() && self.joins.is_empty() {
            return None;
        }
        let index = self.index();
        let group = *index.group.get(id as usize)?;
        index.components.get(group).map(Vec::as_slice)
    }

    pub(super) fn components(&self) -> &[Vec<u32>] {
        if self.links.is_empty() && self.joins.is_empty() {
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
    /// Call after the decks of a vehicle change.
    pub(super) fn join_decks(&mut self) {
        let joins = self.joined_decks();
        if let Some(cables) = self.cables.as_mut().filter(|c| c.joins != joins) {
            cables.joins = joins;
            cables.index.take();
        }
    }

    pub(super) fn tows(&self) -> &[TowLine] {
        self.cables.as_ref().map_or(&[], |c| &c.tows)
    }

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
            tows: vec![],
            grid: vec![],
            entries: vec![],
            index: OnceLock::new(),
            joins: vec![],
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
                .is_some_and(|it| {
                    let cable = self.item_id(it.kind);
                    it.count == 1
                        && (self.spool(cable).is_some() || self.tow_spool(cable).is_some())
                })
    }

    /// Moves to take a tow line off, or `None` if this is no tow cable or the
    /// game has no towing.
    fn tow_spool(&self, cable: &str) -> Option<u32> {
        let part = self.fleet.as_ref()?.data.parts().get(cable)?;
        let item = self.map.catalog().item_definition(cable)?;
        if !self.in_wave(gates::VEH_TOW)
            || part.item != cable
            || !part.flags.contains("TOW_CABLE")
            || !item.flags.contains("CABLE_SPOOL")
            || !item.flags.contains("TOW_CABLE")
            || !item.use_actions.contains("TOW_ATTACH")
            || item.count_by_charges
        {
            return None;
        }
        match part.requirements["removal"].get("time") {
            Some(n) if n.is_u64() => u32::try_from(n.as_u64()?).ok(),
            Some(time) => u32::try_from(duration(time)?)
                .ok()?
                .checked_mul(MOVES_PER_TURN),
            None => Some(MOVES_PER_TURN),
        }
    }

    pub fn is_tow_cable(&self, id: u64) -> bool {
        self.vehicle_cables_enabled()
            && self
                .instance(id)
                .or_else(|| self.cargo_item(id))
                .is_some_and(|it| self.tow_spool(self.item_id(it.kind)).is_some())
    }

    pub fn vehicle_tows(&self) -> &[TowLine] {
        self.fleet.as_ref().map_or(&[], |f| f.state.tows())
    }

    pub(super) fn tows_mut(&mut self) -> &mut Vec<TowLine> {
        &mut self
            .fleet
            .as_mut()
            .and_then(|f| f.state.cables.as_mut())
            .expect("cables enabled")
            .tows
    }

    /// The lines that can be taken off or put on from this vehicle, which is
    /// the one that will pull.
    fn tow_options(&self, v: &Vehicle) -> Vec<CableOption> {
        let mut result = Vec::new();
        // The line moves the lowest deck, which has the wheels.
        if v.is_upper_deck() {
            return result;
        }
        let beside =
            |at: Point| self.player.x.abs_diff(at.x) <= 1 && self.player.y.abs_diff(at.y) <= 1;
        if let Some(line) = self.vehicle_tows().iter().find(|t| t.involves(v.id)) {
            let other = if line.tower == v.id {
                line.towed
            } else {
                line.tower
            };
            let here = v.tow_hook().filter(|&(_, at)| beside(at));
            let there = self.vehicle(other).and_then(Vehicle::tow_hook);
            if let (Some((_, from)), Some((_, to))) = (here, there) {
                result.push(CableOption {
                    other,
                    item: line.item,
                    cable: line.cable.clone(),
                    disconnect: true,
                    distance: u32::from(self.distance_to(from, to)),
                    reach: u32::from(towing::SNAP - 1),
                    tow: true,
                });
            }
            return result;
        }
        let spools = self
            .instances()
            .filter(|it| {
                self.in_bag_or_hand(it)
                    && it.count == 1
                    && self.conjured_seconds(it.id).is_none()
                    && self.tow_spool(self.item_id(it.kind)).is_some()
            })
            .collect::<Vec<_>>();
        // A healthy hook part without a line, as a BN import brings it, is a
        // line already. Vehicle work takes it off.
        let free = |v: &Vehicle| {
            v.parts.len() < MAX_PARTS
                && !v
                    .parts
                    .iter()
                    .any(|p| p.hp > 0 && !p.systems.tow_hook && self.tow_spool(&p.part).is_some())
        };
        if spools.is_empty() || !free(v) {
            return result;
        }
        let taken = |id| self.vehicle_tows().iter().any(|t| t.involves(id));
        for remote in self.vehicles().filter(|b| {
            b.id != v.id
                && !b.is_upper_deck()
                && b.zone == v.zone
                && b.speed == 0
                && b.folded_item.is_none()
                && free(b)
                && !taken(b.id)
        }) {
            let reach = u32::from(towing::SNAP - 1);
            let Some(pair) = self
                .cable_mounts(v, remote)
                .filter(|pair| pair.distance <= reach)
            else {
                continue;
            };
            for it in &spools {
                result.push(CableOption {
                    other: remote.id,
                    item: it.id,
                    cable: self.item_id(it.kind).into(),
                    disconnect: false,
                    distance: pair.distance,
                    reach,
                    tow: true,
                });
            }
        }
        result
    }

    /// Change the lines of the copy `self` and return the moves it takes.
    fn tow_action(&mut self, id: u32, option: &CableOption) -> Result<u32> {
        if option.disconnect {
            // BN removes a part without room for it: what cannot be carried
            // stays on the ground.
            let zone = self.active_zone().to_owned();
            self.drop_stored_items(&zone, self.player, std::iter::once(option.item));
            let _ = self.pickup(option.item);
            self.tows_mut().retain(|t| t.item != option.item);
            for end in [id, option.other] {
                self.vehicle_mut(end).unhook();
            }
            return self.tow_spool(&option.cable).context("invalid tow cable");
        }
        let pair = self
            .cable_mounts(
                self.vehicle(id).context("missing vehicle")?,
                self.vehicle(option.other)
                    .context("missing tow destination")?,
            )
            .context("mount out of reach")?;
        let hp = self
            .fleet
            .as_ref()
            .and_then(|f| f.data.parts().get(&option.cable))
            .context("invalid tow cable")?
            .durability;
        self.store_cargo(option.item)?;
        let hook_id = self
            .fleet
            .as_ref()
            .and_then(|f| f.data.part_id(&option.cable));
        for (end, mount) in [(id, pair.local), (option.other, pair.remote)] {
            let v = self.vehicle_mut(end);
            // A broken hook of the same kind would share the new one's slot.
            while let Some(stub) = v
                .parts
                .iter()
                .position(|p| p.hp == 0 && p.offset == mount && p.part == option.cable)
            {
                v.release_mount(stub)?;
                v.parts.remove(stub);
            }
            let mut hook = VehiclePart::new(option.cable.clone(), mount, hp);
            hook.part_id = super::PartCache(hook_id);
            hook.systems.tow_hook = true;
            v.parts.push(hook);
        }
        self.refresh_vehicle_sight();
        let pull = self
            .vehicle(option.other)
            .and_then(Vehicle::pulled_by)
            .context("missing tow hook")?;
        self.tows_mut().push(TowLine {
            tower: id,
            towed: option.other,
            item: option.item,
            cable: option.cable.clone(),
            pull,
        });
        // BN's set_cable_active charges 15 moves for each end.
        Ok(30)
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

    /// Take every cable and tow line off a vehicle that leaves, with its seat
    /// and the hand that holds it.
    pub(in crate::world) fn release_vehicle_lines(&mut self, id: u32) {
        let tied: Vec<u32> = self
            .vehicle_tows()
            .iter()
            .filter(|t| t.tower == id || t.towed == id)
            .map(|t| if t.tower == id { t.towed } else { t.tower })
            .collect();
        if !tied.is_empty() {
            self.tows_mut().retain(|t| t.tower != id && t.towed != id);
        }
        for other in tied {
            self.vehicle_mut(other).unhook();
        }
        let Some(fleet) = self.fleet.as_mut() else {
            return;
        };
        if let Some(cables) = &mut fleet.state.cables {
            if cables.links.iter().any(|c| c.other(id).is_some()) {
                cables.unlink(|c| c.other(id).is_some());
            }
        }
        if fleet.state.boarded == Some(id) {
            fleet.state.boarded = None;
            fleet.state.passenger_only = false;
            fleet.state.passengers.clear();
        }
        if fleet.state.grab.is_some_and(|g| g.vehicle == id) {
            fleet.state.grab = None;
        }
    }

    pub fn vehicle_has_cables(&self, id: u32) -> bool {
        let Some(fleet) = &self.fleet else {
            return false;
        };
        // What joins the decks of one vehicle is no cable.
        fleet.state.cables.as_ref().is_some_and(|c| {
            fleet.state.decks(id).any(|v| {
                c.links.iter().any(|link| link.a == v.id || link.b == v.id)
                    || c.grid.iter().any(|g| g.vehicle == v.id)
            })
        })
    }

    /// The local clip must be reachable. For each other parked chassis,
    /// choose its nearest mount, breaking ties by original part order.
    fn cable_mounts(&self, a: &Vehicle, b: &Vehicle) -> Option<Mounts> {
        let mut seen = BTreeSet::new();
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

    /// Power cables first, then tow lines.
    pub fn vehicle_cable_options(&self, id: u32) -> Vec<CableOption> {
        let Some(v) = self.vehicle(id).filter(|v| {
            self.vehicle_cables_enabled()
                && self.hp > 0
                && !self.grabbed()
                && v.speed == 0
                && self.nearby(v)
                && self.boarded_vehicle().map_or(true, |other| other.id == id)
        }) else {
            return Vec::new();
        };
        let mut result = self.power_cable_options(v);
        result.extend(self.tow_options(v));
        result
    }

    fn power_cable_options(&self, v: &Vehicle) -> Vec<CableOption> {
        let id = v.id;
        let mut result = Vec::new();
        let mut connected = BTreeSet::new();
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
                    tow: false,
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
                    tow: false,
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
                        tow: false,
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
        let moves = if option.tow {
            if option.disconnect {
                report.produced.push(option.item);
            }
            next.tow_action(id, &option)?
        } else if option.disconnect {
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
        let Some(v) = self.vehicle(id) else {
            return vec![];
        };
        if !v.has_decks() {
            return self.shed_deck_cables(id);
        }
        let ids = self.deck_ids(id);
        let mut shed = Vec::new();
        for deck_id in ids {
            shed.extend(self.shed_deck_cables(deck_id));
        }
        shed
    }

    fn shed_deck_cables(&mut self, id: u32) -> Vec<u64> {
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
        cargo: &mut BTreeSet<u64>,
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
            // A tow line can come only from the import itself.
            ensure!(
                cables.tows == self.vehicle_tows(),
                "tow line before the first action"
            );
        }
        self.validate_tow_lines(saved, &cables.tows, cargo)?;
        let endpoint = |id: u32| {
            id.checked_sub(1)
                .and_then(|i| saved.vehicles.get(i as usize))
                .filter(|v| v.folded_item.is_none() && v.speed == 0)
                .context("missing or moving cable endpoint")
        };
        let mut pairs = BTreeSet::new();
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

    fn validate_tow_lines(
        &self,
        saved: &State,
        lines: &[TowLine],
        cargo: &mut BTreeSet<u64>,
    ) -> Result<()> {
        ensure!(
            lines.is_empty() || self.in_wave(gates::VEH_TOW),
            "tow line needs the rules of its wave"
        );
        let mut taken = BTreeSet::new();
        for line in lines {
            let end = |id: u32| {
                id.checked_sub(1)
                    .and_then(|i| saved.vehicles.get(i as usize))
                    .filter(|v| v.folded_item.is_none())
                    .context("missing tow endpoint")
            };
            let (tower, towed) = (end(line.tower)?, end(line.towed)?);
            let hooked = |v: &Vehicle| {
                let mut hooks = v.parts.iter().filter(|p| p.systems.tow_hook && p.hp > 0);
                hooks.next().is_some_and(|p| p.part == line.cable) && hooks.next().is_none()
            };
            ensure!(
                taken.insert(line.tower)
                    && taken.insert(line.towed)
                    && tower.zone == towed.zone
                    && hooked(tower)
                    && hooked(towed)
                    && self.tow_spool(&line.cable).is_some()
                    && cargo.insert(line.item)
                    && self
                        .cargo_item(line.item)
                        .is_some_and(|it| it.count == 1 && self.item_id(it.kind) == line.cable),
                "invalid tow line or physical cable"
            );
        }
        Ok(())
    }
}
