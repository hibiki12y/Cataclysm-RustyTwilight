//! Hand-grabbing and mech-pushing vehicles (`V08:grab`, `V13`).
//!
//! While a vehicle is grabbed every step is BN `game::grabbed_veh_move`: a step
//! into the held part pushes, a step away drags it behind, and a step that
//! keeps the part beside the survivor walks around it. Reuses
//! `World::shoved_mass` and `World::nudge_vehicle` from `nudge.rs`.
//! Grab state lives on `vehicles::State::grab` and is omitted from snapshots
//! while `None`.

use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};

use super::{State, World};
use crate::{
    random::Random,
    world::{gates, movement},
    Action, Direction, Outcome, Point,
};

/// The vehicle and part index currently held by the survivor.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VehicleGrab {
    pub vehicle: u32,
    pub part: usize,
}

/// Reason a hand-shove or mech-shove refused to move a vehicle.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ShoveRefusal {
    /// The survivor lacks the strength required for the vehicle's mass.
    TooHeavy { required_str: u32, strength: u32 },
    /// A wall, creature, other vehicle, tow line, or rolling speed blocked the move.
    Blocked,
    /// An animal is harnessed to the vehicle.
    Harnessed,
    /// The mech frame is too weak for the mass of the vehicle.
    MechTooWeak,
    /// No vehicle is currently grabbed.
    NotGrabbing,
    /// The survivor is no longer adjacent to the grabbed part.
    NotAdjacent,
    /// The grabbed part is broken or missing.
    BrokenPart,
    /// Vehicles or the `veh-shove` wave gate are not enabled.
    Disabled,
}

const STRAIN_SALT: u64 = 0x7665_685f_6772_6162;

/// BN `get_vehicle_str_requirement` and `offroad_str_req_cap` (`src/grab.cpp`)
/// at full traction. `wheels` holds the move cost under each working wheel.
pub(in crate::world) fn str_requirement(mass_mg: u64, wheels: &[u16]) -> u32 {
    let mass_kg = mass_mg / 1_000_000;
    let base = (mass_kg / 100).max(1);
    let count = wheels.len() as u64;
    let needed = if count == 0 {
        base.saturating_mul(10)
    } else {
        // BN divides before it multiplies, wheel by wheel.
        let total: u64 = wheels.iter().map(|&c| base / count * u64::from(c)).sum();
        1 + total / if count > 4 || count == 1 { 4 } else { count }
    };
    needed.min(mass_kg / 10).min(u64::from(u32::MAX)) as u32
}

fn adjacent(a: Point, b: Point) -> bool {
    a.x.abs_diff(b.x).max(a.y.abs_diff(b.y)) <= 1
}

pub(in crate::world) fn step_offset(dir: Direction) -> (i8, i8) {
    match dir {
        Direction::North => (0, -1),
        Direction::NorthEast => (1, -1),
        Direction::East => (1, 0),
        Direction::SouthEast => (1, 1),
        Direction::South => (0, 1),
        Direction::SouthWest => (-1, 1),
        Direction::West => (-1, 0),
        Direction::NorthWest => (-1, -1),
    }
}

/// How the held vehicle follows one step.
#[derive(Clone, Copy)]
struct Drag {
    by: (i8, i8),
    /// The vehicle moves before the survivor, not after.
    push: bool,
    /// BN's second try for a zig-zag: into the square that was left.
    other: Option<(i8, i8)>,
}

impl World<'_> {
    pub fn vehicle_shove_enabled(&self) -> bool {
        self.fleet.is_some() && self.in_wave(gates::VEH_SHOVE)
    }

    /// Returns the currently grabbed vehicle and part, if any.
    pub fn vehicle_grab(&self) -> Option<VehicleGrab> {
        self.fleet.as_ref()?.state.grab
    }

    /// Release any currently held vehicle grab.
    pub fn release_vehicle_grab(&mut self) -> Option<VehicleGrab> {
        self.fleet.as_mut()?.state.grab.take()
    }

    /// Let go of a vehicle that the survivor no longer holds: it moved, broke,
    /// was folded, or the survivor left it.
    pub(in crate::world) fn settle_vehicle_grab(&mut self) {
        let lost = self
            .fleet
            .as_ref()
            .is_some_and(|f| f.state.grab.is_some() && self.grabbed_square(&f.state).is_err());
        if lost {
            self.release_vehicle_grab();
        }
    }

    /// The square of the part that the saved grab holds.
    fn grabbed_square(&self, state: &State) -> Result<Point> {
        let grab = state.grab.context("nothing is grabbed")?;
        ensure!(
            state.boarded.is_none() && !self.is_riding() && self.hp > 0,
            "cannot grab a vehicle right now"
        );
        let active = self.active_zone();
        let vehicle = state
            .vehicles
            .iter()
            .find(|v| v.id == grab.vehicle && v.zone == active && v.folded_item.is_none())
            .context("grabbed vehicle is missing")?;
        let part = vehicle
            .parts
            .get(grab.part)
            .context("grabbed vehicle part is invalid")?;
        ensure!(part.hp > 0, "grabbed vehicle part is broken");
        let pos = vehicle
            .position(part.offset)
            .context("grabbed vehicle part is out of bounds")?;
        ensure!(
            adjacent(self.player, pos),
            "grabbed vehicle part is no longer adjacent"
        );
        Ok(pos)
    }

    /// The parts that can be taken hold of, one for each adjacent square.
    pub fn grab_handles(&self, vehicle_id: u32) -> Vec<usize> {
        if !self.vehicle_shove_enabled()
            || self.is_riding()
            || self.boarded_vehicle().is_some()
            || self.grabbed()
        {
            return Vec::new();
        }
        let Some(v) = self
            .vehicle(vehicle_id)
            .filter(|v| v.zone == self.active_zone() && v.folded_item.is_none())
        else {
            return Vec::new();
        };
        let mut seen = Vec::new();
        v.parts
            .iter()
            .enumerate()
            .filter_map(|(i, p)| {
                let at = v.position(p.offset)?;
                let free = p.hp > 0
                    && at != self.player
                    && adjacent(self.player, at)
                    && !seen.contains(&at);
                free.then(|| {
                    seen.push(at);
                    i
                })
            })
            .collect()
    }

    /// Grab an adjacent, intact part on an unfolded vehicle in the active zone.
    pub fn grab_vehicle(&mut self, vehicle_id: u32, part_index: usize) -> Result<()> {
        ensure!(
            self.in_wave(gates::VEH_SHOVE),
            "vehicle grabbing requires the rules of veh-shove"
        );
        ensure!(
            self.hp > 0 && !self.is_riding() && !self.grabbed() && self.boarded_vehicle().is_none(),
            "cannot grab a vehicle right now"
        );
        let active = self.active_zone().to_owned();
        let fleet = self.fleet.as_ref().context("vehicles are disabled")?;
        let vehicle = fleet
            .state
            .vehicles
            .iter()
            .find(|v| v.id == vehicle_id && v.zone == active && v.folded_item.is_none())
            .context("vehicle not found on active zone")?;
        let part = vehicle
            .parts
            .get(part_index)
            .context("invalid part index")?;
        ensure!(part.hp > 0, "cannot grab a broken part");
        let pos = vehicle
            .position(part.offset)
            .context("vehicle part is out of bounds")?;
        ensure!(
            pos != self.player && adjacent(self.player, pos),
            "move adjacent to the vehicle part to grab it"
        );
        let fleet = self.fleet.as_mut().expect("fleet");
        fleet.state.grab = Some(VehicleGrab {
            vehicle: vehicle_id,
            part: part_index,
        });
        Ok(())
    }

    /// `None` for a step that leaves the held vehicle where it is: an attack,
    /// a door, or a walk around it.
    fn drag_plan(&self, dir: Direction) -> Option<Drag> {
        let grab = self.vehicle_grab()?;
        let held = self.grabbed_square(&self.fleet.as_ref()?.state).ok()?;
        if self.knocked_down() || self.webbed() > 0 || self.mutation_powered("SHELL2") {
            return None;
        }
        let dest = self.player.neighbor(dir)?;
        if self.npc_at(dest).is_some()
            || self.zombies.iter().any(|z| z.position == dest)
            || self.map.at(dest).and_then(|c| c.move_cost()).is_none()
            || self.vehicle_at(dest).is_some_and(|v| v.id != grab.vehicle)
        {
            return None;
        }
        let (dx, dy) = step_offset(dir);
        let (gx, gy) = (
            (i32::from(held.x) - i32::from(self.player.x)) as i8,
            (i32::from(held.y) - i32::from(self.player.y)) as i8,
        );
        if (dx, dy) == (gx, gy) {
            return Some(Drag {
                by: (dx, dy),
                push: true,
                other: None,
            });
        }
        if (dx - gx).abs() != 2 && (dy - gy).abs() != 2 {
            return None;
        }
        let zigzag = (dx == gx || dy == gy) && gx != 0 && gy != 0;
        let straight = (-gx, -gy);
        let by = if zigzag {
            (
                if dx == gx { 0 } else { -gx },
                if dy == gy { 0 } else { -gy },
            )
        } else {
            straight
        };
        Some(Drag {
            by,
            push: false,
            other: zigzag.then_some(straight),
        })
    }

    /// Strength that the held vehicle asks for, and whether it has wheels.
    fn drag_effort(&self, id: u32) -> Option<(u32, bool)> {
        let data = &self.fleet.as_ref()?.data;
        let v = self.vehicle(id)?;
        let wheels: Vec<u16> = v
            .working(data)
            .filter(|(_, def)| def.flags.contains("WHEEL"))
            .filter_map(|(part, _)| {
                let at = v.position(part.offset)?;
                self.map.at(at)?.move_cost()
            })
            .collect();
        Some((
            str_requirement(self.shoved_mass(id)?, &wheels),
            !wheels.is_empty(),
        ))
    }

    fn check_grabbed(&self) -> Result<VehicleGrab, ShoveRefusal> {
        if !self.in_wave(gates::VEH_SHOVE)
            || self.hp == 0
            || self.is_riding()
            || self.boarded_vehicle().is_some()
        {
            return Err(ShoveRefusal::Disabled);
        }
        let grab = self.vehicle_grab().ok_or(ShoveRefusal::NotGrabbing)?;
        let fleet = self.fleet.as_ref().ok_or(ShoveRefusal::Disabled)?;
        let vehicle = self
            .vehicle(grab.vehicle)
            .filter(|v| v.zone == self.active_zone() && v.folded_item.is_none())
            .ok_or(ShoveRefusal::NotGrabbing)?;
        let part = vehicle
            .parts
            .get(grab.part)
            .filter(|p| p.hp > 0)
            .ok_or(ShoveRefusal::BrokenPart)?;
        let at = vehicle.position(part.offset).ok_or(ShoveRefusal::Blocked)?;
        if !adjacent(self.player, at) {
            return Err(ShoveRefusal::NotAdjacent);
        }
        if vehicle.has_harnessed_animal(&fleet.data) {
            return Err(ShoveRefusal::Harnessed);
        }
        Ok(grab)
    }

    /// Why the step in `dir` would not drag the held vehicle along. `None`
    /// also for a step that does not move it.
    pub fn drag_refusal(&self, dir: Direction) -> Option<ShoveRefusal> {
        self.drag_plan(dir)?;
        self.clone().shove_grabbed_vehicle(dir).err()
    }

    /// The step of a survivor who holds a vehicle.
    pub(in crate::world) fn grabbed_step(&mut self, dir: Direction) -> Outcome {
        if self.drag_plan(dir).is_none() {
            return self.apply_action(Action::Step(dir), true);
        }
        match self.shove_grabbed_vehicle(dir) {
            Ok(()) => Outcome::Moved,
            Err(why) => {
                self.spend_failed_drag(dir, why);
                Outcome::Blocked
            }
        }
    }

    /// BN `grabbed_veh_move` keeps the hand on the vehicle when a step fails,
    /// but the try still costs: a second's 100 moves when the vehicle is too
    /// heavy, and the whole effort when it runs into something.
    fn spend_failed_drag(&mut self, dir: Direction, why: ShoveRefusal) {
        let Some(drag) = self.drag_plan(dir) else {
            return;
        };
        let Some(grab) = self.vehicle_grab() else {
            return;
        };
        let strength = self.survivor.map_or(0, |s| u32::from(s.strength));
        let effort = match why {
            ShoveRefusal::TooHeavy { .. } => None,
            // Only the vehicle running into something was an effort.
            ShoveRefusal::Blocked => {
                let moves = |by| self.clone().nudge_vehicle(grab.vehicle, by);
                if moves(drag.by) || drag.other.is_some_and(moves) {
                    return;
                }
                let Some((required, _)) = self.drag_effort(grab.vehicle) else {
                    return;
                };
                Some(required)
            }
            _ => return,
        };
        self.clear_action_feedback();
        let load = self.load();
        let speed = self.speed_with_load(load);
        let cost = effort.map_or(100, |required| {
            self.strain(grab.vehicle, required, strength)
        });
        let elapsed = movement::elapsed_at_speed(cost, speed);
        self.advance_action_clock(Outcome::Blocked, cost, elapsed, load, false);
        self.settle_vehicle_grab();
    }

    /// BN `u.moves -= 400 * str_req / str`, the stamina and the strain. Returns
    /// the moves.
    fn strain(&mut self, id: u32, required: u32, strength: u32) -> u32 {
        let effort = strength.max(1);
        let mut cost = 400u32.saturating_mul(required) / effort;
        let mut rolls = Random(STRAIN_SALT ^ self.elapsed_moves ^ u64::from(id) << 40);
        let exertion = rolls.below(6) as u32 + required;
        if exertion >= strength {
            cost = cost.saturating_add(200);
            if exertion > strength + 1 {
                self.add_pain(1);
            }
        }
        if let Some(s) = self.survivor.as_mut() {
            s.stamina = s
                .stamina
                .saturating_sub(200u32.saturating_mul(required) / effort);
        }
        cost
    }

    /// Walk one square in `dir` with the grabbed vehicle in hand: push, pull
    /// or walk around it. On failure nothing changes.
    pub fn shove_grabbed_vehicle(&mut self, dir: Direction) -> Result<(), ShoveRefusal> {
        let grab = self.check_grabbed()?;
        let Some(drag) = self.drag_plan(dir) else {
            return match self.apply_action(Action::Step(dir), true) {
                Outcome::Blocked => Err(ShoveRefusal::Blocked),
                _ => {
                    self.settle_vehicle_grab();
                    Ok(())
                }
            };
        };
        let (required_str, wheeled) = self
            .drag_effort(grab.vehicle)
            .ok_or(ShoveRefusal::NotGrabbing)?;
        let strength = self.survivor.map_or(0, |s| u32::from(s.strength));
        if required_str > strength {
            return Err(ShoveRefusal::TooHeavy {
                required_str,
                strength,
            });
        }
        let dest = self.player.neighbor(dir).ok_or(ShoveRefusal::Blocked)?;
        let mut next = self.clone();
        next.clear_action_feedback();
        let load = next.load();
        let speed = next.speed_with_load(load);
        if drag.push
            && (!next.nudge_vehicle(grab.vehicle, drag.by) || next.vehicle_at(dest).is_some())
        {
            return Err(ShoveRefusal::Blocked);
        }
        let from = next.player;
        let step = if next.in_wave(gates::VEH_ACCESS_DOORS) {
            next.walk_cost(from, dest)
        } else {
            next.map.step_cost(from, dest, next.distance)
        };
        let step = step.ok_or(ShoveRefusal::Blocked)?;
        if next.grabbed() || next.nyctophobia_blocks_move(dest, next.running) {
            return Err(ShoveRefusal::Blocked);
        }
        #[cfg(feature = "lua")]
        if !next.lua_try_move_player(from, dest, false) {
            return Err(ShoveRefusal::Blocked);
        }
        let diagonal = from.x != dest.x && from.y != dest.y;
        let mut cost = next.step_moves(dest, step, diagonal);
        next.yield_square(dest);
        let haul = next.haul_step(dest);
        let (height, gait) = (next.elevation(), next.move_gait());
        next.arrive(dest);
        next.moved_to(height, gait);
        next.slip_on_fields();
        cost = cost
            .saturating_add(next.auto_mop_on_walk(gait))
            .saturating_add(next.trap_delay());
        if !drag.push
            && !next.nudge_vehicle(grab.vehicle, drag.by)
            && !drag
                .other
                .is_some_and(|by| next.nudge_vehicle(grab.vehicle, by))
        {
            return Err(ShoveRefusal::Blocked);
        }
        if next.player == dest {
            let held = next.fleet.as_ref().ok_or(ShoveRefusal::Disabled)?;
            if next.grabbed_square(&held.state).is_err() || next.vehicle_at(dest).is_some() {
                return Err(ShoveRefusal::Blocked);
            }
        }
        cost = cost.saturating_add(next.strain(grab.vehicle, required_str, strength));
        if !wheeled {
            // Scraping along the ground.
            let volume = required_str.saturating_mul(2).min(80) as u8;
            next.noise(dest, volume, next.elapsed_moves);
        }
        next.reset_aim();
        let elapsed = movement::elapsed_at_speed(cost, speed);
        next.advance_action_clock(Outcome::Moved, cost, elapsed, load, false);
        if let Some(old) = haul {
            next.follow_haul(old);
        }
        next.settle_vehicle_grab();
        *self = next;
        Ok(())
    }

    /// Whether a step in `dir` from a mech saddle shoves a vehicle instead.
    pub fn mech_would_push(&self, dir: Direction) -> bool {
        self.vehicle_shove_enabled()
            && self.piloting_mech()
            && self.mount_powered()
            && self.player.neighbor(dir).is_some_and(|at| {
                self.blocking_vehicle(at).is_some() && !self.door_ahead(self.player, at)
            })
    }

    /// Push a vehicle blocking the tile in `dir` while riding a powered mech,
    /// BN `monster::shove_vehicle`. The mech pays, and stays where it is.
    pub fn mech_shove_vehicle(&mut self, dir: Direction) -> Result<(), ShoveRefusal> {
        if !self.in_wave(gates::VEH_SHOVE)
            || self.hp == 0
            || !self.piloting_mech()
            || !self.mount_powered()
        {
            return Err(ShoveRefusal::Disabled);
        }
        let target = self.player.neighbor(dir).ok_or(ShoveRefusal::Blocked)?;
        let vehicle_id = self.blocking_vehicle(target).ok_or(ShoveRefusal::Blocked)?;
        self.mech_push(vehicle_id, step_offset(dir))
    }

    /// Validate persisted `vehicles::State::grab` on snapshot restore.
    pub(super) fn validate_vehicle_grab(&self, state: &State) -> Result<()> {
        if state.grab.is_none() {
            return Ok(());
        }
        ensure!(
            self.in_wave(gates::VEH_SHOVE),
            "vehicle grab requires the rules of veh-shove"
        );
        self.grabbed_square(state)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::vehicles::VehicleCatalog;
    use crate::world::{Survivor, Wave};
    use crate::{Action, Calendar, MapSpec};
    use serde_json::json;
    use std::path::Path;

    fn test_world(wave: Wave, prototype: &str, strength: u8) -> (World<'static>, u32, usize) {
        let data = crate::catalog::checkout::data();
        let vehicles =
            VehicleCatalog::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json"))
                .unwrap();
        let spec: MapSpec = serde_json::from_value(json!({
            "rows": [
                "..........",
                "..........",
                "..........",
                "..........",
                "..........",
                "..........",
                ".........."
            ],
            "fill_ter": "t_dirt"
        }))
        .unwrap();
        let mut w = World::new(spec.build(data).unwrap(), Point { x: 0, y: 0 }).unwrap();
        w.enable_wave(wave).unwrap();
        let mut s = Survivor::new(data);
        s.strength = strength;
        w.set_survivor(s).unwrap();
        w.enable_vehicles(&vehicles, Calendar::default()).unwrap();
        let vid = w
            .spawn_vehicle(prototype, Point { x: 4, y: 3 }, Direction::East, 0)
            .unwrap();
        let (part_idx, stand) = {
            let v = w.vehicle(vid).unwrap();
            v.parts
                .iter()
                .enumerate()
                .filter(|(_, p)| p.hp > 0)
                .find_map(|(i, p)| {
                    let pos = v.position(p.offset)?;
                    let free = Direction::ALL
                        .into_iter()
                        .filter_map(|d| pos.neighbor(d))
                        .find(|&n| w.vehicle_at(n).is_none())?;
                    Some((i, free))
                })
                .expect("reachable exterior part")
        };
        w.player = stand;
        (w, vid, part_idx)
    }

    /// The square of the westmost part of a vehicle, and that part.
    fn west_end(w: &World<'_>, id: u32) -> (usize, Point) {
        let v = w.vehicle(id).unwrap();
        v.parts
            .iter()
            .enumerate()
            .filter_map(|(i, p)| Some((i, v.position(p.offset)?)))
            .min_by_key(|(_, at)| (at.x, at.y))
            .unwrap()
    }

    /// The grab rules of BN: an old game refuses, a restored game keeps the
    /// grab, a step into the part pushes, a step away pulls, a strong monster
    /// in the way or a heavy car changes nothing. Each step is one `apply`.
    #[test]
    fn grab_shove_strength_wall_and_snapshot_round_trip() {
        let (mut old, vid, part_idx) =
            test_world(Wave::of_release("0.209.0").unwrap(), "bicycle", 8);
        assert!(old.grab_vehicle(vid, part_idx).is_err());
        let old_json = serde_json::to_value(old.snapshot().unwrap()).unwrap();
        assert!(!old_json.to_string().contains("\"grab\""));

        let (mut w, vid, _) = test_world(Wave::CURRENT, "bicycle", 8);
        let (part_idx, at) = west_end(&w, vid);
        w.player = at.neighbor(Direction::West).unwrap();
        w.grab_vehicle(vid, part_idx).unwrap();
        let grabbed = Some(VehicleGrab {
            vehicle: vid,
            part: part_idx,
        });
        assert_eq!(w.vehicle_grab(), grabbed);

        // Snapshot round-trip preserves grab state.
        let snap = w.snapshot().unwrap();
        let (mut restored, _, _) = test_world(Wave::CURRENT, "bicycle", 8);
        restored
            .restore_snapshot(&snap, |_| anyhow::bail!("no zones"))
            .unwrap();
        assert_eq!(restored.vehicle_grab(), grabbed);

        // A push moves both one square and costs moves and stamina.
        let origin = w.vehicle(vid).unwrap().origin;
        let (stand, moves) = (w.player, w.elapsed_moves);
        let stamina = w.survivor.unwrap().stamina;
        assert_eq!(w.apply(Action::Step(Direction::East)), Outcome::Moved);
        assert_eq!(w.vehicle(vid).unwrap().origin.x, origin.x + 1);
        assert_eq!(w.player.x, stand.x + 1);
        assert!(w.elapsed_moves > moves);
        assert!(w.survivor.unwrap().stamina < stamina);

        // A pull brings the vehicle into the square that the survivor left.
        let stand = w.player;
        assert_eq!(w.apply(Action::Step(Direction::West)), Outcome::Moved);
        assert_eq!(w.player.x, stand.x - 1);
        assert_eq!(west_end(&w, vid).1, stand);
        assert_eq!(w.vehicle_grab(), grabbed);

        // A step that keeps the part adjacent only walks around it.
        let origin = w.vehicle(vid).unwrap().origin;
        assert_eq!(w.apply(Action::Step(Direction::North)), Outcome::Moved);
        assert_eq!(w.vehicle(vid).unwrap().origin, origin);
        assert_eq!(w.vehicle_grab(), grabbed);

        let pull_snap = w.snapshot().unwrap();
        let (mut pull_restored, _, _) = test_world(Wave::CURRENT, "bicycle", 8);
        pull_restored
            .restore_snapshot(&pull_snap, |_| anyhow::bail!("no zones"))
            .unwrap();
        assert_eq!(pull_restored.vehicle_grab(), grabbed);

        // Tampered 0.209.0 snapshot carrying `grab` is rejected.
        let (mut legacy, _, _) = test_world(Wave::of_release("0.209.0").unwrap(), "bicycle", 8);
        assert!(legacy
            .restore_snapshot(&pull_snap, |_| anyhow::bail!("no zones"))
            .is_err());

        // A creature in the way of the vehicle leaves everything as it was.
        let mut blocked = w.clone();
        let (_, at) = west_end(&blocked, vid);
        blocked.player = at.neighbor(Direction::West).unwrap();
        let east = blocked
            .vehicle(vid)
            .map(|v| v.parts.iter().filter_map(|p| v.position(p.offset)))
            .unwrap()
            .max_by_key(|p| p.x)
            .unwrap()
            .neighbor(Direction::East)
            .unwrap();
        blocked.spawn_monster(east, "mon_zombie").unwrap();
        let before = serde_json::to_value(blocked.snapshot().unwrap()).unwrap();
        assert_eq!(
            blocked.shove_grabbed_vehicle(Direction::East),
            Err(ShoveRefusal::Blocked)
        );
        let after = serde_json::to_value(blocked.snapshot().unwrap()).unwrap();
        assert_eq!(after, before);

        // Strength check: a heavy vehicle refuses with TooHeavy and leaves everything unchanged.
        let (mut heavy, hvid, _) = test_world(Wave::CURRENT, "car", 1);
        let (hpart, at) = west_end(&heavy, hvid);
        heavy.player = at.neighbor(Direction::West).unwrap();
        heavy.grab_vehicle(hvid, hpart).unwrap();
        let before_pos = heavy.vehicle(hvid).unwrap().origin;
        let before_player = heavy.player;
        let err = heavy.shove_grabbed_vehicle(Direction::East).unwrap_err();
        assert!(matches!(err, ShoveRefusal::TooHeavy { .. }));
        assert_eq!(heavy.vehicle(hvid).unwrap().origin, before_pos);
        assert_eq!(heavy.player, before_player);

        // As a step of the game the same tries cost time, as BN's
        // `grabbed_veh_move`, and the hand stays on the vehicle.
        let (held, time) = (heavy.vehicle_grab(), heavy.elapsed_moves);
        assert_eq!(heavy.apply(Action::Step(Direction::East)), Outcome::Blocked);
        assert!(heavy.elapsed_moves > time);
        assert_eq!(heavy.vehicle_grab(), held);
        assert_eq!(heavy.player, before_player);
        let (held, time) = (blocked.vehicle_grab(), blocked.elapsed_moves);
        assert_eq!(
            blocked.apply(Action::Step(Direction::East)),
            Outcome::Blocked
        );
        assert!(blocked.elapsed_moves > time);
        assert_eq!(blocked.vehicle_grab(), held);

        // Release clears grab state.
        assert!(w.release_vehicle_grab().is_some());
        assert_eq!(w.vehicle_grab(), None);
    }

    /// BN's requirement: mass over 100 kg, weighed by the ground under each
    /// wheel (road is 2), ten times as much without wheels, never above a
    /// tenth of the mass in kg.
    #[test]
    fn str_requirement_follows_wheels_ground_and_mass() {
        assert_eq!(str_requirement(10_000_000, &[2, 2]), 1);
        assert_eq!(str_requirement(1_000_000_000, &[2, 2, 2, 2]), 5);
        assert_eq!(str_requirement(1_000_000_000, &[4, 4, 4, 4]), 9);
        assert_eq!(str_requirement(500_000_000, &[]), 50);
        assert_eq!(str_requirement(30_000_000, &[]), 3);
    }
}
