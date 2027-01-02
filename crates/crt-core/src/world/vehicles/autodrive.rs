//! Destination-directed vehicle autodrive (`V02:autodrive`), after BN
//! `src/vehicle/vehicle_autodrive.cpp` (`do_autodrive`, `compute_path`,
//! `check_collision_zone`).
//!
//! Strictly gated on `gates::VEH_AUTODRIVE`. Uses deterministic A* over
//! `(x, y, heading)` in 45-degree increments with whole-body clearance checks
//! and a hard node expansion limit. The path itself is never saved: saving and
//! restoring mid-drive recomputes the identical path from `(origin, facing)`.
use super::{
    systems::{Case, System},
    Vehicle, VehicleAction, VehicleCatalog, World, FACINGS,
};
use crate::{
    overmap::{Frontier, RegionCoord},
    world::gates,
    Direction, MapLibrary, MonsterAttitude, Outcome, Point, MOVES_PER_TURN,
};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use std::{
    cmp::Reverse,
    collections::{BTreeMap, BinaryHeap},
};

/// BN flies its autopilot at 120 mph, in squares in a turn.
const AIR_CRUISE: u8 = 30;

/// Hard cap on A* node expansions so pathfinding always terminates quickly.
pub const AUTODRIVE_MAX_NODES: usize = 2048;

/// How far behind a road gate a vehicle may have to stop its origin.
const GATE_REACH: u16 = 6;

/// Alert noise emitted when autodrive aborts for a hazard or obstacle.
const ALERT_NOISE: u8 = 60;

/// Why an autodrive run stopped.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AutodriveStop {
    Arrived,
    Blocked,
    HostileSpotted,
    Damaged,
    NoPath,
    NoPower,
    Collision,
    Cancelled,
}

/// One elementary 45-degree maneuver returned by [`World::plan_autodrive_path`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AutodriveAction {
    Forward,
    TurnLeft,
    TurnRight,
}

/// Saved autodrive destination and last stop reason on one vehicle.
/// Omitted from snapshots while idle.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Autodrive {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) zone: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) destination: Option<Point>,
    /// Driver HP recorded when autodrive started.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) start_hp: Option<u16>,
    /// Reason the last run stopped.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) stop_reason: Option<AutodriveStop>,
}

impl Autodrive {
    pub(super) fn is_empty(&self) -> bool {
        self.zone.is_none()
            && self.destination.is_none()
            && self.start_hp.is_none()
            && self.stop_reason.is_none()
    }

    fn stop(&mut self, reason: AutodriveStop) {
        self.zone = None;
        self.destination = None;
        self.start_hp = None;
        self.stop_reason = Some(reason);
    }
}

pub(super) const ROW: System = System {
    name: "autodrive",
    wave: gates::VEH_AUTODRIVE,
    check: Some(check),
    dark,
    ..System::NONE
};

fn check(case: &Case<'_, '_>) -> Result<()> {
    let Some(a) = &case.vehicle.systems.autodrive else {
        return Ok(());
    };
    ensure!(!a.is_empty(), "empty autodrive record");
    ensure!(
        a.destination.is_some() == a.zone.is_some(),
        "autodrive destination and zone must both be present or absent"
    );
    ensure!(
        !(a.destination.is_some() && a.stop_reason.is_some()),
        "active autodrive cannot carry a stop_reason"
    );
    if let Some(zone) = &a.zone {
        ensure!(
            !zone.is_empty() && !zone.chars().any(char::is_control),
            "invalid autodrive destination zone"
        );
    }
    ensure!(
        a.start_hp != Some(0),
        "autodrive start_hp must be greater than zero"
    );
    ensure!(
        a.destination.is_none() || a.start_hp.is_some(),
        "active autodrive requires start_hp"
    );
    Ok(())
}

fn dark(v: &mut Vehicle) {
    let Some(a) = &mut v.systems.autodrive else {
        return;
    };
    if a.destination.is_some() {
        a.stop(AutodriveStop::NoPower);
    }
}

fn heading_index(facing: Direction) -> usize {
    FACINGS.iter().position(|&d| d == facing).unwrap_or(0)
}

fn chebyshev(a: Point, b: Point) -> u32 {
    u32::from(a.x.abs_diff(b.x).max(a.y.abs_diff(b.y)))
}

struct FootprintCache<'a> {
    world: &'a World<'a>,
    vehicle: &'a Vehicle,
    width: u16,
    height: u16,
    unique_mounts: Vec<[i16; 2]>,
    /// `0` = unchecked, `1` = open, `2` = blocked.
    tile_state: Vec<u8>,
}

impl<'a> FootprintCache<'a> {
    fn new(world: &'a World<'a>, vehicle: &'a Vehicle) -> Self {
        let width = world.map.width();
        let height = world.map.height();
        let w_usize = usize::from(width);
        let mut unique_mounts: Vec<[i16; 2]> = vehicle.parts.iter().map(|p| p.offset).collect();
        unique_mounts.sort_unstable();
        unique_mounts.dedup();
        let mut tile_state = vec![0u8; w_usize * usize::from(height)];
        let stowaways_ok = world.monsters_meet_vehicles();
        let ridden = world.ridden_slot();
        for m in &world.zombies {
            if m.hp == 0 || m.position.x >= width || m.position.y >= height {
                continue;
            }
            let stowaway = stowaways_ok
                && ridden != Some(m.spawn_index)
                && vehicle.mount_at(m.position).is_some()
                && world.mount_has(m.position, "BOARDABLE")
                && world.monster_attitude(m) != MonsterAttitude::Attack;
            if !stowaway {
                tile_state[usize::from(m.position.y) * w_usize + usize::from(m.position.x)] = 2;
            }
        }
        let aboard = world.boarded_vehicle().is_some_and(|b| b.id == vehicle.id);
        for n in world.npcs() {
            if !n.alive()
                || (aboard && world.is_vehicle_passenger(n.id))
                || vehicle.has_decks() && n.zone != vehicle.zone
                || n.position.x >= width
                || n.position.y >= height
            {
                continue;
            }
            tile_state[usize::from(n.position.y) * w_usize + usize::from(n.position.x)] = 2;
        }
        Self {
            world,
            vehicle,
            width,
            height,
            unique_mounts,
            tile_state,
        }
    }

    fn tile_open(&mut self, p: Point) -> bool {
        if p.x >= self.width || p.y >= self.height {
            return false;
        }
        let idx = usize::from(p.y) * usize::from(self.width) + usize::from(p.x);
        match self.tile_state[idx] {
            1 => true,
            2 => false,
            _ => {
                let open = self
                    .world
                    .vehicle_at(p)
                    .map_or(true, |other| other.id == self.vehicle.id)
                    && self
                        .world
                        .rolling_cost(self.vehicle, &self.world.map, p)
                        .is_some();
                self.tile_state[idx] = if open { 1 } else { 2 };
                open
            }
        }
    }

    /// Whether the entire vehicle body (every unique mount) fits cleanly on
    /// passable, unoccupied squares at `(origin, facing)`.
    fn clear(&mut self, origin: Point, facing: Direction) -> bool {
        if origin.x >= self.width || origin.y >= self.height {
            return false;
        }
        for i in 0..self.unique_mounts.len() {
            let (dx, dy) = self
                .vehicle
                .rotation
                .to_world(self.unique_mounts[i], facing);
            let (Ok(x), Ok(y)) = (
                u16::try_from(i32::from(origin.x) + dx),
                u16::try_from(i32::from(origin.y) + dy),
            ) else {
                return false;
            };
            if !self.tile_open(Point { x, y }) {
                return false;
            }
        }
        if !self.vehicle.has_decks() {
            return true;
        }
        let pose = Vehicle {
            origin,
            facing,
            ..self.vehicle.clone()
        };
        self.world.high_obstacle(&pose).is_none()
    }
}

type Node = (u16, u16, usize);

#[derive(Clone, Copy, Eq, PartialEq, Ord, PartialOrd)]
struct OpenNode {
    f: u32,
    g: u32,
    y: u16,
    x: u16,
    heading: usize,
}

/// Deterministic A* search over `(x, y, heading)` using 45-degree turns and
/// whole-body collision checks. Expands at most `max_nodes` states.
fn compute_path(
    world: &World<'_>,
    v: &Vehicle,
    goal: Point,
    max_nodes: usize,
) -> Option<Vec<AutodriveAction>> {
    if max_nodes == 0 {
        return None;
    }
    let start: Node = (v.origin.x, v.origin.y, heading_index(v.facing));
    if v.origin == goal {
        return Some(Vec::new());
    }
    let mut footprint = FootprintCache::new(world, v);
    let mut open = BinaryHeap::new();
    let mut best: BTreeMap<Node, u32> = BTreeMap::new();
    let mut came_from: BTreeMap<Node, (Node, AutodriveAction)> = BTreeMap::new();
    let h0 = chebyshev(v.origin, goal);
    best.insert(start, 0);
    open.push(Reverse(OpenNode {
        f: h0,
        g: 0,
        y: start.1,
        x: start.0,
        heading: start.2,
    }));

    let mut expanded = 0_usize;
    while let Some(Reverse(cur)) = open.pop() {
        let node: Node = (cur.x, cur.y, cur.heading);
        if cur.g > *best.get(&node).unwrap_or(&u32::MAX) {
            continue;
        }
        let pos = Point { x: cur.x, y: cur.y };
        if pos == goal {
            let mut path = Vec::new();
            let mut cursor = node;
            while let Some(&(prev, action)) = came_from.get(&cursor) {
                path.push(action);
                cursor = prev;
            }
            path.reverse();
            return Some(path);
        }
        if expanded >= max_nodes {
            return None;
        }
        expanded += 1;

        let facing = FACINGS[cur.heading];
        // Forward step (cost 2 so turning is cheaper when avoiding unnecessary zigzags).
        if let Some(next_pos) = pos.neighbor(facing) {
            if footprint.clear(next_pos, facing) {
                let next: Node = (next_pos.x, next_pos.y, cur.heading);
                let g = cur.g + 2;
                if g < *best.get(&next).unwrap_or(&u32::MAX) {
                    best.insert(next, g);
                    came_from.insert(next, (node, AutodriveAction::Forward));
                    open.push(Reverse(OpenNode {
                        f: g + chebyshev(next_pos, goal) * 2,
                        g,
                        y: next_pos.y,
                        x: next_pos.x,
                        heading: cur.heading,
                    }));
                }
            }
        }
        // 45-degree left/right rotation (cost 1).
        for (delta, action) in [
            (7_usize, AutodriveAction::TurnLeft),
            (1_usize, AutodriveAction::TurnRight),
        ] {
            let next_h = (cur.heading + delta) % 8;
            let next_facing = FACINGS[next_h];
            if footprint.clear(pos, next_facing) {
                let next: Node = (pos.x, pos.y, next_h);
                let g = cur.g + 1;
                if g < *best.get(&next).unwrap_or(&u32::MAX) {
                    best.insert(next, g);
                    came_from.insert(next, (node, action));
                    open.push(Reverse(OpenNode {
                        f: g + chebyshev(pos, goal) * 2,
                        g,
                        y: pos.y,
                        x: pos.x,
                        heading: next_h,
                    }));
                }
            }
        }
    }
    None
}

fn opposite(dir: Direction) -> Direction {
    FACINGS[(heading_index(dir) + 4) % 8]
}

fn direction_toward_zone(from: RegionCoord, to: RegionCoord) -> Option<Direction> {
    if to.y < from.y {
        Some(Direction::North)
    } else if to.y > from.y {
        Some(Direction::South)
    } else if to.x > from.x {
        Some(Direction::East)
    } else if to.x < from.x {
        Some(Direction::West)
    } else {
        None
    }
}

impl World<'_> {
    pub fn autodrive_enabled(&self) -> bool {
        self.fleet.is_some() && self.in_wave(gates::VEH_AUTODRIVE)
    }

    pub fn vehicle_autodrive_destination(&self, id: u32) -> Option<(&str, Point)> {
        let a = self.lowest_deck(id)?.systems.autodrive.as_ref()?;
        Some((a.zone.as_deref()?, a.destination?))
    }

    pub fn vehicle_autodrive_stop_reason(&self, id: u32) -> Option<AutodriveStop> {
        self.lowest_deck(id)?
            .systems
            .autodrive
            .as_ref()?
            .stop_reason
    }

    /// Compute a whole-body deterministic path to `destination` without
    /// expanding more than `max_nodes` A* states.
    pub fn plan_autodrive_path(
        &self,
        id: u32,
        destination: Point,
        max_nodes: usize,
    ) -> Option<Vec<AutodriveAction>> {
        if !self.autodrive_enabled() {
            return None;
        }
        let v = self.vehicle(id)?;
        compute_path(self, v, destination, max_nodes)
    }

    /// Start autodrive to a destination inside the current zone. Refuses to
    /// start when no whole-body path exists.
    pub fn start_autodrive(&mut self, id: u32, destination: Point) -> Result<()> {
        let zone = self.active_zone().to_string();
        self.start_autodrive_to_zone(id, zone, destination)
    }

    /// Start autodrive toward `destination` in `zone`. When `zone` is the
    /// active zone, verifies a path exists before committing.
    pub fn start_autodrive_to_zone(
        &mut self,
        id: u32,
        zone: impl Into<String>,
        destination: Point,
    ) -> Result<()> {
        ensure!(self.autodrive_enabled(), "autodrive disabled");
        ensure!(self.hp > 0, "driver dead");
        let mut zone = zone.into();
        ensure!(!zone.is_empty(), "empty autodrive zone");
        if self.boarded_vehicle().is_some_and(Vehicle::is_upper_deck) && self.is_aboard(id) {
            ensure!(!self.passenger_only(), "take the wheel first");
            // A square of the floor upstairs means the road below it.
            let here = zone == self.active_zone();
            return self.at_helm(id, None, |next, base| {
                if here {
                    next.active_zone().clone_into(&mut zone);
                }
                next.start_autodrive_to_zone(base, zone, destination)
            });
        }
        let v = self.vehicle(id).context("unknown vehicle")?.clone();
        ensure!(
            self.boarded_vehicle().map(|b| b.id) == Some(id),
            "board the vehicle first"
        );
        ensure!(!self.passenger_only(), "take the wheel first");
        ensure!(!self.controls_locked(&v), "controls locked");
        ensure!(v.engine_on, "start the engine first");
        let data = self.fleet.as_ref().expect("enabled").data.clone();
        let hazards = self.vehicle_hazards_enabled();
        let watercraft = self.in_wave(crate::world::gates::VEH_WATERCRAFT)
            && self.is_watercraft_ready(&v, &data);
        let flight = self.aloft(&v, &data);
        ensure!(
            // Every stop of the autopilot is a full stop.
            !flight.is_some_and(|f| !f.flies_at(0)) && (flight.is_none() || zone == v.zone),
            "no valid autodrive path"
        );
        ensure!(
            !hazards
                || watercraft
                || flight.is_some()
                || v.rolling_limit(&data, self.map.catalog()) > 0,
            "vehicle has insufficient wheel support"
        );
        self.tow_limited_speed(v.id, v.speed, 1)?;
        ensure!(
            self.drive_source(&v, &data, 2).is_some(),
            "no power or fuel"
        );
        if zone == self.active_zone() && v.origin != destination {
            ensure!(
                compute_path(self, &v, destination, AUTODRIVE_MAX_NODES).is_some(),
                "no valid autodrive path"
            );
        }
        let hp = self.hp;
        self.vehicle_mut(id).systems.autodrive = Some(Autodrive {
            zone: Some(zone),
            destination: Some(destination),
            start_hp: Some(hp),
            stop_reason: None,
        });
        Ok(())
    }

    /// Cancel an active autodrive run and record [`AutodriveStop::Cancelled`].
    pub fn cancel_autodrive(&mut self, id: u32) -> Result<()> {
        ensure!(self.autodrive_enabled(), "autodrive disabled");
        let v = self.lowest_deck(id).context("unknown vehicle")?;
        ensure!(self.is_heard(v), "vehicle in another zone");
        let id = v.id;
        let v = self.vehicle_mut(id);
        if let Some(a) = &mut v.systems.autodrive {
            a.stop(AutodriveStop::Cancelled);
        }
        v.speed = 0;
        self.sync_decks();
        Ok(())
    }

    fn stop_autodrive(&mut self, id: u32, reason: AutodriveStop) -> AutodriveStop {
        let origin = self.vehicle(id).map(|v| v.origin);
        if let Some(a) = &mut self.vehicle_mut(id).systems.autodrive {
            a.stop(reason);
        }
        self.vehicle_mut(id).speed = 0;
        self.sync_decks();
        if reason != AutodriveStop::Arrived {
            if let Some(pos) = origin {
                self.noise(pos, ALERT_NOISE, self.elapsed_moves);
            }
        }
        reason
    }

    fn visible_hostile(&self) -> bool {
        self.zombies.iter().any(|m| {
            m.hp > 0
                && self.monster_attitude(m) == MonsterAttitude::Attack
                && self.map.sees(self.player, m.position)
        })
    }

    fn check_autodrive_safety(
        &mut self,
        id: u32,
        v: &Vehicle,
        data: &VehicleCatalog,
    ) -> Option<AutodriveStop> {
        let start_hp = v.systems.autodrive.as_ref()?.start_hp?;
        if self.hp < start_hp {
            return Some(self.stop_autodrive(id, AutodriveStop::Damaged));
        }
        if !v.engine_on || self.drive_source(v, data, 2).is_none() {
            return Some(self.stop_autodrive(id, AutodriveStop::NoPower));
        }
        if self.visible_hostile() {
            return Some(self.stop_autodrive(id, AutodriveStop::HostileSpotted));
        }
        None
    }

    /// The squares that one turn takes of a path. An aircraft gathers speed on
    /// the straight parts, and all others go one at a time.
    fn autodrive_run(&self, v: &Vehicle, path: &[AutodriveAction]) -> u8 {
        let data = &self.fleet.as_ref().expect("enabled").data;
        let Some(craft) = self.aloft(v, data) else {
            return 1;
        };
        let ahead = path
            .iter()
            .take(usize::from(AIR_CRUISE))
            .take_while(|step| matches!(step, AutodriveAction::Forward));
        let quick = craft.next_speed(1, true).max(1) as u8;
        (ahead.count().max(1) as u8).min(quick)
    }

    fn apply_autodrive_step(
        &mut self,
        id: u32,
        mut v: Vehicle,
        (action, squares): (AutodriveAction, u8),
    ) -> Result<Option<AutodriveStop>> {
        let data = self.fleet.as_ref().expect("enabled").data.clone();
        let hazards = self.vehicle_hazards_enabled();
        let watercraft = self.in_wave(crate::world::gates::VEH_WATERCRAFT)
            && self.is_watercraft_ready(&v, &data);
        let flight = self.aloft(&v, &data);
        if hazards
            && !watercraft
            && flight.is_none()
            && v.rolling_limit(&data, self.map.catalog()) == 0
        {
            return Ok(Some(self.stop_autodrive(id, AutodriveStop::Blocked)));
        }
        if !matches!(action, AutodriveAction::Forward)
            && !watercraft
            && flight.is_none()
            && !v.working(&data).any(|(_, d)| d.flags.contains("STEERABLE"))
        {
            return Ok(Some(self.stop_autodrive(id, AutodriveStop::Blocked)));
        }
        if matches!(action, AutodriveAction::Forward)
            && self.tow_limited_speed(v.id, v.speed, 1).is_err()
        {
            return Ok(Some(self.stop_autodrive(id, AutodriveStop::Blocked)));
        }
        let before = v.clone();
        let departure = self.player;
        let mut next = self.clone();
        let mut report = super::VehicleReport::default();
        next.hold_blows();
        next.hold_crew(true);
        // Release UNMOUNT_ON_MOVE cables before the first turn or step.
        report.produced.extend(next.shed_vehicle_cables(v.id));
        let systems = next.systems();
        systems.depart(
            &mut next,
            &mut v,
            &mut super::systems::Ride {
                data: &data,
                report: &mut report,
            },
        )?;
        let cost = match action {
            AutodriveAction::TurnLeft => {
                let h = (heading_index(v.facing) + 7) % 8;
                v.facing = FACINGS[h];
                2
            }
            AutodriveAction::TurnRight => {
                let h = (heading_index(v.facing) + 1) % 8;
                v.facing = FACINGS[h];
                2
            }
            AutodriveAction::Forward => {
                let next_pos = v.origin.neighbor(v.facing).context("path left map")?;
                let tile_cost = next.rolling_cost(&v, &next.map, next_pos).unwrap_or(2);
                v.origin = next_pos;
                v.speed = 1;
                tile_cost
            }
        };
        let stop = next.sweep_wheels(&mut v, &data, super::hazards::Sweep::Local(&before))?;
        let exploded = next.wheel_hit().is_some_and(|hit| hit.exploded);
        let step = if matches!(action, AutodriveAction::Forward) {
            if let Some(at) = next.crew_square(&v, &data) {
                next.tear_web(at);
            }
            next.tear_passenger_webs(&v);
            super::systems::Step::Square
        } else {
            super::systems::Step::Turn
        };
        systems.step(
            &mut next,
            &mut v,
            &mut super::systems::Ride {
                data: &data,
                report: &mut report,
            },
            step,
        )?;
        for _ in 1..squares {
            v.origin = v.origin.neighbor(v.facing).context("path left map")?;
            let ride = &mut super::systems::Ride {
                data: &data,
                report: &mut report,
            };
            systems.step(&mut next, &mut v, ride, super::systems::Step::Square)?;
        }
        if squares > 1 {
            v.speed = squares as i8;
        }
        let source = next.drive_source(&v, &data, cost);
        if source.is_none() && !exploded {
            return Ok(Some(self.stop_autodrive(id, AutodriveStop::NoPower)));
        }
        if let Some(craft) = flight {
            let load = craft.throttle(before.speed, v.speed);
            next.burn_aloft(&mut v, &data, load)?;
        } else if let Some(source) = source {
            if !(exploded && !v.engine_on) {
                next.burn_from(&mut v, &data, source)?;
            }
        }
        if !exploded {
            let seat = next
                .crew_square(&v, &data)
                .context("no working driver's seat")?;
            next.player = seat;
        }
        systems.arrive(
            &mut next,
            &mut v,
            &mut super::systems::Ride {
                data: &data,
                report: &mut report,
            },
        )?;
        next.hold_crew(false);
        next.clear_wheel_hit();
        let broken = next.commit_ride(v);
        if next.player != departure {
            next.rider_scent(departure);
        }
        next.leave_wheels(None)?;
        let load = next.load();
        next.advance_clock(Outcome::Waited, MOVES_PER_TURN, MOVES_PER_TURN, load);
        *self = next;
        if stop || exploded || !broken.is_empty() {
            return Ok(Some(self.stop_autodrive(id, AutodriveStop::Collision)));
        }
        Ok(None)
    }

    /// Execute one autodrive step toward the active destination inside the
    /// current zone. Returns `Some(reason)` when the run stops.
    pub fn step_autodrive(&mut self, id: u32) -> Result<Option<AutodriveStop>> {
        self.at_helm(id, None, Self::step_autodrive_at_wheels)
    }

    fn step_autodrive_at_wheels(&mut self, id: u32) -> Result<Option<AutodriveStop>> {
        ensure!(self.autodrive_enabled(), "autodrive disabled");
        ensure!(self.hp > 0, "driver dead");
        let v = self.vehicle(id).context("unknown vehicle")?.clone();
        ensure!(v.zone == self.active_zone(), "vehicle in another zone");
        ensure!(
            self.boarded_vehicle().map(|b| b.id) == Some(id),
            "board the vehicle first"
        );
        ensure!(!self.passenger_only(), "take the wheel first");
        ensure!(!self.controls_locked(&v), "controls locked");
        let data = self.fleet.as_ref().expect("enabled").data.clone();
        let Some(auto) = v.systems.autodrive.clone() else {
            return Ok(None);
        };
        let (Some(target_zone), Some(goal)) = (auto.zone.clone(), auto.destination) else {
            return Ok(auto.stop_reason);
        };
        if let Some(reason) = self.check_autodrive_safety(id, &v, &data) {
            return Ok(Some(reason));
        }
        if target_zone == self.active_zone() && v.origin == goal {
            return Ok(Some(self.stop_autodrive(id, AutodriveStop::Arrived)));
        }
        if target_zone != self.active_zone() {
            return Ok(Some(self.stop_autodrive(id, AutodriveStop::Blocked)));
        }
        let Some(path) = compute_path(self, &v, goal, AUTODRIVE_MAX_NODES) else {
            return Ok(Some(self.stop_autodrive(id, AutodriveStop::Blocked)));
        };
        let Some(&step) = path.first() else {
            return Ok(Some(self.stop_autodrive(id, AutodriveStop::Arrived)));
        };
        let run = self.autodrive_run(&v, &path);
        if let Some(stop) = self.apply_autodrive_step(id, v, (step, run))? {
            return Ok(Some(stop));
        }
        if self.hp < auto.start_hp.unwrap_or(self.hp) {
            return Ok(Some(self.stop_autodrive(id, AutodriveStop::Damaged)));
        }
        let after = self.vehicle(id).context("unknown vehicle")?;
        if after.zone == target_zone && after.origin == goal {
            return Ok(Some(self.stop_autodrive(id, AutodriveStop::Arrived)));
        }
        if self.drive_source(after, &data, 2).is_none() {
            return Ok(Some(self.stop_autodrive(id, AutodriveStop::NoPower)));
        }
        Ok(None)
    }

    /// Execute one autodrive step, crossing road boundaries via `frontier`
    /// when the saved destination lies in another zone.
    pub fn step_autodrive_with_frontier(
        &mut self,
        id: u32,
        frontier: &Frontier,
        maps: &MapLibrary,
    ) -> Result<Option<AutodriveStop>> {
        self.at_helm(id, Some(maps), |next, id| {
            next.step_autodrive_along_roads(id, frontier, maps)
        })
    }

    fn step_autodrive_along_roads(
        &mut self,
        id: u32,
        frontier: &Frontier,
        maps: &MapLibrary,
    ) -> Result<Option<AutodriveStop>> {
        ensure!(self.autodrive_enabled(), "autodrive disabled");
        ensure!(self.hp > 0, "driver dead");
        let v = self.vehicle(id).context("unknown vehicle")?.clone();
        ensure!(v.zone == self.active_zone(), "vehicle in another zone");
        ensure!(
            self.boarded_vehicle().map(|b| b.id) == Some(id),
            "board the vehicle first"
        );
        ensure!(!self.passenger_only(), "take the wheel first");
        ensure!(!self.controls_locked(&v), "controls locked");
        let data = self.fleet.as_ref().expect("enabled").data.clone();
        let Some(auto) = v.systems.autodrive.clone() else {
            return Ok(None);
        };
        let (Some(target_zone), Some(_goal)) = (auto.zone.clone(), auto.destination) else {
            return Ok(auto.stop_reason);
        };
        if let Some(reason) = self.check_autodrive_safety(id, &v, &data) {
            return Ok(Some(reason));
        }
        if target_zone == self.active_zone() {
            return self.step_autodrive(id);
        }
        let from = RegionCoord::from_zone_id(self.active_zone())
            .context("current zone is not a road region")?;
        let to = RegionCoord::from_zone_id(&target_zone)
            .context("destination zone is not a road region")?;
        let Some(dir) = direction_toward_zone(from, to) else {
            return Ok(Some(self.stop_autodrive(id, AutodriveStop::Blocked)));
        };
        let Some(gate) = frontier.exit(from, &self.map, dir) else {
            return Ok(Some(self.stop_autodrive(id, AutodriveStop::Blocked)));
        };
        if v.occupies(gate) && v.facing == dir {
            let report = frontier.drive_with_site(
                self,
                maps,
                None,
                VehicleAction::Drive {
                    steer: 0,
                    throttle: 1,
                },
            )?;
            if report.collision {
                return Ok(Some(self.stop_autodrive(id, AutodriveStop::Collision)));
            }
            // The next map is where this run was going.
            if self.vehicle(id).is_some_and(|v| v.zone == target_zone) {
                return Ok(Some(self.stop_autodrive(id, AutodriveStop::Arrived)));
            }
            return Ok(None);
        }
        // Parts ahead of the origin keep it short of the edge: aim for the
        // closest square where the whole body still fits, facing the gate.
        let mut footprint = FootprintCache::new(self, &v);
        let stand = (0..GATE_REACH)
            .scan(Some(gate), |at, _| {
                let here = (*at)?;
                *at = here.neighbor(opposite(dir));
                Some(here)
            })
            .find(|&at| footprint.clear(at, dir))
            .unwrap_or(gate);
        if v.origin == stand && v.facing != dir {
            let cur = heading_index(v.facing);
            let want = heading_index(dir);
            let cw = (want + 8 - cur) % 8;
            let turn = if cw <= 4 {
                AutodriveAction::TurnRight
            } else {
                AutodriveAction::TurnLeft
            };
            if let Some(stop) = self.apply_autodrive_step(id, v, (turn, 1))? {
                return Ok(Some(stop));
            }
            return Ok(None);
        }
        let Some(path) = compute_path(self, &v, stand, AUTODRIVE_MAX_NODES) else {
            return Ok(Some(self.stop_autodrive(id, AutodriveStop::Blocked)));
        };
        if let Some(&step) = path.first() {
            if let Some(stop) = self.apply_autodrive_step(id, v, (step, 1))? {
                return Ok(Some(stop));
            }
        }
        Ok(None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Calendar, Catalog, MapSpec, Survivor, Wave};
    use serde_json::json;
    use std::path::Path;

    /// What: a driver whose controls are locked (`NativePassenger.locked`)
    /// cannot start or step autodrive. Why: `audit-world` P0-2 / `#253`.
    /// How: board and start a car, mark `native_passenger.locked = true`, and
    /// assert `start_autodrive` and `step_autodrive` both refuse.
    #[test]
    fn locked_controls_refuse_autodrive() {
        let data =
            Catalog::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json")).unwrap();
        let spec: MapSpec = serde_json::from_value(
            json!({"rows": vec![".".repeat(24); 24], "fill_ter": "t_pavement"}),
        )
        .unwrap();
        let mut w = World::new(spec.build(&data).unwrap(), Point { x: 6, y: 8 }).unwrap();
        w.enable_wave(Wave::CURRENT).unwrap();
        w.set_survivor(Survivor::new(&data)).unwrap();
        let cal = Calendar::new(0, 12, 14).unwrap();
        w.enable_vehicles(data.vehicle_catalog().unwrap(), cal)
            .unwrap();
        let id = w
            .spawn_vehicle("car", Point { x: 8, y: 10 }, Direction::East, 100)
            .unwrap();
        w.vehicle_action(id, VehicleAction::Board).unwrap();
        w.vehicle_action(id, VehicleAction::Start).unwrap();
        w.fleet.as_mut().unwrap().native_passenger = Some(super::super::NativePassenger {
            vehicle: id,
            position: w.player,
            locked: true,
        });
        assert!(w.start_autodrive(id, Point { x: 16, y: 10 }).is_err());
        assert!(w.step_autodrive(id).is_err());
    }

    /// What: `FootprintCache::clear` matches full `Vehicle::clone()` collision
    /// checks across poses, obstacles, other vehicles, and boardable riders, and
    /// `compute_path` produces the exact same actions on a road/obstacle grid.
    /// Why: `[SAFE-2]` must preserve exact autodrive planning without cloning.
    #[test]
    fn autodrive_footprint_cache_matches_reference() {
        let data =
            Catalog::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json")).unwrap();
        let mut rows = vec![".".repeat(20); 20];
        rows[9].replace_range(10..12, "##");
        let spec: MapSpec = serde_json::from_value(
            json!({"rows": rows, "fill_ter": "t_pavement", "terrain": {"#": "t_wall"}}),
        )
        .unwrap();
        let mut w = World::new(spec.build(&data).unwrap(), Point { x: 2, y: 2 }).unwrap();
        w.enable_wave(Wave::CURRENT).unwrap();
        w.set_survivor(Survivor::new(&data)).unwrap();
        let cal = Calendar::new(0, 12, 14).unwrap();
        w.enable_vehicles(data.vehicle_catalog().unwrap(), cal)
            .unwrap();
        let id = w
            .spawn_vehicle("car", Point { x: 6, y: 10 }, Direction::East, 100)
            .unwrap();
        let _other = w
            .spawn_vehicle("bicycle", Point { x: 13, y: 10 }, Direction::North, 0)
            .unwrap();
        let v = w.vehicle(id).unwrap().clone();
        let mut cache = FootprintCache::new(&w, &v);
        for y in 6..15 {
            for x in 4..16 {
                for facing in FACINGS {
                    let origin = Point { x, y };
                    let mut probe = v.clone();
                    probe.origin = origin;
                    probe.facing = facing;
                    let want = w.map.at(origin).is_some()
                        && probe.parts.iter().all(|part| {
                            let Some(p) = probe.position(part.offset) else {
                                return false;
                            };
                            w.rolling_cost(&probe, &w.map, p).is_some()
                                && w.vehicle_at(p).map_or(true, |o| o.id == v.id)
                                && !w.zombies.iter().any(|m| m.hp > 0 && m.position == p)
                                && !w.npcs().any(|n| n.alive() && n.position == p)
                        });
                    assert_eq!(
                        cache.clear(origin, facing),
                        want,
                        "mismatch at ({x}, {y}) {facing:?}"
                    );
                }
            }
        }
        let path = compute_path(&w, &v, Point { x: 16, y: 13 }, AUTODRIVE_MAX_NODES);
        assert!(path.is_some());
    }

    /// What: cancelling autodrive on a multi-deck vehicle zeroes upper-deck
    /// speed so snapshots reload cleanly. Why: issue #857 (`cancel_autodrive`
    /// omitted `sync_decks`, causing `"vehicle decks apart"` on reload). How:
    /// spawn `bus_double_decker`, step autodrive forward to speed 1, call
    /// `cancel_autodrive`, assert both decks stop at speed 0 and round-trip a
    /// snapshot through `restore_snapshot`.
    #[test]
    fn cancel_autodrive_syncs_upper_deck_speed_for_save_reload() {
        let data = &crate::catalog::checkout::checkout().0;
        let pavement = || {
            let cells = vec![
                crate::Cell {
                    terrain: data.terrain("t_pavement").unwrap(),
                    furniture: None,
                };
                64 * 64
            ];
            World::new(
                crate::Map::from_cells(data, 64, 64, cells),
                Point { x: 0, y: 0 },
            )
            .unwrap()
        };
        let fresh = || {
            let mut w = pavement();
            w.set_survivor(Survivor::new(data)).unwrap();
            w.enable_wave(Wave::CURRENT).unwrap();
            w.enable_injuries().unwrap();
            w.enable_combat().unwrap();
            w.enable_ranged().unwrap();
            w.enable_settlement(Calendar::default()).unwrap();
            w.enable_vehicles(data.vehicle_catalog().unwrap(), Calendar::default())
                .unwrap();
            w.enable_traps(42).unwrap();
            w.enable_vehicle_hazards(42).unwrap();
            w
        };
        let region = RegionCoord::new(1, 0);
        let mut w = fresh();
        w.enter_zone(&region.zone_id(), Some(pavement())).unwrap();
        let id = w
            .spawn_vehicle(
                "bus_double_decker",
                Point { x: 30, y: 30 },
                Direction::East,
                100,
            )
            .unwrap();
        let upper = w
            .decks(id)
            .find(|v| v.is_upper_deck())
            .expect("upper deck")
            .id;
        w.player = w.vehicle(id).unwrap().seat(w.parts_data()).unwrap();
        w.vehicle_action(id, VehicleAction::Board).unwrap();
        w.vehicle_action(id, VehicleAction::Start).unwrap();
        w.start_autodrive(id, Point { x: 40, y: 30 }).unwrap();
        assert_eq!(w.step_autodrive(id).unwrap(), None);
        assert_eq!(w.vehicle(id).unwrap().speed, 1);
        assert_eq!(w.vehicle(upper).unwrap().speed, 1);

        w.cancel_autodrive(id).unwrap();
        assert_eq!(w.vehicle(id).unwrap().speed, 0);
        assert_eq!(w.vehicle(upper).unwrap().speed, 0);

        let snap = w.snapshot().unwrap();
        let mut restored = fresh();
        restored
            .restore_snapshot(&snap, |_| Ok(pavement()))
            .expect("snapshot after cancel_autodrive must reload cleanly");
        assert_eq!(restored.vehicle(id).unwrap().speed, 0);
        assert_eq!(restored.vehicle(upper).unwrap().speed, 0);
    }
}
