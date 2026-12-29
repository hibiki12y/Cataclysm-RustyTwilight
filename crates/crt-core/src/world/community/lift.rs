//! Hub elevator transport (`gates::NPC_HUB_TRANSPORT`, BN `src/iexamine_elevator.cpp`):
//! moves vehicles wholly inside the elevator footprint (along with their cargo,
//! fuel, parts, and passengers) to the destination floor, refuses straddling or
//! destination-blocking vehicles with a clear reason, and pushes creatures on the
//! destination footprint to nearby open tiles.

use super::super::{gates, vehicles::Vehicle, World};
use crate::{Direction, Map, Point};
use anyhow::{ensure, Context, Result};
use std::collections::{BTreeSet, VecDeque};
use std::sync::Arc;

/// Why the elevator does not move: a vehicle stands across its edge, or one
/// waits at the destination (BN `warn_blocking`).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LiftBlocked {
    pub vehicle: String,
    pub at_destination: bool,
}

impl std::fmt::Display for LiftBlocked {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let place = if self.at_destination {
            "at the destination floor"
        } else {
            "here"
        };
        write!(f, "{} {place} is blocking the elevator.", self.vehicle)
    }
}

impl std::error::Error for LiftBlocked {}

/// Whether `p` is part of an elevator shaft/platform (`t_elevator` or `ELEVATOR` flag).
pub(in crate::world) fn is_elevator_tile(map: &Map<'_>, p: Point) -> bool {
    map.at(p)
        .is_some_and(|c| c.terrain.id == "t_elevator" || c.terrain.flags.contains("ELEVATOR"))
}

/// [`World::elevator_tiles`] on any map.
pub(in crate::world) fn lift_tiles(map: &Map<'_>, start: Point) -> BTreeSet<(u16, u16)> {
    let mut visited = BTreeSet::new();
    if !is_elevator_tile(map, start) {
        return visited;
    }
    let mut queue = VecDeque::new();
    visited.insert((start.x, start.y));
    queue.push_back(start);
    while let Some(p) = queue.pop_front() {
        for dir in [
            Direction::North,
            Direction::East,
            Direction::South,
            Direction::West,
        ] {
            let Some(next) = p.neighbor(dir) else {
                continue;
            };
            if is_elevator_tile(map, next) && visited.insert((next.x, next.y)) {
                queue.push_back(next);
            }
        }
    }
    visited
}

/// Relationship between a vehicle's parts and an elevator footprint
/// (BN `overlap_status`).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LiftOverlap {
    Outside,
    Inside,
    Straddling,
}

/// Classify a vehicle against a set of elevator `(x, y)` tiles.
pub(in crate::world) fn vehicle_lift_overlap(
    v: &Vehicle,
    tiles: &BTreeSet<(u16, u16)>,
) -> LiftOverlap {
    let mut inside = 0usize;
    let total = v.parts.len();
    for part in &v.parts {
        if let Some(pos) = v.position(part.offset) {
            if tiles.contains(&(pos.x, pos.y)) {
                inside += 1;
            }
        }
    }
    if inside == 0 {
        LiftOverlap::Outside
    } else if inside == total {
        LiftOverlap::Inside
    } else {
        LiftOverlap::Straddling
    }
}

fn shift_point(p: Point, (dx, dy): (i32, i32), map: &Map<'_>) -> Option<Point> {
    let x = i32::from(p.x).checked_add(dx)?;
    let y = i32::from(p.y).checked_add(dy)?;
    let x = u16::try_from(x).ok()?;
    let y = u16::try_from(y).ok()?;
    let q = Point { x, y };
    map.at(q).map(|_| q)
}

impl World<'_> {
    /// Whether the Hub vehicle elevator rules are active in this campaign.
    pub(in crate::world) fn hub_lift_enabled(&self) -> bool {
        self.in_wave(gates::NPC_HUB_TRANSPORT)
    }

    /// 4-connected flood fill of elevator tiles starting at `start`
    /// (BN `elevator::here`), returned in deterministic `(x, y)` order.
    pub fn elevator_tiles(&self, start: Point) -> BTreeSet<(u16, u16)> {
        lift_tiles(&self.map, start)
    }

    /// Whether the survivor stands in a lift.
    pub fn on_lift(&self) -> bool {
        is_elevator_tile(&self.map, self.player)
    }

    /// Find the nearest open, passable, non-elevator, unoccupied square within
    /// radius 10 around `origin` on `dest_zone` (BN `move_creatures_away`).
    fn open_push_tile(
        &self,
        dest_zone: &str,
        origin: Point,
        occupied: &BTreeSet<(u16, u16)>,
    ) -> Option<Point> {
        let dest_map = self.zone_map(dest_zone)?;
        let mut seen = BTreeSet::new();
        let mut queue = VecDeque::new();
        seen.insert((origin.x, origin.y));
        queue.push_back((origin, 0u16));
        while let Some((p, dist)) = queue.pop_front() {
            if dist > 0
                && !is_elevator_tile(dest_map, p)
                && dest_map.standing_cost(p).is_some()
                && !occupied.contains(&(p.x, p.y))
                && !self.vehicles().any(|v| {
                    v.zone == dest_zone
                        && v.parts
                            .iter()
                            .any(|part| v.position(part.offset) == Some(p))
                })
            {
                return Some(p);
            }
            if dist >= 10 {
                continue;
            }
            for dir in Direction::ALL {
                let Some(next) = p.neighbor(dir) else {
                    continue;
                };
                if dest_map.at(next).is_some() && seen.insert((next.x, next.y)) {
                    queue.push_back((next, dist + 1));
                }
            }
        }
        None
    }

    /// Push the creatures on `dest_tiles` of `dest_zone` to nearby open
    /// squares (BN `move_creatures_away`).
    pub(in crate::world) fn clear_lift(
        &mut self,
        dest_zone: &str,
        dest_tiles: &BTreeSet<(u16, u16)>,
    ) -> Result<()> {
        let mut occupied: BTreeSet<(u16, u16)> = BTreeSet::new();
        if let Some(parked) = self.zones.parked.get(dest_zone) {
            for m in &parked.monsters {
                occupied.insert((m.position.x, m.position.y));
            }
            occupied.insert((parked.player.x, parked.player.y));
        }
        for n in self.npcs().filter(|n| n.alive() && n.zone == dest_zone) {
            occupied.insert((n.position.x, n.position.y));
        }

        let mut monster_moves = Vec::new();
        if let Some(parked) = self.zones.parked.get(dest_zone) {
            for (idx, m) in parked.monsters.iter().enumerate() {
                if dest_tiles.contains(&(m.position.x, m.position.y)) {
                    let to = self
                        .open_push_tile(dest_zone, m.position, &occupied)
                        .context("no free tile to push a creature off the destination elevator")?;
                    occupied.remove(&(m.position.x, m.position.y));
                    occupied.insert((to.x, to.y));
                    monster_moves.push((idx, to));
                }
            }
        }
        let mut npc_moves = Vec::new();
        let dest_npcs: Vec<(u32, Point)> = self
            .npcs()
            .filter(|n| {
                n.alive()
                    && n.zone == dest_zone
                    && dest_tiles.contains(&(n.position.x, n.position.y))
            })
            .map(|n| (n.id, n.position))
            .collect();
        for (id, pos) in dest_npcs {
            let to = self
                .open_push_tile(dest_zone, pos, &occupied)
                .context("no free tile to push a creature off the destination elevator")?;
            occupied.remove(&(pos.x, pos.y));
            occupied.insert((to.x, to.y));
            npc_moves.push((id, to));
        }
        if !monster_moves.is_empty() {
            if let Some(parked) = self.zones.parked.get_mut(dest_zone) {
                let floor = Arc::make_mut(parked);
                for (idx, to) in monster_moves {
                    if let Some(m) = floor.monsters.get_mut(idx) {
                        m.position = to;
                    }
                }
            }
        }
        if !npc_moves.is_empty() {
            if let Some(c) = &mut self.community {
                for (id, to) in npc_moves {
                    if let Some(n) = c.state.npcs.iter_mut().find(|n| n.id == id) {
                        n.position = to;
                    }
                }
            }
        }
        Ok(())
    }

    /// Move all vehicles completely inside `from_tiles` on the active floor to
    /// `dest_zone` shifted by `shift` `(dx, dy)` (preserving cargo, parts, fuel,
    /// battery, identity, and passengers).
    ///
    /// Refuses without mutating anything when:
    /// - `gates::NPC_HUB_TRANSPORT` is not enabled,
    /// - any vehicle straddles `from_tiles`,
    /// - any vehicle is inside or straddles `dest_tiles` on `dest_zone`, or
    /// - a moved vehicle would land outside `dest_zone`.
    ///
    /// Creatures occupying `dest_tiles` on `dest_zone` are pushed aside to open
    /// adjacent non-elevator tiles before the vehicles arrive.
    pub fn move_lift_vehicles(
        &mut self,
        dest_zone: &str,
        shift: (i32, i32),
        from_tiles: &BTreeSet<(u16, u16)>,
        dest_tiles: &BTreeSet<(u16, u16)>,
    ) -> Result<Vec<u32>> {
        ensure!(self.hub_lift_enabled(), "hub elevator transport disabled");
        ensure!(dest_zone != self.active_zone(), "same elevator floor");
        ensure!(
            self.zones.parked.contains_key(dest_zone),
            "unknown destination elevator floor"
        );
        ensure!(
            !from_tiles.is_empty() && !dest_tiles.is_empty(),
            "empty elevator footprint"
        );

        let src_zone = self.active_zone().to_owned();
        let mut inside_ids = Vec::new();
        for v in self
            .vehicles()
            .filter(|v| v.zone == src_zone && v.folded_item.is_none())
        {
            match vehicle_lift_overlap(v, from_tiles) {
                LiftOverlap::Outside => {}
                LiftOverlap::Inside => inside_ids.push(v.id),
                LiftOverlap::Straddling => {
                    return Err(LiftBlocked {
                        vehicle: v.prototype.clone(),
                        at_destination: false,
                    }
                    .into());
                }
            }
        }
        inside_ids.sort_unstable();

        ensure!(
            !self
                .boarded_vehicle()
                .is_some_and(|b| inside_ids.contains(&b.id)),
            "cannot lift a boarded vehicle without transferring the driver"
        );

        for v in self
            .vehicles()
            .filter(|v| v.zone == dest_zone && v.folded_item.is_none())
        {
            if vehicle_lift_overlap(v, dest_tiles) != LiftOverlap::Outside {
                return Err(LiftBlocked {
                    vehicle: v.prototype.clone(),
                    at_destination: true,
                }
                .into());
            }
        }

        // Verify all shifted vehicle origins fit on the destination map before mutating.
        let mut targets = Vec::with_capacity(inside_ids.len());
        {
            let dest_map = self
                .zone_map(dest_zone)
                .context("missing destination elevator map")?;
            for &vid in &inside_ids {
                let v = self.vehicle(vid).context("missing lift vehicle")?;
                let new_origin =
                    shift_point(v.origin, shift, dest_map).context("lift vehicle out of bounds")?;
                for part in &v.parts {
                    let old_pos = v.position(part.offset).context("invalid vehicle part")?;
                    let new_pos = shift_point(old_pos, shift, dest_map)
                        .context("lift vehicle part out of bounds")?;
                    ensure!(
                        dest_tiles.contains(&(new_pos.x, new_pos.y)),
                        "destination elevator footprint too small"
                    );
                }
                targets.push((vid, new_origin));
            }
        }

        self.clear_lift(dest_zone, dest_tiles)?;

        // Move vehicles (with all cargo, parts, fuel, battery, and state intact).
        for (vid, new_origin) in targets {
            let v = self.vehicle_mut(vid);
            v.zone = dest_zone.to_owned();
            v.origin = new_origin;
        }
        self.invalidate_visibility();
        Ok(inside_ids)
    }
}

impl<'a> World<'a> {
    /// Ride the Hub elevator to `landing` on the floor `id`, with the vehicles
    /// that stand wholly on the platform (BN `iexamine::elevator`). A refusal
    /// changes nothing.
    pub(crate) fn enter_by_lift(
        &mut self,
        id: &str,
        fresh: Option<World<'a>>,
        landing: Point,
    ) -> Result<()> {
        let (source, origin) = (self.active_zone().to_owned(), self.player());
        let from = self.elevator_tiles(origin);
        if !self.hub_lift_enabled() || from.is_empty() {
            return self.enter_zone_at(id, fresh, landing);
        }
        let mut next = self.clone();
        next.enter_zone_at(id, fresh, landing)?;
        let dest = next.elevator_tiles(landing);
        let riding = next
            .vehicles()
            .any(|v| v.zone == source && vehicle_lift_overlap(v, &from) != LiftOverlap::Outside);
        if riding {
            let shift = (
                i32::from(landing.x) - i32::from(origin.x),
                i32::from(landing.y) - i32::from(origin.y),
            );
            next.enter_zone_at(&source, None, origin)?;
            next.move_lift_vehicles(id, shift, &from, &dest)?;
            next.enter_zone_at(id, None, landing)?;
        } else if let Some(v) = next
            .vehicles()
            .find(|v| v.zone == id && vehicle_lift_overlap(v, &dest) != LiftOverlap::Outside)
        {
            return Err(LiftBlocked {
                vehicle: v.prototype.clone(),
                at_destination: true,
            }
            .into());
        }
        *self = next;
        Ok(())
    }
}
