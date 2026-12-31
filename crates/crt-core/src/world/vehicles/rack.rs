//! Bike racks (`BIKE_RACK_VEH`): store a small adjacent single-tile-wide
//! vehicle on a carrier's rack parts without removing it from the fleet, so
//! its id, parts, damage, fuel, liquids, cargo, battery, and system state
//! remain intact until unloaded.
use std::collections::{BTreeSet, VecDeque};

use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};

use super::fittings::permit;
use super::{
    systems::{Case, System},
    Vehicle, VehicleCatalog, World,
};
use crate::{world::gates, Direction, Point};

/// Saved mount metadata on a racked vehicle. Left out of snapshots while the
/// vehicle stands on the ground.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct RackMount {
    /// Fleet id of the carrier vehicle holding this vehicle.
    pub carrier: u32,
    /// Sorted unique indices of the carrier's `BIKE_RACK_VEH` parts.
    pub parts: Vec<usize>,
}

pub(super) const ROW: System = System {
    name: "racked",
    wave: gates::VEH_RACK,
    check: Some(check_racked),
    ..System::NONE
};

fn is_rack_part(v: &Vehicle, data: &VehicleCatalog, idx: usize) -> bool {
    v.parts
        .get(idx)
        .is_some_and(|p| p.hp > 0 && data.parts()[&p.part].flags.contains("BIKE_RACK_VEH"))
}

fn check_racked(case: &Case<'_, '_>) -> Result<()> {
    let v = case.vehicle;
    let Some(mount) = &v.systems.racked else {
        return Ok(());
    };
    ensure!(
        mount.carrier != v.id
            && v.folded_item.is_none()
            && !v.engine_on
            && v.speed == 0
            && case.saved.boarded != Some(v.id)
            && !mount.parts.is_empty(),
        "invalid racked vehicle state"
    );
    let carrier = case
        .saved
        .vehicles
        .get(mount.carrier.checked_sub(1).context("bad rack carrier")? as usize)
        .context("missing rack carrier")?;
    ensure!(
        carrier.id == mount.carrier
            && carrier.folded_item.is_none()
            && carrier.systems.racked.is_none()
            && !carrier.has_decks()
            && carrier.zone == v.zone,
        "invalid rack carrier"
    );
    let mut seen_parts = BTreeSet::new();
    for &idx in &mount.parts {
        ensure!(
            idx < carrier.parts.len()
                && case.data.parts()[&carrier.parts[idx].part]
                    .flags
                    .contains("BIKE_RACK_VEH")
                && seen_parts.insert(idx),
            "invalid rack part index"
        );
    }
    // Ensure no two racked vehicles claim the same part on the same carrier.
    for other in &case.saved.vehicles {
        if other.id == v.id {
            continue;
        }
        if let Some(other_mount) = &other.systems.racked {
            if other_mount.carrier == mount.carrier {
                ensure!(
                    other_mount.parts.iter().all(|p| !seen_parts.contains(p)),
                    "duplicate bike rack occupancy"
                );
            }
        }
    }
    Ok(())
}

/// Distinct map coordinates `(y, x)` occupied by `v`.
fn vehicle_points(v: &Vehicle) -> BTreeSet<(u16, u16)> {
    v.parts
        .iter()
        .filter_map(|p| v.position(p.offset).map(|pt| (pt.y, pt.x)))
        .collect()
}

fn is_part_occupied(vehicles: &[Vehicle], carrier_id: u32, part_idx: usize) -> bool {
    vehicles.iter().any(|v| {
        v.systems
            .racked
            .as_ref()
            .is_some_and(|m| m.carrier == carrier_id && m.parts.contains(&part_idx))
    })
}

/// BFS connected, unbroken, currently empty `BIKE_RACK_VEH` parts starting from
/// `start_part`.
fn rack_line(
    vehicles: &[Vehicle],
    carrier: &Vehicle,
    data: &VehicleCatalog,
    start: usize,
) -> Vec<usize> {
    if !is_rack_part(carrier, data, start) || is_part_occupied(vehicles, carrier.id, start) {
        return Vec::new();
    }
    let Some(start_pos) = carrier.position(carrier.parts[start].offset) else {
        return Vec::new();
    };
    let mut visited = BTreeSet::new();
    let mut queue = VecDeque::new();
    visited.insert(start);
    queue.push_back((start, start_pos));
    while let Some((_, pos)) = queue.pop_front() {
        for (idx, part) in carrier.parts.iter().enumerate() {
            if visited.contains(&idx)
                || !is_rack_part(carrier, data, idx)
                || is_part_occupied(vehicles, carrier.id, idx)
            {
                continue;
            }
            let Some(other_pos) = carrier.position(part.offset) else {
                continue;
            };
            let manhattan = other_pos.x.abs_diff(pos.x) + other_pos.y.abs_diff(pos.y);
            if manhattan == 1 && visited.insert(idx) {
                queue.push_back((idx, other_pos));
            }
        }
    }
    visited.into_iter().collect()
}

const CARDINAL: [(i32, i32); 4] = [(1, 0), (-1, 0), (0, 1), (0, -1)];

fn shifted(p: Point, dx: i32, dy: i32) -> Option<Point> {
    Some(Point {
        x: (i32::from(p.x) + dx).try_into().ok()?,
        y: (i32::from(p.y) + dy).try_into().ok()?,
    })
}

/// Match a candidate vehicle against the available rack line. Returns the
/// distinct rack part indices adjacent to each occupied tile of `cand`, sorted.
fn match_rack_candidate(carrier: &Vehicle, line: &[usize], cand: &Vehicle) -> Option<Vec<usize>> {
    let tiles = vehicle_points(cand);
    if tiles.is_empty() || tiles.len() > line.len() {
        return None;
    }
    // Check that each cardinal direction from the rack line covers all tiles
    // of `cand` (matches BN `try_to_rack_nearby_vehicle`: single-tile-wide).
    for &(dx, dy) in &CARDINAL {
        let mut matched = BTreeSet::new();
        let mut covered = 0usize;
        for &(ty, tx) in &tiles {
            let tile = Point { x: tx, y: ty };
            let Some(rack_pos) = shifted(tile, -dx, -dy) else {
                matched.clear();
                break;
            };
            let Some(&rack_idx) = line.iter().find(|&&idx| {
                !matched.contains(&idx)
                    && carrier.position(carrier.parts[idx].offset) == Some(rack_pos)
            }) else {
                matched.clear();
                break;
            };
            matched.insert(rack_idx);
            covered += 1;
        }
        if covered == tiles.len() {
            return Some(matched.into_iter().collect());
        }
    }
    None
}

impl World<'_> {
    /// Returns `(first_rack_part, racked_vehicle_id)` for every vehicle
    /// currently stored on `carrier_id`, sorted by rack part index.
    pub fn racked_vehicles(&self, carrier_id: u32) -> Vec<(usize, u32)> {
        let Some(fleet) = &self.fleet else {
            return Vec::new();
        };
        let mut out: Vec<_> = fleet
            .state
            .vehicles
            .iter()
            .filter_map(|v| {
                let m = v.systems.racked.as_ref()?;
                (m.carrier == carrier_id).then_some((*m.parts.first()?, v.id))
            })
            .collect();
        out.sort_unstable();
        out
    }

    fn racked_holding(&self, carrier_id: u32, rack_part: usize) -> Option<u32> {
        self.fleet
            .as_ref()?
            .state
            .vehicles
            .iter()
            .find(|v| {
                v.systems
                    .racked
                    .as_ref()
                    .is_some_and(|m| m.carrier == carrier_id && m.parts.contains(&rack_part))
            })
            .map(|v| v.id)
    }

    pub(super) fn rack_part_occupied(&self, carrier_id: u32, rack_part: usize) -> bool {
        self.racked_holding(carrier_id, rack_part).is_some()
    }

    /// Shift saved `RackMount.parts` indices down after removing part `removed`
    /// from `carrier_id`.
    pub(super) fn shift_rack_parts(&mut self, carrier_id: u32, removed: usize) {
        let Some(fleet) = self.fleet.as_mut() else {
            return;
        };
        for other in &mut fleet.state.vehicles {
            if let Some(mount) = other.systems.racked.as_mut() {
                if mount.carrier == carrier_id {
                    for idx in &mut mount.parts {
                        if *idx > removed {
                            *idx -= 1;
                        }
                    }
                }
            }
        }
    }

    /// Move every vehicle racked on `carrier_id` into the new zone and origin
    /// when the carrier crosses a map boundary.
    pub(super) fn move_racked_with(&mut self, carrier_id: u32, zone: &str, origin: Point) {
        let Some(fleet) = self.fleet.as_mut() else {
            return;
        };
        for other in &mut fleet.state.vehicles {
            if other
                .systems
                .racked
                .as_ref()
                .is_some_and(|m| m.carrier == carrier_id)
            {
                other.zone = zone.to_owned();
                other.origin = origin;
            }
        }
    }

    fn candidate_rackable(&self, carrier: &Vehicle, cand: &Vehicle) -> bool {
        if cand.id == carrier.id
            || cand.zone != carrier.zone
            || self.conjured_vehicle(cand.id)
            || self.conjured_vehicle(carrier.id)
            || cand.folded_item.is_some()
            || cand.systems.racked.is_some()
            || !self.racked_vehicles(cand.id).is_empty()
            || cand.engine_on
            || cand.speed != 0
            || self.boarded_vehicle().is_some_and(|b| b.id == cand.id)
        {
            return false;
        }
        let tiles = vehicle_points(cand);
        if tiles.contains(&(self.player.y, self.player.x)) {
            return false;
        }
        if self.npcs().any(|n| {
            n.alive() && n.zone == cand.zone && tiles.contains(&(n.position.y, n.position.x))
        }) {
            return false;
        }
        true
    }

    /// BN `vehicle::try_to_rack_nearby_vehicle`: mount an adjacent
    /// single-tile-wide vehicle onto the empty `BIKE_RACK_VEH` line containing
    /// `rack_part`.
    pub fn rack_vehicle(&mut self, carrier_id: u32, rack_part: usize) -> Result<u32> {
        ensure!(
            self.in_wave(gates::VEH_RACK),
            "bike racks are disabled in this campaign"
        );
        let fleet = self.fleet.as_ref().context("vehicle rules disabled")?;
        let data = &fleet.data;
        let carrier = self
            .vehicle(carrier_id)
            .filter(|v| v.folded_item.is_none() && v.systems.racked.is_none())
            .context("invalid carrier vehicle")?;
        ensure!(
            carrier.zone == self.active_zone(),
            "carrier vehicle is not on the active floor"
        );
        let decks = |v: &Vehicle| {
            permit!(
                !v.has_decks(),
                "여러 층으로 된 차량은 아직 자전거 거치대에 싣거나 실을 수 없습니다.",
                "Multideck vehicles cannot load or be loaded on bike racks yet."
            );
            Ok(())
        };
        decks(carrier)?;
        let line = rack_line(&fleet.state.vehicles, carrier, data, rack_part);
        permit!(
            !line.is_empty(),
            "거치대를 쓸 수 없습니다.",
            "The rack is unavailable or occupied."
        );

        let mut chosen: Option<(u32, Vec<usize>)> = None;
        for cand in &fleet.state.vehicles {
            if !self.candidate_rackable(carrier, cand) {
                continue;
            }
            if let Some(parts) = match_rack_candidate(carrier, &line, cand) {
                decks(cand)?;
                chosen = Some((cand.id, parts));
                break;
            }
        }
        let (target_id, matched_parts) = chosen.ok_or_else(|| {
            super::fittings::refusal(
                "거치대 옆에 실을 수 있는 탈것이 없습니다.",
                "No vehicle beside the rack fits on it.",
            )
        })?;

        let mut next = self.clone();
        next.vehicle_mut(target_id).systems.racked = Some(RackMount {
            carrier: carrier_id,
            parts: matched_parts,
        });
        next.vehicle_mut(target_id).speed = 0;
        next.vehicle_mut(target_id).engine_on = false;
        next.refresh_vehicle_sight();
        *self = next;
        Ok(target_id)
    }

    fn unload_spot_clear(&self, cand: &Vehicle, origin: Point) -> bool {
        let map = &self.map;
        let mut probe = cand.clone();
        probe.origin = origin;
        probe.zone = self.active_zone().to_owned();
        let tiles = vehicle_points(&probe);
        if tiles.len() != vehicle_points(cand).len() {
            return false;
        }
        for (ty, tx) in tiles {
            let p = Point { x: tx, y: ty };
            if !self.can_lie(map, p)
                || p == self.player
                || self.vehicle_at(p).is_some()
                || self.monsters().iter().any(|m| m.position == p)
                || self
                    .npcs()
                    .any(|n| n.alive() && n.zone == self.active_zone() && n.position == p)
            {
                return false;
            }
        }
        true
    }

    fn find_unload_origin(
        &self,
        carrier: &Vehicle,
        rack_parts: &[usize],
        cand: &Vehicle,
    ) -> Option<Point> {
        let first_rack_pos = carrier.position(carrier.parts[*rack_parts.first()?].offset)?;
        let rack_positions: BTreeSet<(u16, u16)> = rack_parts
            .iter()
            .filter_map(|&idx| {
                carrier
                    .position(carrier.parts[idx].offset)
                    .map(|pt| (pt.y, pt.x))
            })
            .collect();
        let cand_tiles: Vec<[i16; 2]> = cand.parts.iter().map(|p| p.offset).collect();
        for &(dx, dy) in &CARDINAL {
            let Some(anchor) = shifted(first_rack_pos, dx, dy) else {
                continue;
            };
            // Try aligning each offset of `cand` with `anchor`.
            for &offset in &cand_tiles {
                let mut probe = cand.clone();
                probe.origin = anchor;
                let Some(pos) = probe.position(offset) else {
                    continue;
                };
                let ox = i32::from(anchor.x) - (i32::from(pos.x) - i32::from(anchor.x));
                let oy = i32::from(anchor.y) - (i32::from(pos.y) - i32::from(anchor.y));
                let (Ok(x), Ok(y)) = (u16::try_from(ox), u16::try_from(oy)) else {
                    continue;
                };
                let origin = Point { x, y };
                let mut placed = cand.clone();
                placed.origin = origin;
                let placed_tiles = vehicle_points(&placed);
                // Ensure every tile sits orthogonally adjacent to the rack line.
                let adjacent_to_rack = placed_tiles.iter().all(|&(ty, tx)| {
                    let t = Point { x: tx, y: ty };
                    Direction::ALL
                        .into_iter()
                        .filter_map(|d| t.neighbor(d))
                        .any(|n| (n.x == t.x || n.y == t.y) && rack_positions.contains(&(n.y, n.x)))
                });
                if adjacent_to_rack && self.unload_spot_clear(cand, origin) {
                    return Some(origin);
                }
            }
        }
        None
    }

    /// BN `vehicle::remove_carried_vehicle`: unload the vehicle held by
    /// `rack_part` onto an adjacent clear spot without changing anything if no
    /// clear spot exists.
    pub fn unrack_vehicle(&mut self, carrier_id: u32, rack_part: usize) -> Result<u32> {
        ensure!(
            self.in_wave(gates::VEH_RACK),
            "bike racks are disabled in this campaign"
        );
        let target_id = self
            .racked_holding(carrier_id, rack_part)
            .context("no vehicle on this bike rack")?;
        let carrier = self
            .vehicle(carrier_id)
            .filter(|v| v.folded_item.is_none() && v.systems.racked.is_none())
            .context("invalid carrier vehicle")?;
        ensure!(
            carrier.zone == self.active_zone(),
            "carrier vehicle is not on the active floor"
        );
        let target = self.vehicle(target_id).context("missing racked vehicle")?;
        let rack_parts = target
            .systems
            .racked
            .as_ref()
            .context("vehicle is not racked")?
            .parts
            .clone();
        let origin = self
            .find_unload_origin(carrier, &rack_parts, target)
            .context("no clear space to unload vehicle from bike rack")?;

        let mut next = self.clone();
        let zone = next.active_zone().to_owned();
        let v = next.vehicle_mut(target_id);
        v.origin = origin;
        v.zone = zone;
        v.systems.racked = None;
        next.refresh_vehicle_sight();
        *self = next;
        Ok(target_id)
    }

    /// BN `vehicle::use_bike_rack`: unload if `rack_part` holds a vehicle,
    /// otherwise try to rack a compatible adjacent vehicle.
    pub fn use_bike_rack(&mut self, carrier_id: u32, rack_part: usize) -> Result<u32> {
        ensure!(
            self.in_wave(gates::VEH_RACK),
            "bike racks are disabled in this campaign"
        );
        let carrier = self.vehicle(carrier_id).context("unknown vehicle")?;
        permit!(
            self.hp > 0 && self.nearby(carrier),
            "거치대에 손이 닿지 않습니다.",
            "The rack is out of reach."
        );
        permit!(
            carrier.speed == 0,
            "먼저 차량을 세우세요.",
            "Stop the vehicle first."
        );
        if self.racked_holding(carrier_id, rack_part).is_some() {
            self.unrack_vehicle(carrier_id, rack_part)
        } else {
            self.rack_vehicle(carrier_id, rack_part)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{catalog::checkout::data, Calendar, MapSpec, Wave};
    use serde_json::json;

    fn mini_catalog() -> VehicleCatalog {
        let raw = json!([
            {"type":"vehicle_part","id":"frame","item":"plate","location":"structure","symbol":"+",
                "durability":100,"flags":["MOUNTABLE","INITIAL_PART"]},
            {"type":"vehicle_part","id":"wheel","item":"tire","symbol":"0","durability":60,
                "flags":["WHEEL","STEERABLE"]},
            {"type":"vehicle_part","id":"seat","item":"plate","symbol":"#","durability":50,
                "flags":["SEAT","BOARDABLE","CONTROLS"]},
            {"type":"vehicle_part","id":"bike_rack","item":"plate","location":"on_roof","symbol":"=",
                "durability":150,"flags":["BIKE_RACK_VEH","MULTISQUARE"]},
            {"type":"vehicle","id":"carrier","name":"carrier","parts":[
                {"x":0,"y":0,"parts":["frame","seat","wheel"]},
                {"x":0,"y":1,"parts":["frame","bike_rack"]},
                {"x":0,"y":2,"parts":["frame","bike_rack"]}]},
            {"type":"vehicle","id":"mini","name":"mini","parts":[
                {"x":0,"y":0,"parts":["frame","bike_rack","wheel"]}]},
            {"type":"vehicle","id":"cart","name":"cart","parts":[
                {"x":0,"y":0,"parts":["frame","wheel"]}]}
        ]);
        VehicleCatalog::from_json(&raw.to_string()).unwrap()
    }

    fn yard() -> World<'static> {
        let spec: MapSpec = serde_json::from_value(json!({
            "rows": vec![".........."; 10],
            "fill_ter": "t_floor"
        }))
        .unwrap();
        let mut w = World::new(spec.build(data()).unwrap(), Point { x: 0, y: 0 }).unwrap();
        w.enable_wave(Wave::CURRENT).unwrap();
        w.enable_vehicles(&mini_catalog(), Calendar::default())
            .unwrap();
        w
    }

    /// Checks that `shoved_mass(carrier)` increases by the racked vehicle's
    /// mass when loaded and returns to baseline when unloaded, that removing
    /// an earlier unoccupied part shifts `RackMount.parts` cleanly across
    /// `snapshot()`/`restore_snapshot()`, and that a vehicle carrying another
    /// racked vehicle cannot itself be racked.
    #[test]
    fn racked_mass_part_shift_and_no_nesting() {
        let mut w = yard();
        let carrier = w
            .spawn_vehicle("carrier", Point { x: 2, y: 2 }, Direction::East, 0)
            .unwrap();
        let rack_idx = w
            .vehicle(carrier)
            .unwrap()
            .parts
            .iter()
            .position(|p| p.part == "bike_rack")
            .unwrap();
        let mini = w
            .spawn_vehicle("mini", Point { x: 3, y: 3 }, Direction::East, 0)
            .unwrap();
        let mini_rack = w
            .vehicle(mini)
            .unwrap()
            .parts
            .iter()
            .position(|p| p.part == "bike_rack")
            .unwrap();
        let cart = w
            .spawn_vehicle("cart", Point { x: 4, y: 3 }, Direction::East, 0)
            .unwrap();

        // Rack `cart` onto `mini`, then verify `carrier` cannot rack `mini`.
        assert_eq!(w.rack_vehicle(mini, mini_rack).unwrap(), cart);
        assert!(w.rack_vehicle(carrier, rack_idx).is_err());

        // Unrack `cart`, measure baseline masses, then rack `mini` onto `carrier`.
        assert_eq!(w.unrack_vehicle(mini, mini_rack).unwrap(), cart);
        let base_carrier = w.shoved_mass(carrier).unwrap();
        let mini_mass = w.shoved_mass(mini).unwrap();
        assert_eq!(w.rack_vehicle(carrier, rack_idx).unwrap(), mini);
        assert_eq!(w.shoved_mass(carrier).unwrap(), base_carrier + mini_mass);

        // Removing an earlier unoccupied part (index 0) shifts `RackMount.parts`.
        w.vehicle_mut(carrier).parts.remove(0);
        w.shift_rack_parts(carrier, 0);
        let snap = w.snapshot().unwrap();
        let mut restored = yard();
        restored
            .restore_snapshot(&snap, |_| unreachable!())
            .unwrap();
        assert_eq!(
            restored.racked_vehicles(carrier),
            vec![(rack_idx - 1, mini)]
        );

        // Unloading returns `shoved_mass(carrier)` to baseline (minus removed part).
        let loaded_mass = restored.shoved_mass(carrier).unwrap();
        assert_eq!(
            restored.unrack_vehicle(carrier, rack_idx - 1).unwrap(),
            mini
        );
        assert_eq!(
            restored.shoved_mass(carrier).unwrap(),
            loaded_mass - mini_mass
        );
    }
}
