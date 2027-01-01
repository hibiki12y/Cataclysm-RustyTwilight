//! Hand-grabbing and mech-pushing vehicles (`V08:grab`, `V13`).
//!
//! While a vehicle is grabbed every step is BN `game::grabbed_veh_move`: a step
//! into the held part pushes, a step away drags it behind, and a step that
//! keeps the part beside the survivor walks around it. Each move turns the
//! vehicle into its direction with the held part as the pivot. Where that would
//! close it over the survivor, who can stand in any part in BN, it moves
//! without the turn. BN turns by any
//! multiple of 15 degrees, but the eight steps of a hand only ever ask for
//! multiples of 45, which are the headings here. Reuses `World::shoved_mass`
//! and `World::drag_to` from `nudge.rs`.
//! Grab state lives on `vehicles::State::grab` and is omitted from snapshots
//! while `None`.

use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};

use super::{nudge::Misfit, State, World};
use crate::{
    random::Random,
    world::{gates, movement, Monster},
    Action, Definition, Direction, Outcome, Point,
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

fn heading(by: (i8, i8)) -> Direction {
    let mut all = Direction::ALL.into_iter();
    all.find(|&dir| step_offset(dir) == by)
        .expect("one step in a direction")
}

/// How the held vehicle follows one step: its heading and where the held part
/// lies seen from the square that the survivor steps to.
#[derive(Clone, Copy)]
struct Pose {
    facing: Direction,
    held: Direction,
}

#[derive(Clone, Copy)]
struct Drag {
    pose: Pose,
    /// BN's second try for a zig-zag: into the square that was left.
    other: Option<Pose>,
}

/// A refused try. `struck` if the vehicle ran into something, at the square
/// `at` if one was the cause.
struct Refused {
    why: ShoveRefusal,
    struck: bool,
    at: Option<Point>,
}

impl Refused {
    fn struck(at: Option<Point>) -> Self {
        Self {
            why: ShoveRefusal::Blocked,
            struck: true,
            at,
        }
    }
}

impl From<ShoveRefusal> for Refused {
    fn from(why: ShoveRefusal) -> Self {
        Self {
            why,
            struck: false,
            at: None,
        }
    }
}

/// What a held vehicle ran into, as it was before the try took time.
#[derive(Clone, Debug)]
pub enum Obstacle<'a> {
    Vehicle(u32),
    Resident(u32),
    Monster(Box<Monster<'a>>),
    Tile(&'a Definition),
}

/// Why a step did not move the held vehicle.
#[derive(Clone, Debug)]
pub struct FailedDrag<'a> {
    pub why: ShoveRefusal,
    /// The square that it ran into.
    pub at: Option<Point>,
    /// What stood there, if the survivor saw it.
    pub seen: Option<Obstacle<'a>>,
}

impl<'a> World<'a> {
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
        self.features.grip = None;
        let fleet = self.fleet.as_mut().expect("fleet");
        fleet.state.grab = Some(VehicleGrab {
            vehicle: vehicle_id,
            part: part_index,
        });
        Ok(())
    }

    /// `None` for a step that leaves the held vehicle where it is: an attack,
    /// a door, or a walk around it or through it.
    fn drag_plan(&self, dir: Direction) -> Option<Drag> {
        let grab = self.vehicle_grab()?;
        let held = self.grabbed_square(&self.fleet.as_ref()?.state).ok()?;
        if self.knocked_down() || self.webbed() > 0 || self.mutation_powered("SHELL2") {
            return None;
        }
        let dest = self.player.neighbor(dir)?;
        let own = |at| self.vehicle_at(at).filter(|v| v.id == grab.vehicle);
        if own(self.player).is_some()
            || own(dest).is_some() && dest != held && self.foothold(dest).is_none()
        {
            return None;
        }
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
            let pose = Pose {
                facing: dir,
                held: dir,
            };
            return Some(Drag { pose, other: None });
        }
        if (dx - gx).abs() != 2 && (dy - gy).abs() != 2 {
            return None;
        }
        // Behind the survivor, in the square just left.
        let behind = Pose {
            facing: heading((-gx, -gy)),
            held: heading((-dx, -dy)),
        };
        if (dx == gx || dy == gy) && gx != 0 && gy != 0 {
            let across = (if dx == gx { 0 } else { gx }, if dy == gy { 0 } else { gy });
            let pose = Pose {
                facing: heading((-across.0, -across.1)),
                held: heading(across),
            };
            return Some(Drag {
                pose,
                other: Some(behind),
            });
        }
        Some(Drag {
            pose: behind,
            other: None,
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
        let mut needed = str_requirement(self.shoved_mass(id)?, &wheels);
        if self.brake_hold_enabled()
            && v.systems.brake_hold
            && !v.engine_on
            && self.towed_by_vehicle(id).is_none()
        {
            // BN vehicle.cpp:4808-4809 adds brake_hold_drag (-687) while parked.
            needed = needed.saturating_add(7);
        }
        Some((needed, !wheels.is_empty()))
    }

    /// Whether the `VEH_BRAKE_HOLD` parking brake toggle is active.
    pub fn brake_hold_enabled(&self) -> bool {
        self.fleet.is_some() && self.in_wave(crate::world::gates::VEH_BRAKE_HOLD)
    }

    /// Whether parking brake hold is engaged on `id`'s base chassis.
    pub fn vehicle_brake_hold(&self, id: u32) -> bool {
        self.brake_hold_enabled() && self.lowest_deck(id).is_some_and(|v| v.systems.brake_hold)
    }

    /// Toggle parking brake hold on `id`'s base chassis (`#247`).
    pub fn toggle_vehicle_brake_hold(&mut self, id: u32) -> Result<bool> {
        ensure!(self.brake_hold_enabled(), "brake hold disabled");
        let v = self.lowest_deck(id).context("unknown vehicle")?.clone();
        let base_id = v.id;
        let aboard = self.is_aboard(base_id);
        ensure!(
            self.hp > 0
                && (aboard && !self.passenger_only()
                    || v.is_remote()
                    || self.nearby(self.deck_here(&v))),
            "vehicle out of reach"
        );
        let mut next = v;
        next.systems.brake_hold = !next.systems.brake_hold;
        let on = next.systems.brake_hold;
        *self.vehicle_mut(base_id) = next;
        Ok(on)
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

    /// Why the step that was the last action left the held vehicle where it is.
    /// `None` also for a step that does not move it.
    pub fn failed_drag(&self) -> Option<&FailedDrag<'a>> {
        self.failed_drag.as_ref()
    }

    /// `veh_collision::target_name`: a vehicle, then a creature, then the
    /// ground. `None` for anything that is out of sight.
    fn seen_obstacle(&self, at: Point, ignore_vehicle: Option<u32>) -> Option<Obstacle<'a>> {
        if !self.can_see(at) {
            return None;
        }
        if let Some(v) = self.vehicle_at(at).filter(|v| Some(v.id) != ignore_vehicle) {
            return Some(Obstacle::Vehicle(v.id));
        }
        if let Some(npc) = self.npc_at(at) {
            return Some(Obstacle::Resident(npc.id));
        }
        if let Some(monster) = self.zombies.iter().find(|m| m.position == at) {
            let seen = self.can_see_monster(monster);
            return seen.then(|| Obstacle::Monster(Box::new(monster.clone())));
        }
        let cell = self.map.at(at)?;
        Some(Obstacle::Tile(cell.furniture.unwrap_or(cell.terrain)))
    }

    /// The step of a survivor who holds a vehicle.
    pub(in crate::world) fn grabbed_step(&mut self, dir: Direction) -> Outcome {
        let Some(drag) = self.drag_plan(dir) else {
            return match self.vehicle_grab() {
                Some(grab) => self.walk_in_hand(grab, dir),
                None => self.apply_action(Action::Step(dir), true),
            };
        };
        match self.drag_held(dir, drag) {
            Ok(()) => Outcome::Moved,
            Err(refused) => {
                // It can walk off while the try takes time.
                let held = self.vehicle_grab().map(|g| g.vehicle);
                let seen = refused.at.and_then(|at| self.seen_obstacle(at, held));
                self.spend_failed_drag(drag, &refused);
                self.failed_drag = Some(FailedDrag {
                    why: refused.why,
                    at: refused.at,
                    seen,
                });
                Outcome::Blocked
            }
        }
    }

    /// A step that does not move the held vehicle. Who walks off it holds what
    /// is in the square just left, BN `u.grab_point = -dp`.
    fn walk_in_hand(&mut self, grab: VehicleGrab, dir: Direction) -> Outcome {
        let from = self.player;
        let through = self.vehicle_at(from).is_some_and(|v| v.id == grab.vehicle);
        let outcome = self.apply_action(Action::Step(dir), true);
        // The part held before can lie out of reach by now.
        if through && self.player != from {
            if let Some(&part) = self.working_parts(grab.vehicle, from).first() {
                let fleet = self.fleet.as_mut().expect("grabbed");
                fleet.state.grab = Some(VehicleGrab { part, ..grab });
                self.settle_vehicle_grab();
            }
        }
        outcome
    }

    /// Put the held vehicle where it follows a step to `dest`, turned if it can
    /// be and straight if the turn would close it over the survivor. The error
    /// is the square that the last try ran into.
    fn follow_hand(
        &mut self,
        grab: VehicleGrab,
        drag: Drag,
        dest: Point,
    ) -> Result<(), Option<Point>> {
        let facing = self.vehicle(grab.vehicle).ok_or(None)?.facing;
        let mut hit = None;
        let mut straight = Vec::new();
        for pose in [Some(drag.pose), drag.other].into_iter().flatten() {
            let Some(held) = dest.neighbor(pose.held) else {
                continue;
            };
            match self.drag_to(grab.vehicle, grab.part, pose.facing, held, dest) {
                Ok(()) => return Ok(()),
                Err(Misfit::Survivor) => straight.push(held),
                Err(Misfit::Obstacle(at)) => hit = at.or(hit),
            }
        }
        for held in straight {
            match self.drag_to(grab.vehicle, grab.part, facing, held, dest) {
                Ok(()) => return Ok(()),
                Err(Misfit::Survivor) => {}
                Err(Misfit::Obstacle(at)) => hit = at.or(hit),
            }
        }
        Err(hit)
    }

    /// BN turns the vehicle before it looks for obstacles and does not turn it
    /// back. On a vehicle of one square only the picture shows that. A longer
    /// one keeps its squares in BN until it moves or the game is loaded, which
    /// one heading for both cannot express: it stays as it was.
    fn turn_blocked_cart(&mut self, grab: VehicleGrab, drag: Drag) {
        let facing = drag.other.unwrap_or(drag.pose).facing;
        let Some(mut v) = self.vehicle(grab.vehicle).cloned() else {
            return;
        };
        let offset = v.parts[grab.part].offset;
        let Some(held) = v.position(offset) else {
            return;
        };
        if v.parts.iter().all(|p| p.offset == offset)
            && v.turn_about(grab.part, facing, held).is_some()
            && self.map.at(v.origin).is_some()
        {
            *self.vehicle_mut(grab.vehicle) = v;
            self.refresh_vehicle_sight();
        }
    }

    /// BN `combined_movecost`, which ignores the held vehicle.
    fn step_without(&mut self, id: u32, dest: Point) -> Option<u32> {
        let parts = std::mem::take(&mut self.vehicle_mut(id).parts);
        self.refresh_vehicle_sight();
        let cost = if self.in_wave(gates::VEH_ACCESS_DOORS) {
            self.walk_cost(self.player, dest)
        } else {
            self.map.step_cost(self.player, dest, self.distance)
        };
        self.vehicle_mut(id).parts = parts;
        self.refresh_vehicle_sight();
        cost
    }

    /// BN `grabbed_veh_move` keeps the hand on the vehicle when a step fails,
    /// but the try still costs: a second's 100 moves when the vehicle is too
    /// heavy, and the whole effort when it runs into something.
    fn spend_failed_drag(&mut self, drag: Drag, refused: &Refused) {
        let Some(grab) = self.vehicle_grab() else {
            return;
        };
        let strength = self.drag_strength();
        let effort = match refused.why {
            ShoveRefusal::TooHeavy { .. } => None,
            // Only the vehicle running into something was an effort.
            ShoveRefusal::Blocked if refused.struck => {
                let Some((required, _)) = self.drag_effort(grab.vehicle) else {
                    return;
                };
                self.turn_blocked_cart(grab, drag);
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

    /// BN `get_lift_strength_with_helpers`.
    fn drag_strength(&self) -> u32 {
        self.lifting_strength().try_into().unwrap_or(u32::MAX)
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
        if let Some(drag) = self.drag_plan(dir) {
            return self.drag_held(dir, drag).map_err(|refused| refused.why);
        }
        match self.walk_in_hand(grab, dir) {
            Outcome::Blocked => Err(ShoveRefusal::Blocked),
            _ => {
                self.settle_vehicle_grab();
                Ok(())
            }
        }
    }

    /// A planned step with the held vehicle. On failure nothing changes.
    fn drag_held(&mut self, dir: Direction, drag: Drag) -> Result<(), Refused> {
        let grab = self.check_grabbed()?;
        let (required_str, wheeled) = self
            .drag_effort(grab.vehicle)
            .ok_or(ShoveRefusal::NotGrabbing)?;
        let strength = self.drag_strength();
        if required_str > strength {
            return Err(Refused::from(ShoveRefusal::TooHeavy {
                required_str,
                strength,
            }));
        }
        let dest = self.player.neighbor(dir).ok_or(ShoveRefusal::Blocked)?;
        let mut next = self.clone();
        next.clear_action_feedback();
        let load = next.load();
        let speed = next.speed_with_load(load);
        let from = next.player;
        let step = next.step_without(grab.vehicle, dest);
        next.follow_hand(grab, drag, dest)
            .map_err(Refused::struck)?;
        let step = step.ok_or(ShoveRefusal::Blocked)?;
        if next.grabbed() || next.nyctophobia_blocks_move(dest, next.running) {
            return Err(ShoveRefusal::Blocked.into());
        }
        #[cfg(feature = "lua")]
        if !next.lua_try_move_player(from, dest, false) {
            return Err(ShoveRefusal::Blocked.into());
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
        // BN burns the stamina of the walk alone, and half of it on wheels.
        // The vehicle has its own price.
        let burn = if wheeled { cost / 2 } else { cost };
        cost = cost.saturating_add(next.strain(grab.vehicle, required_str, strength));
        if !wheeled {
            // Scraping along the ground.
            let volume = required_str.saturating_mul(2).min(80) as u8;
            next.noise(dest, volume, next.elapsed_moves);
        }
        next.reset_aim();
        let elapsed = movement::elapsed_at_speed(cost, speed);
        next.advance_action_clock(Outcome::Moved, burn, elapsed, load, false);
        next.moves_charged = next.moves_charged.saturating_add(cost - burn);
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
    use crate::world::vehicles::VehicleAction;
    use crate::world::{Survivor, Wave};
    use crate::{Action, Calendar, MapSpec};
    use serde_json::json;

    fn empty_yard(wave: Wave, strength: u8) -> World<'static> {
        let data = crate::catalog::checkout::data();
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
        w.enable_vehicles(data.vehicle_catalog().unwrap(), Calendar::default())
            .unwrap();
        w
    }

    fn test_world(wave: Wave, prototype: &str, strength: u8) -> (World<'static>, u32, usize) {
        let mut w = empty_yard(wave, strength);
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

    /// Move only the held vehicle, as for a step in `dir`.
    fn follow(w: &mut World<'_>, dir: Direction) -> bool {
        let (grab, drag) = (w.vehicle_grab().unwrap(), w.drag_plan(dir).unwrap());
        w.follow_hand(grab, drag, w.player.neighbor(dir).unwrap())
            .is_ok()
    }

    /// The squares of the rear wheel, the saddle and the front wheel.
    fn bike(w: &World<'_>, id: u32) -> [Point; 3] {
        let v = w.vehicle(id).unwrap();
        [-1, 0, 1].map(|x| v.position([x, 0]).unwrap())
    }

    fn at(x: u16, y: u16) -> Point {
        Point { x, y }
    }

    fn ground(w: &mut World<'_>, at: Point, name: &str) {
        let mut cell = w.map.at(at).unwrap();
        cell.terrain = crate::catalog::checkout::data().terrain(name).unwrap();
        w.map.rebuild_tile(at, cell);
    }

    /// The front wheel would hit the wall if the bicycle slid sideways.
    /// Push by the rear into the opening and check every mount, including the stairs.
    #[test]
    fn push_the_rear_of_a_bicycle_through_an_opening() {
        let (mut w, id, _) = test_world(Wave::CURRENT, "bicycle", 8);
        let (part, rear) = west_end(&w, id);
        w.player = rear.neighbor(Direction::North).unwrap();
        ground(&mut w, Point { x: 5, y: 4 }, "t_wall");
        ground(&mut w, Point { x: 3, y: 5 }, "t_stairs_down");
        w.grab_vehicle(id, part).unwrap();
        let held = w.vehicle_grab();
        assert_eq!(w.apply(Action::Step(Direction::South)), Outcome::Moved);
        assert_eq!(w.player, rear);
        assert_eq!(w.vehicle_grab(), held);
        let bike = w.vehicle(id).unwrap();
        assert_eq!(bike.facing, Direction::South);
        for (offset, y) in [([-1, 0], 4), ([0, 0], 5), ([1, 0], 6)] {
            assert_eq!(bike.position(offset), Some(Point { x: 3, y }));
        }
    }

    /// BN looks only at the squares where the bike ends. A wall that the wheels
    /// pass on their way does not stop the push, one under the final wheel does.
    /// Then the try costs its time and all else stays, also in a saved game.
    #[test]
    fn only_the_final_squares_block_a_push() {
        let (mut yard, id, _) = test_world(Wave::CURRENT, "bicycle", 8);
        let (part, rear) = west_end(&yard, id);
        yard.player = rear.neighbor(Direction::North).unwrap();
        yard.grab_vehicle(id, part).unwrap();
        let held = yard.vehicle_grab();
        let mut w = yard.clone();
        ground(&mut w, at(4, 4), "t_wall");
        assert_eq!(w.apply(Action::Step(Direction::South)), Outcome::Moved);
        assert_eq!(bike(&w, id), [at(3, 4), at(3, 5), at(3, 6)]);

        let mut w = yard.clone();
        ground(&mut w, at(3, 6), "t_wall");
        let before = serde_json::to_value(w.snapshot().unwrap()).unwrap();
        assert_eq!(
            w.shove_grabbed_vehicle(Direction::South),
            Err(ShoveRefusal::Blocked)
        );
        assert_eq!(serde_json::to_value(w.snapshot().unwrap()).unwrap(), before);
        assert_eq!(w.apply(Action::Step(Direction::South)), Outcome::Blocked);
        assert_eq!(w.elapsed_moves, 50);
        let failed = w.failed_drag().unwrap();
        assert_eq!(
            (failed.why, failed.at),
            (ShoveRefusal::Blocked, Some(at(3, 6)))
        );
        assert!(matches!(failed.seen, Some(Obstacle::Tile(def)) if def.id == "t_wall"));
        let mut later = w.clone();
        later.apply(Action::Wait);
        assert!(later.failed_drag().is_none());
        assert_eq!(w.player, yard.player);
        assert_eq!(w.vehicle_grab(), held);
        assert_eq!(bike(&w, id), bike(&yard, id));
        assert_eq!(w.vehicle(id).unwrap().facing, Direction::East);
    }

    /// A diagonal push passes a corner, as in BN. A bike saved about the rear
    /// wheel must end on the same squares as a centered one, and the map edge
    /// stops both.
    #[test]
    fn diagonal_push_passes_corners_and_keeps_a_shifted_origin() {
        let (mut w, id, _) = test_world(Wave::CURRENT, "bicycle_dirt", 8);
        let (part, rear) = west_end(&w, id);
        w.player = rear.neighbor(Direction::NorthWest).unwrap();
        w.grab_vehicle(id, part).unwrap();
        let held = w.vehicle_grab();
        ground(&mut w, Point { x: 3, y: 4 }, "t_wall");

        let mut shifted = w.clone();
        let bike = shifted.vehicle_mut(id);
        bike.origin = rear;
        for p in &mut bike.parts {
            p.offset[0] += 1;
        }
        shifted.refresh_vehicle_sight();
        for mut world in [w, shifted] {
            assert_eq!(
                world.apply(Action::Step(Direction::SouthEast)),
                Outcome::Moved
            );
            assert_eq!(world.player, rear);
            assert_eq!(world.vehicle_grab(), held);
            for n in 4..=6 {
                assert_eq!(world.vehicle_at(Point { x: n, y: n }).unwrap().id, id);
            }
            let bike = world.vehicle(id).unwrap();
            assert_eq!(bike.facing, Direction::SouthEast);
            assert_eq!(
                bike.position(bike.parts[part].offset),
                Some(Point { x: 4, y: 4 })
            );
            // The front wheel is now at the map edge.
            assert_eq!(
                world.apply(Action::Step(Direction::SouthEast)),
                Outcome::Blocked
            );
            assert_eq!(world.player, rear);
            assert_eq!(world.vehicle_grab(), held);
        }
    }

    /// An occupant keeps the saddle's mount as it turns. A parked vehicle
    /// on that route blocks the turn and no rider list leaks into the next try.
    #[test]
    fn a_turn_carries_the_saddle_rider_but_not_another_vehicle() {
        let (mut w, id, _) = test_world(Wave::CURRENT, "bicycle", 8);
        let (part, rear) = west_end(&w, id);
        w.player = rear.neighbor(Direction::North).unwrap();
        w.grab_vehicle(id, part).unwrap();
        let mut seated = w.clone();
        seated.vehicle_action(id, VehicleAction::Board).unwrap();
        assert_eq!(seated.vehicle_grab(), None);
        assert!(seated.grab_vehicle(id, part).is_err());

        let mut standing = w.clone();
        let from = standing.player;
        standing.player = Point { x: 0, y: 0 };
        standing
            .spawn_vehicle("bicycle", from, Direction::East, 0)
            .unwrap();
        standing.player = from;
        assert!(follow(&mut standing, Direction::South));
        assert_eq!(standing.player, from);

        let saddle = w.vehicle(id).unwrap().origin;
        assert!(w.mount_has(saddle, "BOARDABLE"));
        w.spawn_monster(Point { x: 0, y: 0 }, "mon_zombie").unwrap();
        w.zombies[0].position = saddle;
        let parked = Point { x: 7, y: 3 };
        w.spawn_vehicle("bicycle", parked, Direction::East, 0)
            .unwrap();
        w.spawn_monster(Point { x: 0, y: 0 }, "mon_breather")
            .unwrap();
        w.zombies[1].position = parked;
        let mut blocked = w.clone();
        let target = Point { x: 3, y: 5 };
        blocked
            .spawn_vehicle("shopping_cart", target, Direction::East, 0)
            .unwrap();
        // Check the nudge before the rider takes a monster turn.
        assert!(!follow(&mut blocked, Direction::South));
        assert_eq!(blocked.zombies[0].position, saddle);
        assert!(!blocked.is_stowaway(blocked.zombies[0].spawn_index));
        assert!(follow(&mut w, Direction::South));
        assert_eq!(w.zombies[0].position, target);
        assert_eq!(w.zombies[1].position, parked);
        assert!(w.mount_has(target, "BOARDABLE"));
        assert!(!w.is_stowaway(w.zombies[0].spawn_index));
    }

    /// Detach a physical cable only on departure and leave it at the old
    /// clip. The basket's item and the hand move with the bike and survive a reload.
    #[test]
    fn a_turn_sheds_the_cable_and_keeps_the_load() {
        let yard = || {
            let mut w = empty_yard(Wave::CURRENT, 8);
            w.enable_vehicle_cables().unwrap();
            w
        };
        let mut w = yard();
        let id = w
            .spawn_vehicle("bicycle", Point { x: 4, y: 3 }, Direction::East, 0)
            .unwrap();
        let other = w
            .spawn_vehicle("bicycle", Point { x: 7, y: 3 }, Direction::East, 0)
            .unwrap();
        let (part, rear) = west_end(&w, id);
        w.player = rear.neighbor(Direction::North).unwrap();
        let data = crate::catalog::checkout::data();
        let mut tied = w.clone();
        let tow = tied
            .give_starting_item(data.item_kind("hd_tow_cable").unwrap())
            .unwrap();
        let line = tied
            .vehicle_cable_options(id)
            .into_iter()
            .find(|c| c.other == other && c.item == tow)
            .unwrap();
        tied.vehicle_cable_action(id, line).unwrap();
        tied.grab_vehicle(id, part).unwrap();
        assert_eq!(tied.apply(Action::Step(Direction::South)), Outcome::Blocked);
        assert_eq!(tied.vehicle(id).unwrap().facing, Direction::East);
        assert_eq!(tied.vehicle_tows()[0].item, tow);

        let knife = w
            .give_starting_item(data.item_kind("pockknife").unwrap())
            .unwrap();
        let spool = w
            .give_starting_item(data.item_kind("jumper_cable_heavy").unwrap())
            .unwrap();
        w.vehicle_action(id, VehicleAction::Store(knife)).unwrap();
        let option = w
            .vehicle_cable_options(id)
            .into_iter()
            .find(|c| c.other == other && c.item == spool)
            .unwrap();
        w.vehicle_cable_action(id, option).unwrap();
        let link = w.vehicle_cables()[0].clone();
        let clip = w.vehicle(id).unwrap().position(link.mount_a).unwrap();
        w.grab_vehicle(id, part).unwrap();
        let mut blocked = w.clone();
        ground(&mut blocked, Point { x: 3, y: 6 }, "t_wall");
        assert_eq!(
            blocked.apply(Action::Step(Direction::South)),
            Outcome::Blocked
        );
        assert_eq!(blocked.vehicle_cables(), &[link]);
        assert!(blocked.instance(spool).is_none());
        assert_eq!(blocked.vehicle(id).unwrap().cargo, [knife]);

        assert_eq!(w.apply(Action::Step(Direction::South)), Outcome::Moved);
        assert!(w.vehicle_cables().is_empty());
        assert_eq!(w.instance(spool).unwrap().position, Some(clip));
        let mut resumed = yard();
        resumed
            .restore_snapshot(&w.snapshot().unwrap(), |_| anyhow::bail!("no zones"))
            .unwrap();
        assert_eq!(resumed.vehicle_grab(), w.vehicle_grab());
        assert_eq!(resumed.vehicle(id).unwrap().cargo, [knife]);
        assert_eq!(resumed.vehicle(id).unwrap().facing, Direction::South);
        assert_eq!(resumed.instance(spool).unwrap().position, Some(clip));
    }

    /// BN turns a cart of one square into each move too, and leaves it turned
    /// when it runs into a wall: a player sees that on the map. The cart stays
    /// on its square and in the hand.
    #[test]
    fn a_cart_faces_the_way_it_is_pushed() {
        let (mut cart, id, part) = test_world(Wave::CURRENT, "shopping_cart", 8);
        cart.player = at(4, 2);
        cart.grab_vehicle(id, part).unwrap();
        let held = cart.vehicle_grab();
        assert_eq!(cart.apply(Action::Step(Direction::South)), Outcome::Moved);
        assert_eq!(cart.vehicle(id).unwrap().origin, at(4, 4));
        assert_eq!(cart.vehicle(id).unwrap().facing, Direction::South);
        cart.player = at(3, 4);
        ground(&mut cart, at(5, 4), "t_wall");
        assert_eq!(cart.apply(Action::Step(Direction::East)), Outcome::Blocked);
        assert_eq!(cart.vehicle(id).unwrap().origin, at(4, 4));
        assert_eq!(cart.vehicle(id).unwrap().facing, Direction::East);
        assert_eq!(cart.vehicle_grab(), held);
    }

    /// A pull turns the front of the bike to the survivor. With the rear wheel
    /// in the hand he then stands in the bike, walks on through it and pulls it
    /// by the front wheel. The game is saved and loaded at every step.
    #[test]
    fn a_pull_by_the_rear_wheel_leads_through_the_bike() {
        let (mut w, id, _) = test_world(Wave::CURRENT, "bicycle", 8);
        w.vehicle_mut(id).origin = at(7, 3);
        w.refresh_vehicle_sight();
        let (rear, square) = west_end(&w, id);
        assert_eq!(square, at(6, 3));
        w.player = at(5, 3);
        w.grab_vehicle(id, rear).unwrap();
        for (x, squares) in [
            (4, [5, 4, 3]), // On the saddle.
            (3, [5, 4, 3]), // On the front wheel.
            (2, [5, 4, 3]), // In front of it.
            (1, [4, 3, 2]), // The bike follows.
        ] {
            assert_eq!(w.apply(Action::Step(Direction::West)), Outcome::Moved);
            assert_eq!(w.player, at(x, 3));
            assert_eq!(bike(&w, id), squares.map(|x| at(x, 3)));
            let grab = w.vehicle_grab().unwrap();
            let v = w.vehicle(id).unwrap();
            assert_eq!(v.facing, Direction::West);
            assert_eq!(v.position(v.parts[grab.part].offset), Some(at(x + 1, 3)));
            let (mut loaded, _, _) = test_world(Wave::CURRENT, "bicycle", 8);
            loaded
                .restore_snapshot(&w.snapshot().unwrap(), |_| anyhow::bail!("no zones"))
                .unwrap();
            assert_eq!(loaded.vehicle_grab(), Some(grab));
            w = loaded;
        }
    }

    /// The hood of a car is no place to stand in and no save has a survivor
    /// there. BN turns a car that is pushed by the bumper over him. Here it moves
    /// one square without the turn, for the time and stamina of BN, also where a
    /// wall or the edge of the map would only be in the way of the turned car.
    /// It stays and names the wall if that is in the way of the straight move.
    #[test]
    fn a_car_does_not_close_over_the_survivor() {
        let (mut w, id, _) = test_world(Wave::CURRENT, "car", 20);
        let front = {
            let v = w.vehicle(id).unwrap();
            let squares = v.parts.iter().filter_map(|p| v.position(p.offset));
            squares.filter(|p| p.y == 3).max_by_key(|p| p.x).unwrap()
        };
        w.player = front.neighbor(Direction::East).unwrap();
        ground(&mut w, at(front.x + 2, 3), "t_wall");
        let part = {
            let v = w.vehicle(id).unwrap();
            let handles = w.grab_handles(id).into_iter();
            let mut on = handles.filter(|&i| v.position(v.parts[i].offset) == Some(front));
            on.next().unwrap()
        };
        w.grab_vehicle(id, part).unwrap();
        let held = w.vehicle_grab();
        let (car, stand) = (w.vehicle(id).unwrap().origin, w.player);
        let west = |p: Point| p.neighbor(Direction::West).unwrap();

        let mut walled = w.clone();
        let rear = west_end(&w, id).1;
        ground(&mut walled, west(rear), "t_wall");
        let drag = walled.drag_plan(Direction::West).unwrap();
        let hit = walled.follow_hand(held.unwrap(), drag, front);
        assert_eq!(hit, Err(Some(west(rear))));
        assert_eq!(
            walled.apply(Action::Step(Direction::West)),
            Outcome::Blocked
        );
        assert_eq!(
            (walled.vehicle(id).unwrap().origin, walled.player),
            (car, stand)
        );

        let step = w.step_moves(front, 100, false);
        let (required, strength) = (w.drag_effort(id).unwrap().0, w.drag_strength());
        assert_eq!(w.apply(Action::Step(Direction::West)), Outcome::Moved);
        let v = w.vehicle(id).unwrap();
        assert_eq!((v.origin, w.player), (west(car), west(stand)));
        assert_eq!((v.facing, w.vehicle_grab()), (Direction::East, held));
        let push = w.moves_charged - step;
        let effort = 400 * required / strength;
        assert!([effort, effort + 200].contains(&push), "{push} {effort}");
    }

    /// The survivor holds the front wheel to the south-east and steps
    /// north-east, a zig-zag. The bike turns to the north and stays below him.
    /// With a wall there the wheel goes into the square that he left and the
    /// bike turns to the north-west. With a wall in both places it stays and the try costs time.
    #[test]
    fn a_blocked_zig_zag_takes_the_square_just_left() {
        let (mut w, id, _) = test_world(Wave::CURRENT, "bicycle", 8);
        let (front, _) = {
            let v = w.vehicle(id).unwrap();
            let mut parts = v.parts.iter().enumerate();
            parts.find(|(_, p)| p.offset == [1, 0]).unwrap()
        };
        // The front wheel is on (5, 3).
        w.player = at(4, 2);
        w.grab_vehicle(id, front).unwrap();
        let held = w.vehicle_grab();
        let mut open = w.clone();
        assert_eq!(
            open.apply(Action::Step(Direction::NorthEast)),
            Outcome::Moved
        );
        assert_eq!(bike(&open, id), [at(5, 4), at(5, 3), at(5, 2)]);
        assert_eq!(open.vehicle(id).unwrap().facing, Direction::North);

        ground(&mut w, at(5, 4), "t_wall");
        let mut left = w.clone();
        assert_eq!(
            left.apply(Action::Step(Direction::NorthEast)),
            Outcome::Moved
        );
        assert_eq!(bike(&left, id), [at(6, 4), at(5, 3), at(4, 2)]);
        assert_eq!(left.vehicle(id).unwrap().facing, Direction::NorthWest);
        assert_eq!(left.vehicle_grab(), held);

        ground(&mut w, at(6, 4), "t_wall");
        let (before, moves) = (bike(&w, id), w.elapsed_moves);
        assert_eq!(
            w.apply(Action::Step(Direction::NorthEast)),
            Outcome::Blocked
        );
        // BN names what the second try ran into.
        assert_eq!(w.failed_drag().unwrap().at, Some(at(6, 4)));
        assert_eq!(bike(&w, id), before);
        assert_eq!(w.vehicle(id).unwrap().facing, Direction::East);
        assert_eq!((w.player, w.vehicle_grab()), (at(4, 2), held));
        assert!(w.elapsed_moves > moves);
    }

    /// BN burns half the stamina of the walk when the vehicle has wheels, and
    /// `200 * str_req / str` for the vehicle, but nothing for the time that the
    /// vehicle adds. Compare a push with both amounts worked out by hand.
    #[test]
    fn a_wheeled_vehicle_halves_the_stamina_of_the_walk() {
        let (mut w, id, _) = test_world(Wave::CURRENT, "bicycle", 8);
        let (part, rear) = west_end(&w, id);
        w.player = rear.neighbor(Direction::West).unwrap();
        w.grab_vehicle(id, part).unwrap();
        w.survivor.as_mut().unwrap().stamina = 4_000;
        let (before, load, rules) = (w.survivor.unwrap(), w.load(), w.survivor_stamina_rules());
        let step = w.step_moves(rear, 100, false);
        let (required, _) = w.drag_effort(id).unwrap();
        assert_eq!(w.apply(Action::Step(Direction::East)), Outcome::Moved);
        let mut spent = before;
        spent.stamina -= 200 * required / 8;
        let burn = spent.loaded_move_burn(step / 2, rules, false, load);
        let turns = (w.elapsed_moves / 100) as u32;
        assert_eq!(
            w.survivor.unwrap().stamina,
            spent.stamina - burn + turns * rules.regen
        );
        assert_eq!(w.moves_charged, step + 400 * required / 8);
    }

    /// Place an immobile breather on each saddle. A straight push must carry
    /// the first breather one square and leave the second on its parked bike.
    #[test]
    fn a_straight_push_carries_only_the_rider_of_the_moving_bicycle() {
        let (mut w, id, _) = test_world(Wave::CURRENT, "bicycle", 8);
        let (part, rear) = west_end(&w, id);
        w.player = rear.neighbor(Direction::West).unwrap();
        let saddle = w.vehicle(id).unwrap().origin;
        let parked = Point { x: 7, y: 1 };
        let other = w
            .spawn_vehicle("bicycle", parked, Direction::East, 0)
            .unwrap();
        for (i, at) in [saddle, parked].into_iter().enumerate() {
            assert!(w.mount_has(at, "BOARDABLE"));
            w.spawn_monster(Point { x: 0, y: 0 }, "mon_breather")
                .unwrap();
            w.zombies[i].position = at;
        }
        w.grab_vehicle(id, part).unwrap();
        assert_eq!(w.apply(Action::Step(Direction::East)), Outcome::Moved);
        let to = saddle.neighbor(Direction::East).unwrap();
        assert_eq!(w.vehicle(id).unwrap().origin, to);
        assert_eq!(w.zombies[0].position, to);
        assert_eq!(w.vehicle(other).unwrap().origin, parked);
        assert_eq!(w.zombies[1].position, parked);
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

        let mut blocked = w.clone();

        // A step that keeps the part adjacent only walks around it.
        let origin = w.vehicle(vid).unwrap().origin;
        let beside = w.player.neighbor(Direction::North).unwrap();
        assert_eq!(w.apply(Action::Step(Direction::North)), Outcome::Moved);
        assert_eq!(w.vehicle(vid).unwrap().origin, origin);
        assert_eq!(w.vehicle_grab(), grabbed);

        // A pull brings the held part into the square that the survivor left.
        // The bike reaches from there past him, turned to the north-west.
        assert_eq!(w.apply(Action::Step(Direction::NorthWest)), Outcome::Moved);
        assert_eq!(bike(&w, vid)[0], beside);
        assert_eq!(w.vehicle(vid).unwrap().facing, Direction::NorthWest);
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

    /// What: a boat-only craft resting on dry land can be grabbed and dragged
    /// over passable unoccupied tiles under `VEH_BOAT_DRY_DRAG`, while a wall
    /// still blocks it and `seen_obstacle` never reports self-collision even
    /// on pre-gate waves (`#501`).
    /// Why: rental rafts sit on dry land beside rivers, and `drag_to` called
    /// `open_square` -> `Ground::Barred` while `seen_obstacle` returned the
    /// grabbed craft itself.
    /// How: grab a `kayak` on dry floor, push east on `Wave::CURRENT` (open
    /// tile then wall) and on `VEH_BOAT_DRY_DRAG - 1`, checking movement and
    /// `failed_drag().seen`.
    #[test]
    fn boat_only_dry_drag_moves_and_never_reports_self_collision() {
        let (mut w, id, _) = test_world(Wave::CURRENT, "kayak", 20);
        assert!(w
            .vehicle(id)
            .unwrap()
            .is_boat_only(&w.fleet.as_ref().unwrap().data));
        let (part, west) = west_end(&w, id);
        w.player = west.neighbor(Direction::West).unwrap();
        w.grab_vehicle(id, part).unwrap();
        let before = w.vehicle(id).unwrap().origin;
        assert_eq!(w.apply(Action::Step(Direction::East)), Outcome::Moved);
        assert_eq!(w.vehicle(id).unwrap().origin.x, before.x + 1);

        let wall_at = w
            .vehicle(id)
            .unwrap()
            .parts
            .iter()
            .filter_map(|p| w.vehicle(id).unwrap().position(p.offset))
            .max_by_key(|p| p.x)
            .unwrap()
            .neighbor(Direction::East)
            .unwrap();
        ground(&mut w, wall_at, "t_wall");
        assert_eq!(w.apply(Action::Step(Direction::East)), Outcome::Blocked);
        assert!(!matches!(
            w.failed_drag().and_then(|f| f.seen.as_ref()),
            Some(Obstacle::Vehicle(hit)) if *hit == id
        ));

        let pre = Wave::try_from(gates::VEH_BOAT_DRY_DRAG - 1).unwrap();
        let (mut old, oid, _) = test_world(pre, "kayak", 20);
        let (opart, owest) = west_end(&old, oid);
        old.player = owest.neighbor(Direction::West).unwrap();
        old.grab_vehicle(oid, opart).unwrap();
        assert_eq!(old.apply(Action::Step(Direction::East)), Outcome::Blocked);
        assert!(!matches!(
            old.failed_drag().and_then(|f| f.seen.as_ref()),
            Some(Obstacle::Vehicle(hit)) if *hit == oid
        ));
    }

    /// What: toggling `brake_hold` raises parked `drag_effort` by 7 strength,
    /// clears when toggled off, survives snapshot reload, and rejects saves on
    /// pre-gate `0.266.0`. Why: `#247` / BN `brake_hold` (`vehicle.cpp:4808`).
    /// How: spawn a parked `bicycle`, compare `drag_effort` before/after
    /// `toggle_vehicle_brake_hold`, round-trip snapshot, and check pre-gate.
    #[test]
    fn brake_hold_raises_parked_drag_persists_and_respects_wave() {
        let (mut w, id, _) = test_world(Wave::CURRENT, "bicycle", 12);
        let before = w.drag_effort(id).unwrap().0;
        assert!(!w.vehicle_brake_hold(id));
        assert!(w.toggle_vehicle_brake_hold(id).unwrap());
        assert!(w.vehicle_brake_hold(id));
        assert_eq!(w.drag_effort(id).unwrap().0, before + 7);
        let snap = w.snapshot().unwrap();
        let (mut restored, _, _) = test_world(Wave::CURRENT, "bicycle", 12);
        restored
            .restore_snapshot(&snap, |_| unreachable!())
            .unwrap();
        assert!(restored.vehicle_brake_hold(id));
        assert_eq!(restored.drag_effort(id).unwrap().0, before + 7);
        assert!(!w.toggle_vehicle_brake_hold(id).unwrap());
        assert_eq!(w.drag_effort(id).unwrap().0, before);

        let pre = Wave::try_from(gates::VEH_BRAKE_HOLD - 1).unwrap();
        let (mut old, oid, _) = test_world(pre, "bicycle", 12);
        assert!(!old.brake_hold_enabled());
        assert!(old.toggle_vehicle_brake_hold(oid).is_err());
        let mut bad = serde_json::to_value(old.snapshot().unwrap()).unwrap();
        bad["vehicles"]["vehicles"][0]["systems"]["brake_hold"] = serde_json::json!(true);
        let bad_snap = serde_json::from_value(bad).unwrap();
        let err = old
            .restore_snapshot(&bad_snap, |_| unreachable!())
            .unwrap_err();
        assert!(
            err.to_string().contains("brake_hold")
                || err.root_cause().to_string().contains("brake_hold"),
            "{err:#}"
        );
    }
}
