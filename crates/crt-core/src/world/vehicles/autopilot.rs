//! Cruise control, autopilot (follow & patrol) and remote control of a vehicle,
//! after BN `vehicle_use.cpp` (`toggle_autopilot`), `vehicle.cpp`
//! (`autopilot_patrol`, `drive_to_local_target`, `remote_controlled`),
//! `vehicle_move.cpp` (`gain_moves`, `cruise_thrust`) and `iuse.cpp` (`remoteveh`).

use super::{
    drive::{Push, VehicleReport},
    systems::{Case, System},
    Vehicle, VehicleCatalog, World, FACINGS,
};
use crate::{random::Random, world::gates, Point, MOVES_PER_TURN};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};

/// BN checks reality-bubble bounds for remote control (`g->m.inbounds`).
pub(super) const REMOTE_RANGE: u16 = 60;
/// `remotevehcontrol` uses one battery charge every ten turns (`turns_per_charge`).
const REMOTE_TURNS_PER_CHARGE: u64 = 10;
/// BN's alert volume when autopilot stops for an obstacle.
const ALERT_NOISE: u8 = 60;

/// What an empty vehicle's autopilot is doing.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AutopilotMode {
    #[default]
    Off,
    Follow,
    Patrol,
}

fn is_off(mode: &AutopilotMode) -> bool {
    *mode == AutopilotMode::Off
}

fn is_zero_u16(n: &u16) -> bool {
    *n == 0
}

fn is_zero_u64(n: &u64) -> bool {
    *n == 0
}

/// Saved state of cruise control, autopilot and remote control on one vehicle.
/// Omitted from snapshots while idle.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Autopilot {
    /// Explicit target in squares per turn. New ground vehicles start at zero.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) cruise: Option<i8>,
    /// A driver who switched cruise off keeps the old target for reactivation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    paused_cruise: Option<i8>,
    #[serde(default, skip_serializing_if = "is_off")]
    pub(super) mode: AutopilotMode,
    /// Chebyshev distance kept behind the survivor when following.
    #[serde(default, skip_serializing_if = "is_zero_u16")]
    pub(super) follow_distance: u16,
    /// Normalized inclusive corners `[min, max]` of the patrol rectangle.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) patrol_zone: Option<[Point; 2]>,
    /// Current patrol waypoint.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) target: Option<Point>,
    /// Whether the survivor drives this vehicle remotely right now.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(super) remote: bool,
    /// Carried `REMOTEVEH` item. A live link without one uses the implant.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) remote_item: Option<u64>,
    /// Last clock second already processed (prevents double-ticks and keeps
    /// split waits identical to a single long wait).
    #[serde(default, skip_serializing_if = "is_zero_u64")]
    pub(super) last_second: u64,
}

impl Autopilot {
    pub(super) fn is_empty(&self) -> bool {
        self.cruise.is_none()
            && self.paused_cruise.is_none()
            && self.mode == AutopilotMode::Off
            && self.follow_distance == 0
            && self.patrol_zone.is_none()
            && self.target.is_none()
            && !self.remote
            && self.remote_item.is_none()
    }

    /// Whether an unattended vehicle may keep its engine running.
    pub(super) fn controls_unattended(&self) -> bool {
        self.mode != AutopilotMode::Off || self.remote
    }

    fn stop_autopilot(&mut self) {
        self.mode = AutopilotMode::Off;
        self.follow_distance = 0;
        self.patrol_zone = None;
        self.target = None;
    }

    fn stop_remote(&mut self) {
        self.remote = false;
        self.remote_item = None;
    }

    fn normalize(&mut self) {
        if self.is_empty() {
            self.last_second = 0;
        }
    }
}

pub(super) const ROW: System = System {
    name: "autopilot",
    wave: gates::VEH_CRUISE,
    reads: &["epower", "rolling_resistance"],
    check: Some(check),
    pass,
    load,
    dark,
    ..System::NONE
};

impl Vehicle {
    /// BN `toggle_autopilot`: requires working `AUTOPILOT` and either
    /// `CTRL_ELECTRONIC` or `REMOTE_CONTROLS`.
    pub(super) fn has_autopilot(&self, data: &VehicleCatalog) -> bool {
        let has = |flag| self.flagged(data, flag).next().is_some();
        has("AUTOPILOT") && (has("CTRL_ELECTRONIC") || has("REMOTE_CONTROLS"))
    }

    /// Whether this vehicle has a working `REMOTE_CONTROLS` part.
    pub(super) fn has_remote_controls(&self, data: &VehicleCatalog) -> bool {
        self.flagged(data, "REMOTE_CONTROLS").next().is_some()
    }

    /// BN's default follow distance: `12 + mount_max.y * 3`.
    fn default_follow_distance(&self) -> u16 {
        let max_y = self
            .parts
            .iter()
            .map(|p| p.offset[1])
            .max()
            .unwrap_or(0)
            .max(0) as u16;
        12 + max_y * 3
    }

    pub(super) fn is_remote(&self) -> bool {
        self.systems.autopilot.as_ref().is_some_and(|a| a.remote)
    }

    pub(super) fn uses_implant_remote(&self) -> bool {
        self.systems
            .autopilot
            .as_ref()
            .is_some_and(|a| a.remote && a.remote_item.is_none())
    }

    /// Only the small remote drones have directional quad rotors. A
    /// helicopter still needs its own take-off and flight rules.
    pub(super) fn has_drone_rotors(&self, data: &VehicleCatalog) -> bool {
        self.working(data)
            .any(|(part, def)| part.part == "drone_rotors" && def.has_flag("ROTOR"))
    }

    fn remote_engine_ready(&self, data: &VehicleCatalog) -> bool {
        self.source(data, 2).is_some()
            && (!matches!(self.prototype.as_str(), "delivery_drone" | "combat_drone")
                || self.has_drone_rotors(data))
    }

    pub(super) fn autopilot_mode(&self) -> AutopilotMode {
        self.systems
            .autopilot
            .as_ref()
            .map_or(AutopilotMode::Off, |a| a.mode)
    }

    pub(super) fn note_driven_second(&mut self, second: u64) {
        if let Some(a) = &mut self.systems.autopilot {
            a.last_second = a.last_second.max(second);
        }
    }

    pub(super) fn aim_cruise(&mut self, speed: i8, second: u64) {
        let a = self.systems.autopilot.get_or_insert_with(Default::default);
        a.cruise = Some(speed);
        a.paused_cruise = None;
        a.last_second = second;
    }

    pub(super) fn clear_cruise(&mut self) {
        if let Some(a) = &mut self.systems.autopilot {
            a.cruise = None;
            a.paused_cruise = a.paused_cruise.map(|_| 0);
            if a.is_empty() {
                self.systems.autopilot = None;
            }
        }
    }

    pub(super) fn stop_autopilot_if_active(&mut self) {
        if let Some(a) = &mut self.systems.autopilot {
            a.stop_autopilot();
            if a.is_empty() {
                self.systems.autopilot = None;
            }
        }
    }
}

fn load(v: &Vehicle, data: &VehicleCatalog) -> u64 {
    if v.autopilot_mode() == AutopilotMode::Off {
        return 0;
    }
    v.working(data)
        .filter(|(_, d)| d.flags.contains("AUTOPILOT") && d.epower < 0)
        .map(|(_, d)| u64::from(d.epower.unsigned_abs()))
        .sum()
}

fn dark(v: &mut Vehicle) {
    let Some(a) = &mut v.systems.autopilot else {
        return;
    };
    let was_remote = a.remote;
    let was_auto = a.mode != AutopilotMode::Off;
    a.stop_autopilot();
    a.stop_remote();
    if a.is_empty() {
        v.systems.autopilot = None;
    }
    if (was_remote || was_auto) && v.speed == 0 {
        v.engine_on = false;
    }
}

fn chebyshev(a: Point, b: Point) -> u16 {
    a.x.abs_diff(b.x).max(a.y.abs_diff(b.y))
}

fn normalize_rect([a, b]: [Point; 2]) -> [Point; 2] {
    [
        Point {
            x: a.x.min(b.x),
            y: a.y.min(b.y),
        },
        Point {
            x: a.x.max(b.x),
            y: a.y.max(b.y),
        },
    ]
}

fn facing_vector(facing: crate::Direction) -> (f64, f64) {
    use crate::Direction::*;
    match facing {
        East => (1.0, 0.0),
        SouthEast => (1.0, 1.0),
        South => (0.0, 1.0),
        SouthWest => (-1.0, 1.0),
        West => (-1.0, 0.0),
        NorthWest => (-1.0, -1.0),
        North => (0.0, -1.0),
        NorthEast => (1.0, -1.0),
    }
}

/// Steering input (`-1`, `0`, `1`) toward `target`, matching BN's
/// `get_angle_from_targ` cross/dot product sign and 10° deadzone.
fn steer_toward(v: &Vehicle, target: Point) -> i8 {
    let (fx, fy) = facing_vector(v.facing);
    let tx = f64::from(target.x) - f64::from(v.origin.x);
    let ty = f64::from(target.y) - f64::from(v.origin.y);
    if tx == 0.0 && ty == 0.0 {
        return 0;
    }
    let cross = fx * ty - tx * fy;
    let dot = fx * tx + fy * ty;
    let angle = cross.atan2(dot).to_degrees();
    if angle > 10.0 {
        1
    } else if angle < -10.0 {
        -1
    } else {
        0
    }
}

/// Choose a waypoint on the opposite shorter edge of the patrol zone, matching
/// BN's `autopilot_patrol`.
fn pick_patrol_target(v: &Vehicle, [min, max]: [Point; 2], second: u64) -> Point {
    let mut rng = Random(u64::from(v.id) ^ second.wrapping_mul(0x9e37_79b9_7f4a_7c15));
    let x_side = (max.x - min.x) < (max.y - min.y);
    let (a, b) = if x_side {
        let span = u64::from(max.x - min.x) + 1;
        let x = min.x + rng.below(span) as u16;
        (Point { x, y: min.y }, Point { x, y: max.y })
    } else {
        let span = u64::from(max.y - min.y) + 1;
        let y = min.y + rng.below(span) as u16;
        (Point { x: min.x, y }, Point { x: max.x, y })
    };
    if chebyshev(b, v.origin) >= chebyshev(a, v.origin) {
        b
    } else {
        a
    }
}

fn check(case: &Case<'_, '_>) -> Result<()> {
    let Some(a) = &case.vehicle.systems.autopilot else {
        return Ok(());
    };
    ensure!(!a.is_empty(), "empty autopilot record");
    // A folded bicycle can remember the driver's switch, but cannot
    // carry a live cruise target, autonomous mode or remote connection.
    ensure!(
        case.vehicle.folded_item.is_none() || a.paused_cruise.is_some() && !a.controls_unattended(),
        "autopilot on a folded vehicle"
    );
    if let Some(speed) = a.paused_cruise {
        ensure!(
            case.world.in_wave(gates::VEH_CRUISE_PEDALS)
                && a.cruise.is_none()
                && (-2..=4).contains(&speed),
            "invalid paused cruise target"
        );
    }
    if let Some(speed) = a.cruise {
        ensure!((-2..=4).contains(&speed), "invalid cruise speed");
    }
    let map = case
        .world
        .zone_map(&case.vehicle.zone)
        .context("unknown vehicle zone")?;
    match a.mode {
        AutopilotMode::Off => {
            ensure!(
                a.follow_distance == 0 && a.patrol_zone.is_none() && a.target.is_none(),
                "autopilot parameters while off"
            );
        }
        AutopilotMode::Follow => {
            ensure!(
                case.saved.whole(case.vehicle).has_autopilot(case.data)
                    && a.follow_distance > 0
                    && a.patrol_zone.is_none()
                    && a.target.is_none(),
                "invalid follow autopilot"
            );
        }
        AutopilotMode::Patrol => {
            ensure!(
                case.saved.whole(case.vehicle).has_autopilot(case.data) && a.follow_distance == 0,
                "invalid patrol autopilot"
            );
            let [min, max] = a.patrol_zone.context("patrol without zone")?;
            ensure!(
                min.x <= max.x && min.y <= max.y && map.at(min).is_some() && map.at(max).is_some(),
                "invalid patrol zone"
            );
            if let Some(target) = a.target {
                ensure!(map.at(target).is_some(), "patrol target outside map");
            }
        }
    }
    if a.remote {
        ensure!(
            case.saved
                .whole(case.vehicle)
                .has_remote_controls(case.data)
                && case.saved.boarded != Some(case.vehicle.id),
            "invalid remote control"
        );
        if let Some(item) = a.remote_item {
            ensure!(
                case.world.is_carried_remote(item),
                "missing remote controller item"
            );
        } else {
            ensure!(
                case.world.bionic_active("bio_remote")
                    && case.world.remote_in_range(case.vehicle, case.data)
                    && case
                        .saved
                        .whole(case.vehicle)
                        .remote_engine_ready(case.data),
                "missing link to remote control implant"
            );
        }
    } else {
        ensure!(a.remote_item.is_none(), "remote item without remote mode");
    }
    Ok(())
}

/// Whether `v` can move one step at `(steer, speed)` without hitting anything.
fn path_clear(world: &World<'_>, v: &Vehicle, data: &VehicleCatalog, steer: i8, speed: i8) -> bool {
    let mut heading = FACINGS
        .iter()
        .position(|&dir| dir == v.facing)
        .expect("heading");
    let mut candidate = v.clone();
    let mut cost = 2;
    if steer != 0 {
        for _ in 0..2 {
            heading = (heading + 8).wrapping_add_signed(isize::from(steer)) % 8;
            candidate.facing = FACINGS[heading];
            if world.bump(v, &candidate, &mut cost).is_some() {
                return false;
            }
            candidate.origin = v.origin;
        }
    }
    let direction = FACINGS[(heading + if speed < 0 { 4 } else { 0 }) % 8];
    let mut prev = v.clone();
    prev.facing = FACINGS[heading];
    for _ in 0..speed.unsigned_abs() {
        if world.crosses_edge(&prev, direction) {
            return false;
        }
        let Some(next_origin) = prev.origin.neighbor(direction) else {
            return false;
        };
        candidate.origin = next_origin;
        candidate.facing = prev.facing;
        if world.bump(&prev, &candidate, &mut cost).is_some() {
            return false;
        }
        prev.origin = next_origin;
    }
    let _ = data;
    true
}

fn pass(world: &mut World<'_>, id: u32, start: u64) {
    let now = world.elapsed_moves;
    let first = start / u64::from(MOVES_PER_TURN) + 1;
    let last = now / u64::from(MOVES_PER_TURN);
    if first > last {
        return;
    }
    if world
        .vehicle(id)
        .and_then(|v| v.systems.autopilot.as_ref())
        .map_or(true, |a| a.cruise.is_none() && !a.controls_unattended())
    {
        return;
    }
    let tick = |world: &mut World<'_>| {
        for second in first..=last {
            if !tick_vehicle(world, id, second) {
                break;
            }
        }
    };
    // An autopilot drives on below a passenger upstairs.
    let v = world.vehicle(id).expect("checked");
    let below = v.has_decks()
        && v.zone != world.active_zone()
        && world.is_heard(v)
        && v.autopilot_mode() != AutopilotMode::Off;
    if below {
        let zone = v.zone.clone();
        world.swap_floor(&zone, tick);
    } else {
        tick(world);
    }
}

/// Process one clock second for vehicle `id`. Returns `false` if the vehicle
/// became idle or disappeared.
fn tick_vehicle(world: &mut World<'_>, id: u32, second: u64) -> bool {
    let Some(mut v) = world.vehicle(id).cloned() else {
        return false;
    };
    let Some(mut a) = v.systems.autopilot.take() else {
        return false;
    };
    if a.last_second >= second {
        return true;
    }
    a.last_second = second;
    let data = world.fleet.as_ref().expect("enabled").data.clone();
    let finish = |world: &mut World<'_>, mut v: Vehicle, mut a: Autopilot| {
        a.normalize();
        v.systems.autopilot = (!a.is_empty()).then_some(a);
        let keep = v.systems.autopilot.is_some();
        *world.vehicle_mut(id) = v;
        world.sync_decks();
        keep
    };

    // Validate and bill active remote control link.
    if a.remote {
        let valid_link = world.hp > 0
            && world.remote_in_range(&v, &data)
            && world.whole(&v).remote_engine_ready(&data)
            && a.remote_item.map_or_else(
                || world.bionic_active("bio_remote"),
                |item| {
                    world.is_carried_remote(item)
                        && world.power(item).is_some_and(|(_, level)| level > 0)
                },
            );
        if !valid_link {
            a.stop_remote();
            if a.mode == AutopilotMode::Off {
                v.speed = 0;
                v.engine_on = false;
            }
            finish(world, v, a);
            return false;
        }
        if second % REMOTE_TURNS_PER_CHARGE == 0 {
            if let Some(item) = a.remote_item {
                if let Some((holder, level)) = world.power(item) {
                    if level == 0 || !world.drain(holder, 1) {
                        a.stop_remote();
                        if a.mode == AutopilotMode::Off {
                            v.speed = 0;
                            v.engine_on = false;
                        }
                    }
                }
            }
        }
    }

    let aboard_driver = world.is_aboard(id) && !world.passenger_only();
    let mode = a.mode;

    // Autopilot modes run only on the active map with a living player.
    if mode != AutopilotMode::Off {
        let able = world.whole(&v).has_autopilot(&data);
        if world.hp == 0 || v.zone != world.active_zone() || !able {
            if world.hp == 0 || !able {
                a.stop_autopilot();
                v.speed = 0;
                v.engine_on = false;
            }
            finish(world, v, a);
            return false;
        }
        if mode == AutopilotMode::Follow && world.boarded_vehicle().is_some() {
            a.stop_autopilot();
            v.speed = 0;
            v.engine_on = false;
            finish(world, v, a);
            return false;
        }
        if !v.engine_on || world.drive_source(&v, &data, 2).is_none() {
            a.stop_autopilot();
            v.speed = 0;
            v.engine_on = false;
            finish(world, v, a);
            return false;
        }

        let target = match mode {
            AutopilotMode::Follow => {
                let dist = chebyshev(v.origin, world.player);
                if dist <= a.follow_distance.max(2) {
                    v.speed = 0;
                    return finish(world, v, a);
                }
                world.player
            }
            AutopilotMode::Patrol => {
                let Some(rect) = a.patrol_zone else {
                    a.stop_autopilot();
                    v.speed = 0;
                    v.engine_on = false;
                    finish(world, v, a);
                    return false;
                };
                if a.target.map_or(true, |wp| chebyshev(v.origin, wp) <= 3) {
                    a.target = Some(pick_patrol_target(&v, rect, second));
                }
                a.target.expect("patrol target")
            }
            AutopilotMode::Off => unreachable!(),
        };

        let limit = if world.vehicle_hazards_enabled() {
            world.rolling_limit(&v, &data)
        } else {
            4
        };
        if limit == 0 {
            v.systems.autopilot = Some(a);
            stop_for_obstacle(world, id, v, second);
            return false;
        }
        let steer = if v.working(&data).any(|(_, d)| d.flags.contains("STEERABLE")) {
            steer_toward(&v, target)
        } else {
            0
        };
        let desired = match mode {
            AutopilotMode::Follow if world.running => 2_i8.min(limit),
            _ => 1_i8.min(limit),
        };
        let next_speed = (v.speed + (desired - v.speed).signum()).clamp(0, desired);
        if next_speed > 0 {
            let clear = path_clear(world, &v, &data, steer, next_speed);
            if !clear {
                v.systems.autopilot = Some(a);
                stop_for_obstacle(world, id, v, second);
                return false;
            }
            v.systems.autopilot = Some(a);
            let mut next = world.clone();
            let mut report = VehicleReport::default();
            next.hold_blows();
            if next
                .drive(
                    &mut v,
                    &data,
                    Push::Autopilot {
                        steer,
                        speed: next_speed,
                    },
                    &mut report,
                    None,
                )
                .is_err()
            {
                stop_for_obstacle(world, id, v, second);
                return false;
            }
            let mine = next.wheel_hit().is_some();
            next.clear_wheel_hit();
            if report.collision || report.edge.is_some() || !v.engine_on || mine {
                v.stop_autopilot_if_active();
                v.speed = 0;
                if report.collision || report.edge.is_some() {
                    v.engine_on = false;
                }
            }
            next.commit_ride(v);
            *world = next;
            return true;
        }
        return finish(world, v, a);
    }

    // Plain cruise control (boarded driver or remote operator).
    let Some(goal) = a.cruise else {
        return finish(world, v, a);
    };
    let active_operator = aboard_driver || a.remote;
    if !active_operator || !v.engine_on || v.systems.coast.is_some() {
        return finish(world, v, a);
    }
    // The autopilot is detached during this pass, so check its remote
    // flag here before applying the ground vehicle's wheel limit.
    let limit = if a.remote && v.has_drone_rotors(&data) {
        4
    } else {
        world.cruise_limit(&v, &data)
    };
    if limit == 0 {
        v.speed = 0;
        return finish(world, v, a);
    }
    let clamped_goal = goal.clamp(-limit.min(2), limit);
    let next_speed = v.speed + (clamped_goal - v.speed).signum();
    if next_speed == 0 {
        v.speed = 0;
        return finish(world, v, a);
    }
    let push = if aboard_driver {
        Push::Cruise {
            steer: 0,
            speed: next_speed,
        }
    } else {
        Push::Autopilot {
            steer: 0,
            speed: next_speed,
        }
    };
    v.systems.autopilot = Some(a);
    let mut next = world.clone();
    let mut report = VehicleReport::default();
    next.hold_blows();
    let driven = next
        .go_to_wheels()
        .and_then(|_| next.drive(&mut v, &data, push, &mut report, None));
    if driven.is_err() {
        v.engine_on = false;
        v.speed = 0;
        v.clear_cruise();
        *world.vehicle_mut(id) = v;
        world.sync_decks();
        return false;
    }
    let mine = next.wheel_hit().is_some();
    next.clear_wheel_hit();
    if report.collision || report.edge.is_some() || !v.engine_on || mine {
        v.clear_cruise();
        v.speed = 0;
        if report.collision || report.edge.is_some() {
            v.engine_on = false;
        }
    }
    next.commit_ride(v);
    if next.leave_wheels(None).is_err() {
        return false;
    }
    *world = next;
    true
}

fn stop_for_obstacle(world: &mut World<'_>, id: u32, mut v: Vehicle, second: u64) {
    let origin = v.origin;
    v.stop_autopilot_if_active();
    v.speed = 0;
    v.engine_on = false;
    *world.vehicle_mut(id) = v;
    world.sync_decks();
    world.noise(origin, ALERT_NOISE, second * u64::from(MOVES_PER_TURN));
}

/// What a BN save says about the driving of one vehicle.
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub(in crate::world) struct BnAutopilot {
    /// BN `is_following`: it keeps after its owner.
    pub follow: bool,
    /// 0 takes BN's distance for the size of the vehicle.
    pub follow_distance: u16,
    /// BN `cruise_velocity` in cm/s, remembered even when switched off.
    pub cruise_velocity: i32,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub cruise_off: bool,
    /// BN `is_patrolling`.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub patrol: bool,
}

/// Autopilot parameters imported from a BN save (`b-vehicle-parts`).
pub(in crate::world) struct ImportedAutopilot {
    pub engine_on: bool,
    pub cruise: Option<i8>,
    pub paused_cruise: Option<i8>,
    pub mode: AutopilotMode,
    pub follow_distance: u16,
    pub patrol_zone: Option<[Point; 2]>,
    pub target: Option<Point>,
}

impl World<'_> {
    pub fn cruise_enabled(&self) -> bool {
        self.fleet.is_some() && self.in_wave(gates::VEH_CRUISE)
    }

    pub fn vehicle_has_autopilot(&self, id: u32) -> bool {
        let Some(fleet) = &self.fleet else {
            return false;
        };
        self.vehicle(id)
            .is_some_and(|v| self.whole(v).has_autopilot(&fleet.data))
    }

    pub fn vehicle_has_remote(&self, id: u32) -> bool {
        let Some(fleet) = &self.fleet else {
            return false;
        };
        self.vehicle(id)
            .is_some_and(|v| self.whole(v).has_remote_controls(&fleet.data))
    }

    pub fn vehicle_cruise(&self, id: u32) -> Option<i8> {
        let v = self.lowest_deck(id)?;
        if let Some(a) = &v.systems.autopilot {
            if a.cruise.is_some() || a.paused_cruise.is_some() {
                return a.cruise;
            }
        }
        self.cruise_pedals(v).then_some(0)
    }

    /// Aircraft use their own throttle and lift limits. Keep the default
    /// implicit so a parked fleet needs no timers or extra save records.
    pub(super) fn cruise_pedals(&self, v: &Vehicle) -> bool {
        self.in_wave(gates::VEH_CRUISE_PEDALS)
            && self
                .fleet
                .as_ref()
                .is_some_and(|fleet| !v.has_lift(&fleet.data))
    }

    pub(super) fn cruise_limit(&self, v: &Vehicle, data: &VehicleCatalog) -> i8 {
        if !self.vehicle_hazards_enabled()
            || self.in_wave(gates::VEH_CRUISE_PEDALS) && self.is_watercraft_ready(v, data)
        {
            4
        } else {
            self.rolling_limit(v, data)
        }
    }

    /// The driver's speed keys set this target immediately. The vehicle
    /// responds on the next turn. Aircraft and older games use direct throttle.
    pub fn cruise_pedal_target(&self, id: u32) -> Option<i8> {
        let v = self.lowest_deck(id)?;
        if self.cruise_pedals(v) {
            self.vehicle_cruise(id)
        } else {
            None
        }
    }

    /// BN toggles the switch without losing the speed the driver selected.
    pub fn toggle_vehicle_cruise(&mut self, id: u32) -> Result<()> {
        let v = self.lowest_deck(id).context("unknown vehicle")?;
        let target = self.vehicle_cruise(id).is_none().then(|| {
            v.systems
                .autopilot
                .as_ref()
                .and_then(|a| a.paused_cruise)
                .unwrap_or(0)
        });
        self.set_vehicle_cruise(id, target)
    }

    pub fn vehicle_autopilot_mode(&self, id: u32) -> AutopilotMode {
        self.lowest_deck(id)
            .map_or(AutopilotMode::Off, Vehicle::autopilot_mode)
    }

    pub fn vehicle_patrol_target(&self, id: u32) -> Option<Point> {
        self.lowest_deck(id)?.systems.autopilot.as_ref()?.target
    }

    pub fn vehicle_remote_controlled(&self, id: u32) -> bool {
        self.lowest_deck(id).is_some_and(Vehicle::is_remote)
    }

    /// The vehicle currently under remote control, if any.
    pub fn remote_vehicle(&self) -> Option<u32> {
        self.vehicles().find(|v| v.is_remote()).map(|v| v.id)
    }

    pub(in crate::world) fn implant_remote_vehicle(&self) -> Option<u32> {
        self.vehicles()
            .find(|v| v.uses_implant_remote())
            .map(|v| v.id)
    }

    pub(in crate::world) fn remote_link_operable(&self, id: u32) -> bool {
        let Some(fleet) = &self.fleet else {
            return false;
        };
        self.hp > 0
            && self.boarded_vehicle().is_none()
            && self.vehicle(id).is_some_and(|v| {
                self.remote_in_range(v, &fleet.data)
                    && self.whole(v).remote_engine_ready(&fleet.data)
            })
    }

    /// The implant menu offers the nearest operable vehicle. The vehicle
    /// menu can also select a specific adjacent drone.
    pub fn bionic_remote_target(&self) -> Option<u32> {
        if !self.has_bionic("bio_remote")
            || !self.cruise_enabled()
            || self.boarded_vehicle().is_some()
        {
            return None;
        }
        let data = &self.fleet.as_ref()?.data;
        self.vehicles()
            .filter(|v| !v.is_upper_deck())
            .filter(|v| self.remote_in_range(v, data) && self.whole(v).remote_engine_ready(data))
            .min_by_key(|v| (chebyshev(v.origin, self.player), v.id))
            .map(|v| v.id)
    }

    /// The vehicles that a remote control can take now, the nearest first.
    pub fn remote_targets(&self) -> Vec<u32> {
        let Some(fleet) = self.fleet.as_ref().filter(|_| self.cruise_enabled()) else {
            return Vec::new();
        };
        if self.boarded_vehicle().is_some() {
            return Vec::new();
        }
        let ready = |v: &&Vehicle| {
            self.remote_in_range(v, &fleet.data) && self.whole(v).remote_engine_ready(&fleet.data)
        };
        let mut found: Vec<_> = self
            .vehicles()
            .filter(|v| !v.is_upper_deck())
            .filter(ready)
            .map(|v| (chebyshev(v.origin, self.player), v.id))
            .collect();
        found.sort_unstable();
        found.into_iter().map(|(_, id)| id).collect()
    }

    pub(super) fn remote_in_range(&self, v: &Vehicle, data: &VehicleCatalog) -> bool {
        v.folded_item.is_none()
            && v.zone == self.active_zone()
            && self
                .whole(v)
                .flagged(data, "REMOTE_CONTROLS")
                .filter_map(|p| self.mount_square(v, p.offset))
                .any(|at| chebyshev(at, self.player) <= REMOTE_RANGE)
    }

    pub(in crate::world) fn is_carried_remote(&self, id: u64) -> bool {
        self.instance(id).is_some_and(|it| {
            it.position.is_none()
                && self
                    .item_definition(it.kind)
                    .is_some_and(|d| d.use_actions.contains("REMOTEVEH"))
        })
    }

    /// Find the best carried powered `REMOTEVEH` controller item.
    pub fn remote_controller_item(&self) -> Option<u64> {
        self.instances()
            .filter(|it| self.is_carried_remote(it.id))
            .filter_map(|it| Some((it.id, self.power(it.id)?.1)))
            .filter(|&(_, level)| level > 0)
            .max_by_key(|&(id, level)| (level, std::cmp::Reverse(id)))
            .map(|(id, _)| id)
    }

    /// Set or clear the cruise control target speed (`-2..=4`).
    pub fn set_vehicle_cruise(&mut self, id: u32, target: Option<i8>) -> Result<()> {
        ensure!(self.cruise_enabled(), "cruise control disabled");
        let v = self.lowest_deck(id).context("unknown vehicle")?.clone();
        let id = v.id;
        let aboard = self.is_aboard(id);
        ensure!(
            self.hp > 0
                && (aboard && !self.passenger_only()
                    || v.is_remote()
                    || self.nearby(self.deck_here(&v))),
            "vehicle out of reach"
        );
        if let Some(speed) = target {
            ensure!((-2..=4).contains(&speed), "invalid cruise speed");
        }
        let now_sec = self.elapsed_moves / u64::from(MOVES_PER_TURN);
        let mut next = v;
        if let Some(speed) = target {
            next.aim_cruise(speed, now_sec);
        } else if self.cruise_pedals(&next) {
            let a = next.systems.autopilot.get_or_insert_with(Default::default);
            a.paused_cruise = a.cruise.take().or(a.paused_cruise).or(Some(0));
        } else {
            next.clear_cruise();
        }
        *self.vehicle_mut(id) = next;
        Ok(())
    }

    /// Switch a vehicle's autopilot between `Off`, `Follow` and `Patrol`.
    pub fn set_vehicle_autopilot(
        &mut self,
        id: u32,
        mode: AutopilotMode,
        follow_distance: Option<u16>,
        patrol_zone: Option<[Point; 2]>,
    ) -> Result<()> {
        ensure!(self.cruise_enabled(), "autopilot disabled");
        let data = self.fleet.as_ref().expect("enabled").data.clone();
        let mut v = self.lowest_deck(id).context("unknown vehicle")?.clone();
        let id = v.id;
        let aboard = self.is_aboard(id);
        ensure!(
            self.hp > 0 && (aboard || v.is_remote() || self.nearby(self.deck_here(&v))),
            "vehicle out of reach"
        );
        let now_sec = self.elapsed_moves / u64::from(MOVES_PER_TURN);
        match mode {
            AutopilotMode::Off => {
                v.stop_autopilot_if_active();
                // Only a remote operator outside the vehicle can keep driving.
                if aboard || !v.is_remote() {
                    v.speed = 0;
                    v.engine_on = false;
                }
            }
            AutopilotMode::Follow => {
                ensure!(
                    self.whole(&v).has_autopilot(&data),
                    "vehicle has no autopilot"
                );
                ensure!(
                    self.drive_source(&v, &data, 2).is_some(),
                    "engine unavailable"
                );
                let distance = follow_distance
                    .filter(|&d| d > 0)
                    .unwrap_or_else(|| v.default_follow_distance());
                let a = v.systems.autopilot.get_or_insert_with(Default::default);
                a.mode = AutopilotMode::Follow;
                a.follow_distance = distance;
                a.patrol_zone = None;
                a.target = None;
                a.last_second = now_sec;
                v.engine_on = true;
            }
            AutopilotMode::Patrol => {
                ensure!(
                    self.whole(&v).has_autopilot(&data),
                    "vehicle has no autopilot"
                );
                ensure!(
                    self.drive_source(&v, &data, 2).is_some(),
                    "engine unavailable"
                );
                let rect = normalize_rect(patrol_zone.context("patrol needs a zone")?);
                let map = self.zone_map(&v.zone).context("unknown vehicle zone")?;
                ensure!(
                    map.at(rect[0]).is_some() && map.at(rect[1]).is_some(),
                    "patrol zone outside map"
                );
                let a = v.systems.autopilot.get_or_insert_with(Default::default);
                a.mode = AutopilotMode::Patrol;
                a.follow_distance = 0;
                a.patrol_zone = Some(rect);
                a.target = None;
                a.last_second = now_sec;
                v.engine_on = true;
            }
        }
        *self.vehicle_mut(id) = v;
        self.sync_decks();
        Ok(())
    }

    /// Take remote control of vehicle `id` using carried item `item`.
    pub fn start_remote_control(&mut self, id: u32, item: u64) -> Result<()> {
        self.connect_remote(id, Some(item))
    }

    /// Pay the remote controller's one charge on connection. The implant's
    /// own timer pays upkeep instead of draining a physical battery.
    pub fn start_bionic_remote(&mut self, id: u32) -> Result<()> {
        self.connect_remote(id, None)
    }

    fn connect_remote(&mut self, id: u32, item: Option<u64>) -> Result<()> {
        ensure!(self.cruise_enabled(), "remote control disabled");
        ensure!(self.hp > 0, "dead");
        ensure!(
            self.boarded_vehicle().is_none(),
            "leave current vehicle first"
        );
        if let Some(item) = item {
            ensure!(self.is_carried_remote(item), "missing remote controller");
            ensure!(
                self.power(item).is_some_and(|(_, level)| level > 0),
                "remote controller battery is empty"
            );
        }
        let data = self.fleet.as_ref().expect("enabled").data.clone();
        let mut v = self.lowest_deck(id).context("unknown vehicle")?.clone();
        let id = v.id;
        ensure!(
            self.whole(&v).has_remote_controls(&data),
            "vehicle has no remote controls"
        );
        ensure!(self.remote_in_range(&v, &data), "vehicle out of range");
        ensure!(
            self.whole(&v).remote_engine_ready(&data),
            "engine unavailable"
        );
        if item.is_none() {
            ensure!(
                self.bionic_power_j() >= 1_000,
                "remote controller needs power"
            );
            self.switch_implant("bio_remote", true)?;
            self.drain_bionic_power_j(1_000);
        }
        if let Some(other) = self
            .remote_vehicle()
            .filter(|&other| other != id || v.uses_implant_remote())
        {
            self.stop_remote_control(other)?;
        }
        let now_sec = self.elapsed_moves / u64::from(MOVES_PER_TURN);
        let a = v.systems.autopilot.get_or_insert_with(Default::default);
        a.remote = true;
        a.remote_item = item;
        a.last_second = now_sec;
        v.engine_on = true;
        *self.vehicle_mut(id) = v;
        Ok(())
    }

    /// Release remote control of vehicle `id`.
    pub fn stop_remote_control(&mut self, id: u32) -> Result<()> {
        let mut v = self.lowest_deck(id).context("unknown vehicle")?.clone();
        let id = v.id;
        if v.uses_implant_remote() && self.bionic_active("bio_remote") {
            self.switch_implant("bio_remote", false)?;
        }
        let Some(a) = v.systems.autopilot.as_mut() else {
            return Ok(());
        };
        a.stop_remote();
        if a.mode == AutopilotMode::Off {
            v.speed = 0;
            v.engine_on = false;
        }
        a.normalize();
        if a.is_empty() {
            v.systems.autopilot = None;
        }
        *self.vehicle_mut(id) = v;
        self.sync_decks();
        Ok(())
    }

    /// Stop any active remote link backed by physical controller `item`
    /// (for example, when it is dropped or thrown out of inventory).
    pub(in crate::world) fn disconnect_remote_item(&mut self, item: u64) {
        let targets: Vec<u32> = self
            .vehicles()
            .filter(|v| {
                v.systems
                    .autopilot
                    .as_ref()
                    .is_some_and(|a| a.remote && a.remote_item == Some(item))
            })
            .map(|v| v.id)
            .collect();
        for id in targets {
            let _ = self.stop_remote_control(id);
        }
    }

    /// Whether Wave 19 patrol autodrive initiation (`gates::VEH_PATROL`) is active.
    pub fn vehicle_patrol_enabled(&self) -> bool {
        self.cruise_enabled() && self.in_wave(crate::world::gates::VEH_PATROL)
    }

    /// Bounding box of enabled `VEHICLE_PATROL` zones within 60 squares of
    /// vehicle `id`, matching BN `autopilot_patrol_check` (`src/vehicle/vehicle_use.cpp:563`).
    pub fn vehicle_patrol_zone(&self, id: u32) -> Option<[Point; 2]> {
        if !self.vehicle_patrol_enabled() {
            return None;
        }
        let v = self.lowest_deck(id)?;
        if v.zone != self.active_zone() {
            return None;
        }
        self.bn_patrol_box(v.origin)
    }

    /// Start patrolling the nearby `VEHICLE_PATROL` zone around vehicle `id`,
    /// matching BN `autopilot_patrol_check` / `enable_patrol`.
    pub fn start_vehicle_patrol(&mut self, id: u32) -> Result<()> {
        ensure!(self.vehicle_patrol_enabled(), "vehicle patrol disabled");
        let rect = self
            .vehicle_patrol_zone(id)
            .context("no VEHICLE_PATROL zone within 60 squares")?;
        self.set_vehicle_autopilot(id, AutopilotMode::Patrol, None, Some(rect))
    }

    /// BN `autopilot_patrol`: the box around the VEHICLE_PATROL zones within
    /// 60 squares of the vehicle.
    fn bn_patrol_box(&self, from: Point) -> Option<[Point; 2]> {
        let squares = self
            .loot_zones()
            .filter(|zone| zone.enabled() && zone.kind() == "VEHICLE_PATROL")
            .flat_map(|zone| self.loot_zone_squares(zone))
            .filter(|at| at.x.abs_diff(from.x).max(at.y.abs_diff(from.y)) <= 60);
        squares.fold(None, |held, at| {
            let [low, high] = held.unwrap_or([at, at]);
            Some([
                Point {
                    x: low.x.min(at.x),
                    y: low.y.min(at.y),
                },
                Point {
                    x: high.x.max(at.x),
                    y: high.y.max(at.y),
                },
            ])
        })
    }

    /// Let the vehicles of a BN save go on as they drove there. BN runs a
    /// following vehicle only while its engine runs, and cruise only under a
    /// driver. A vehicle without what that needs stays parked.
    pub(in crate::world) fn import_bn_autopilots(
        &mut self,
        saved: &[(u32, bool, BnAutopilot)],
    ) -> Result<()> {
        if !self.cruise_enabled() {
            return Ok(());
        }
        let data = self.fleet.as_ref().expect("enabled").data.clone();
        for &(id, engine_was_on, record) in saved {
            let Some(v) = self.vehicle(id) else {
                continue;
            };
            let follow = record.follow
                && engine_was_on
                && self.whole(v).has_autopilot(&data)
                && self.drive_source(v, &data, 2).is_some();
            let patrol_zone = (!follow
                && record.patrol
                && engine_was_on
                && self.whole(v).has_autopilot(&data)
                && self.drive_source(v, &data, 2).is_some())
            .then(|| self.bn_patrol_box(v.origin))
            .flatten();
            // Only the boarded vehicle has kept its engine by now.
            let target = || v.native_speed(&data, self.map.catalog(), record.cruise_velocity);
            let paused_cruise = (record.cruise_off && self.cruise_pedals(v)).then(target);
            let cruise = (!record.cruise_off
                && !follow
                && patrol_zone.is_none()
                && v.engine_on
                && record.cruise_velocity != 0)
                .then(target)
                .filter(|&speed| speed != 0);
            if !follow && patrol_zone.is_none() && cruise.is_none() && paused_cruise.is_none() {
                continue;
            }
            let engine_on = follow || patrol_zone.is_some() || v.engine_on;
            self.import_autopilot(
                id,
                ImportedAutopilot {
                    engine_on,
                    cruise,
                    paused_cruise,
                    mode: if follow {
                        AutopilotMode::Follow
                    } else if patrol_zone.is_some() {
                        AutopilotMode::Patrol
                    } else {
                        AutopilotMode::Off
                    },
                    follow_distance: record.follow_distance,
                    patrol_zone,
                    target: None,
                },
            )?;
        }
        Ok(())
    }

    /// Restore autopilot state imported from a BN save (`b-vehicle-parts`).
    pub(in crate::world) fn import_autopilot(
        &mut self,
        id: u32,
        saved: ImportedAutopilot,
    ) -> Result<()> {
        ensure!(self.cruise_enabled(), "autopilot disabled");
        let data = self.fleet.as_ref().expect("enabled").data.clone();
        let mut v = self.vehicle(id).context("unknown vehicle")?.clone();
        if let Some(speed) = saved.cruise {
            ensure!((-2..=4).contains(&speed), "invalid cruise speed");
        }
        let patrol_zone = saved.patrol_zone.map(normalize_rect);
        let follow_distance = match saved.mode {
            AutopilotMode::Follow => {
                if saved.follow_distance > 0 {
                    saved.follow_distance
                } else {
                    v.default_follow_distance()
                }
            }
            _ => 0,
        };
        if saved.mode != AutopilotMode::Off {
            ensure!(
                self.whole(&v).has_autopilot(&data),
                "vehicle has no autopilot"
            );
        }
        let now_sec = self.elapsed_moves / u64::from(MOVES_PER_TURN);
        let a = Autopilot {
            cruise: saved.cruise,
            paused_cruise: saved.paused_cruise,
            mode: saved.mode,
            follow_distance,
            patrol_zone,
            target: saved.target,
            remote: false,
            remote_item: None,
            last_second: now_sec,
        };
        v.engine_on = saved.engine_on;
        v.systems.autopilot = (!a.is_empty()).then_some(a);
        *self.vehicle_mut(id) = v;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Calendar, Catalog, Direction, MapSpec, Survivor, Wave};
    use serde_json::json;

    /// What: an imported vehicle with active autopilot runs under the same
    /// rules as a player-enabled one and keeps state across save/reload. Why:
    /// acceptance 5 (`b-vehicle-parts` hook). How: import `Follow` mode with
    /// running engine, advance turns, confirm motion and snapshot round-trip.
    #[test]
    fn imported_autopilot_runs_by_the_same_rules() {
        let data = Catalog::load(std::path::Path::new(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../data/json"
        )))
        .unwrap();
        let part = |id: &str, item: &str, location: &str, epower: i32, flags: &[&str]| {
            json!({
                "type": "vehicle_part", "id": id, "item": item, "location": location,
                "durability": 100, "epower": epower, "power": 500, "flags": flags
            })
        };
        let rows = json!([
            part("t_frame", "frame", "structure", 0, &["MOUNTABLE"]),
            part("t_seat", "seat", "center", 0, &["SEAT", "BOARDABLE"]),
            part("t_controls", "vehicle_controls", "on_floor", 0, &["CONTROLS", "STEERABLE"]),
            part("t_elec", "electronics_controls", "on_floor", -25, &["CTRL_ELECTRONIC", "ENABLED_DRAINS_EPOWER"]),
            part("t_auto", "programmable_autopilot", "on_floor", -15, &["AUTOPILOT", "ENABLED_DRAINS_EPOWER"]),
            part("t_wheel", "wheel", "under", 0, &["WHEEL", "STEERABLE"]),
            json!({
                "type": "vehicle_part", "id": "t_motor", "item": "motor",
                "location": "engine_block", "durability": 100,
                "fuel_type": "battery", "epower": -500, "power": 500,
                "flags": ["ENGINE"]
            }),
            part("t_bat", "storage_battery", "fuel_source", 0, &["BATTERY"]),
            {
                "type": "vehicle", "id": "t_auto_car", "name": "auto car",
                "parts": [
                    {"x": 0, "y": 0, "parts": ["t_frame", "t_seat", "t_controls", "t_elec", "t_auto", "t_wheel", "t_motor", "t_bat"]},
                    {"x": 1, "y": 0, "parts": ["t_frame", "t_wheel"]}
                ]
            }
        ]);
        let cars = VehicleCatalog::from_json(&rows.to_string()).unwrap();
        let spec: MapSpec = serde_json::from_value(json!({
            "rows": vec![".".repeat(40); 40], "fill_ter": "t_pavement"
        }))
        .unwrap();
        let mut w = World::new(spec.build(&data).unwrap(), Point { x: 25, y: 10 }).unwrap();
        w.set_survivor(Survivor::new(&data)).unwrap();
        w.enable_wave(Wave::CURRENT).unwrap();
        w.enable_vehicles(&cars, Calendar::new(45, 12, 30).unwrap())
            .unwrap();
        let id = w
            .spawn_vehicle("t_auto_car", Point { x: 10, y: 10 }, Direction::East, 100)
            .unwrap();
        w.import_autopilot(
            id,
            ImportedAutopilot {
                engine_on: true,
                cruise: Some(1),
                paused_cruise: None,
                mode: AutopilotMode::Follow,
                follow_distance: 4,
                patrol_zone: None,
                target: None,
            },
        )
        .unwrap();
        w.advance_time(300).unwrap();
        assert!(w.vehicle(id).unwrap().origin.x > 10);
        let saved = serde_json::to_value(w.snapshot().unwrap()).unwrap();
        let mut next = World::new(spec.build(&data).unwrap(), Point { x: 25, y: 10 }).unwrap();
        next.set_survivor(Survivor::new(&data)).unwrap();
        next.enable_wave(Wave::CURRENT).unwrap();
        next.enable_vehicles(&cars, Calendar::new(45, 12, 30).unwrap())
            .unwrap();
        next.restore_snapshot(
            &serde_json::from_value(saved.clone()).unwrap(),
            |_| unreachable!(),
        )
        .unwrap();
        assert_eq!(
            serde_json::to_value(next.snapshot().unwrap()).unwrap(),
            saved
        );
    }

    fn double_decker_pavement(wall: Option<Point>) -> World<'static> {
        let data = &crate::catalog::checkout::checkout().0;
        let mut cells = vec![
            crate::Cell {
                terrain: data.terrain("t_pavement").unwrap(),
                furniture: None,
            };
            64 * 64
        ];
        if let Some(at) = wall {
            cells[usize::from(at.y) * 64 + usize::from(at.x)].terrain =
                data.terrain("t_wall").unwrap();
        }
        World::new(
            crate::Map::from_cells(data, 64, 64, cells),
            Point { x: 0, y: 0 },
        )
        .unwrap()
    }

    fn double_decker_fresh() -> World<'static> {
        let data = &crate::catalog::checkout::checkout().0;
        let mut w = double_decker_pavement(None);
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
    }

    fn double_decker_world(wall: Option<Point>) -> (World<'static>, u32, u32) {
        let region = crate::overmap::RegionCoord::new(1, 0);
        let mut w = double_decker_fresh();
        w.enter_zone(&region.zone_id(), Some(double_decker_pavement(wall)))
            .unwrap();
        let id = w
            .spawn_vehicle(
                "bus_double_decker",
                Point { x: 25, y: 30 },
                Direction::East,
                100,
            )
            .unwrap();
        let upper = w
            .decks(id)
            .find(|v| v.is_upper_deck())
            .expect("upper deck")
            .id;
        for part in ["programmable_autopilot", "drive_by_wire_controls"] {
            w.vehicle_mut(id).parts.push(super::super::VehiclePart {
                part: part.into(),
                part_id: super::super::PartCache::default(),
                offset: [0, 0],
                hp: 100,
                fuel: None,
                charges: 0,
                liquid: None,
                contents: Vec::new(),
                systems: super::super::PartSystems::default(),
            });
        }
        (w, id, upper)
    }

    fn reload_double_decker(w: &World<'static>, wall: Option<Point>) -> World<'static> {
        let snap = w.snapshot().unwrap();
        let mut restored = double_decker_fresh();
        restored
            .restore_snapshot(&snap, |_| Ok(double_decker_pavement(wall)))
            .expect("multi-deck snapshot must reload without vehicle decks apart");
        restored
    }

    /// What: turning autopilot off on a moving multi-deck vehicle zeroes
    /// upper-deck speed so saves reload cleanly. Why: issue #857
    /// (`set_vehicle_autopilot(Off)` omitted `sync_decks`, causing
    /// `"vehicle decks apart"` on reload). How: drive `bus_double_decker` to
    /// speed 1 under Follow autopilot, call `set_vehicle_autopilot(Off)`,
    /// assert both decks reach speed 0, and reload the snapshot.
    #[test]
    fn autopilot_off_syncs_upper_deck_speed_for_save_reload() {
        let (mut w, id, upper) = double_decker_world(None);
        w.player = Point { x: 25, y: 28 };
        w.set_vehicle_autopilot(id, AutopilotMode::Follow, Some(4), None)
            .unwrap();
        w.player = Point { x: 55, y: 30 };
        w.advance_time(2 * MOVES_PER_TURN).unwrap();
        assert_eq!(w.vehicle(id).unwrap().speed, 1);
        assert_eq!(w.vehicle(upper).unwrap().speed, 1);

        w.player = Point {
            x: w.vehicle(id).unwrap().origin.x,
            y: w.vehicle(id).unwrap().origin.y - 2,
        };
        w.set_vehicle_autopilot(id, AutopilotMode::Off, None, None)
            .unwrap();
        assert_eq!(w.vehicle(id).unwrap().speed, 0);
        assert_eq!(w.vehicle(upper).unwrap().speed, 0);
        let restored = reload_double_decker(&w, None);
        assert_eq!(restored.vehicle(id).unwrap().speed, 0);
        assert_eq!(restored.vehicle(upper).unwrap().speed, 0);
    }

    /// What: releasing remote control on a moving multi-deck vehicle zeroes
    /// upper-deck speed so saves reload cleanly. Why: issue #857
    /// (`stop_remote_control` omitted `sync_decks`, causing
    /// `"vehicle decks apart"` on reload). How: drive `bus_double_decker` to
    /// speed 1 under remote control, call `stop_remote_control`, assert both
    /// decks reach speed 0, and reload the snapshot.
    #[test]
    fn stop_remote_control_syncs_upper_deck_speed_for_save_reload() {
        let (mut w, id, upper) = double_decker_world(None);
        w.player = Point { x: 25, y: 26 };
        let remote = w
            .give_starting_item(w.map.catalog().item_kind("remotevehcontrol").unwrap())
            .unwrap();
        let cell = w
            .give_starting_item(w.map.catalog().item_kind("light_battery_cell").unwrap())
            .unwrap();
        w.set_initial_charge(cell, 100).unwrap();
        w.load_tool_cell(remote, cell).unwrap();
        w.start_remote_control(id, remote).unwrap();
        w.vehicle_action(
            id,
            super::super::VehicleAction::Drive {
                steer: 0,
                throttle: 1,
            },
        )
        .unwrap();
        assert_eq!(w.vehicle(id).unwrap().speed, 1);
        assert_eq!(w.vehicle(upper).unwrap().speed, 1);

        w.stop_remote_control(id).unwrap();
        assert_eq!(w.vehicle(id).unwrap().speed, 0);
        assert_eq!(w.vehicle(upper).unwrap().speed, 0);
        let restored = reload_double_decker(&w, None);
        assert_eq!(restored.vehicle(id).unwrap().speed, 0);
        assert_eq!(restored.vehicle(upper).unwrap().speed, 0);
    }

    /// What: automatic `tick_vehicle` stops (Follow arrival, cruise braking to
    /// zero, obstacle stop, and dropped remote link) keep upper-deck speed
    /// synchronized for snapshot reload. Why: issue #857 (`finish` and
    /// `stop_for_obstacle` in `autopilot.rs` wrote `v.speed = 0` without
    /// `sync_decks`). How: drive `bus_double_decker` to speed 1 and trigger
    /// each stop path, asserting both decks report speed 0 and reload cleanly.
    #[test]
    fn autopilot_tick_stops_sync_upper_deck_speed_for_save_reload() {
        // Subcase 1: Follow autopilot arrives within follow_distance (`finish`).
        let (mut w, id, upper) = double_decker_world(None);
        w.player = Point { x: 25, y: 28 };
        w.set_vehicle_autopilot(id, AutopilotMode::Follow, Some(4), None)
            .unwrap();
        w.player = Point { x: 55, y: 30 };
        w.advance_time(2 * MOVES_PER_TURN).unwrap();
        assert_eq!(w.vehicle(id).unwrap().speed, 1);
        assert_eq!(w.vehicle(upper).unwrap().speed, 1);
        w.player = Point {
            x: w.vehicle(id).unwrap().origin.x + 4,
            y: w.vehicle(id).unwrap().origin.y,
        };
        w.advance_time(MOVES_PER_TURN).unwrap();
        assert_eq!(w.vehicle(id).unwrap().speed, 0);
        assert_eq!(w.vehicle(upper).unwrap().speed, 0);
        let _ = reload_double_decker(&w, None);

        // Subcase 2: Cruise control brakes to next_speed == 0 (`finish`).
        let (mut w, id, upper) = double_decker_world(None);
        w.player = w.vehicle(id).unwrap().seat(w.parts_data()).unwrap();
        w.vehicle_action(id, super::super::VehicleAction::Board)
            .unwrap();
        w.vehicle_action(id, super::super::VehicleAction::Start)
            .unwrap();
        w.vehicle_action(
            id,
            super::super::VehicleAction::Drive {
                steer: 0,
                throttle: 1,
            },
        )
        .unwrap();
        assert_eq!(w.vehicle(id).unwrap().speed, 1);
        assert_eq!(w.vehicle(upper).unwrap().speed, 1);
        w.set_vehicle_cruise(id, Some(0)).unwrap();
        w.advance_time(MOVES_PER_TURN).unwrap();
        assert_eq!(w.vehicle(id).unwrap().speed, 0);
        assert_eq!(w.vehicle(upper).unwrap().speed, 0);
        let _ = reload_double_decker(&w, None);

        // Subcase 3: Obstacle ahead triggers `stop_for_obstacle`.
        let wall = Some(Point { x: 30, y: 30 });
        let (mut w, id, upper) = double_decker_world(wall);
        w.player = Point { x: 25, y: 28 };
        w.set_vehicle_autopilot(id, AutopilotMode::Follow, Some(2), None)
            .unwrap();
        w.player = Point { x: 55, y: 30 };
        // Advance one step at a time until moving, then until obstacle stops it.
        let mut saw_moving = false;
        for _ in 0..10 {
            w.advance_time(MOVES_PER_TURN).unwrap();
            if w.vehicle(id).unwrap().speed > 0 {
                saw_moving = true;
            } else if saw_moving {
                break;
            }
        }
        assert!(saw_moving, "bus should have moved before hitting obstacle");
        assert_eq!(w.vehicle(id).unwrap().speed, 0);
        assert_eq!(w.vehicle(upper).unwrap().speed, 0);
        let _ = reload_double_decker(&w, wall);

        // Subcase 4: Remote link invalidated mid-move (`finish`).
        let (mut w, id, upper) = double_decker_world(None);
        w.player = Point { x: 25, y: 26 };
        let remote = w
            .give_starting_item(w.map.catalog().item_kind("remotevehcontrol").unwrap())
            .unwrap();
        let cell = w
            .give_starting_item(w.map.catalog().item_kind("light_battery_cell").unwrap())
            .unwrap();
        w.set_initial_charge(cell, 100).unwrap();
        w.load_tool_cell(remote, cell).unwrap();
        w.start_remote_control(id, remote).unwrap();
        w.vehicle_action(
            id,
            super::super::VehicleAction::Drive {
                steer: 0,
                throttle: 1,
            },
        )
        .unwrap();
        assert_eq!(w.vehicle(id).unwrap().speed, 1);
        assert_eq!(w.vehicle(upper).unwrap().speed, 1);
        w.put_unit(remote, Some(Point { x: 25, y: 26 }));
        w.advance_time(MOVES_PER_TURN).unwrap();
        assert_eq!(w.vehicle(id).unwrap().speed, 0);
        assert_eq!(w.vehicle(upper).unwrap().speed, 0);
        let _ = reload_double_decker(&w, None);
    }
}

#[cfg(test)]
mod remote_tests;
