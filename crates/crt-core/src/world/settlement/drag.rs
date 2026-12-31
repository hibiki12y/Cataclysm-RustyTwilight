//! Furniture in hand: BN `grab` and `game::grabbed_furn_move`.
//!
//! While a piece is held, a step into it pushes it ahead, a step away from it
//! pulls it along, and any other step moves the piece and leaves the survivor
//! where they are. The contents of a container go with it, and so do a small
//! fire, a running cooker and the lamp of the piece. A piece that leaves the
//! hand of the survivor is let go of. Over a border of an area and on a ramp
//! the piece goes along, see `reach`.

use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};

use super::{gates, has_flag, smash::Spot, World};
use crate::{
    random::Random,
    world::{
        features::subsystem::Subsystem, movement, vehicles::step_offset, FurnitureMove,
        FurnitureNews, WorldNews,
    },
    Action, Cell, Definition, Direction, Outcome, Point,
};

mod reach;

const EFFORT_SALT: u64 = 0x6675_726e_5f67_7261;
/// `furniture_contents_strength_req`: one point of strength for each 4 kg.
const CONTENTS_MG: u64 = 4_000_000;
/// The moves of a try that ends at an obstacle.
const COLLISION_MOVES: u32 = 50;

/// The piece that the survivor holds.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::world) struct Grip {
    zone: String,
    at: Point,
    /// Its id, for the message about a piece that is gone.
    furniture: String,
}

impl Subsystem for Grip {
    fn wave() -> u16 {
        gates::FURNITURE_GRAB
    }

    fn pass(world: &mut World<'_>, _: u64) {
        world.settle_furniture_grip();
    }

    /// The piece can be gone or out of reach already: a change that takes no
    /// time is only noticed with the next action.
    fn validate(&self, world: &World<'_>, _: &World<'_>) -> Result<()> {
        let map = world
            .zone_map(&self.zone)
            .context("a grip on an unknown floor")?;
        ensure!(map.at(self.at).is_some(), "a grip outside the map");
        ensure!(
            map.catalog()
                .furniture(&self.furniture)
                .is_some_and(movable),
            "a grip on something that cannot move"
        );
        Ok(())
    }
}

/// `furn_t::is_movable`.
fn movable(def: &Definition) -> bool {
    def.site.required_strength.is_some()
}

/// Whether the piece takes its contents along.
fn keeps_contents(def: &Definition) -> bool {
    ["CONTAINER", "FIRE_CONTAINER", "SEALED"]
        .into_iter()
        .any(|flag| def.flags.contains(flag))
}

/// What a step does with the held piece.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Motion {
    Push,
    Pull,
    /// The survivor stays and moves it from one side to another.
    Shift,
}

/// What an ordinary step of a survivor with furniture still has to do before
/// its time passes. It lives only while that step is resolved.
#[derive(Clone, Debug)]
pub(in crate::world) struct Drag {
    effort: u32,
    /// A pulled piece takes the square that the survivor leaves.
    pull: Option<(Spot, Spot)>,
}

/// One try to move the piece.
struct Try<'a> {
    def: &'a Definition,
    from: Spot,
    to: Option<Spot>,
    motion: Motion,
}

/// Something beside the survivor that the hand can take.
#[derive(Clone, Copy, Debug)]
pub struct FurnitureHandle<'a> {
    pub side: Direction,
    /// Its square, on the next area if the piece stands over the border.
    pub at: Point,
    pub furniture: &'a Definition,
    /// `furn_t::is_movable`. The rest is fixed to the ground.
    pub movable: bool,
}

impl<'a> World<'a> {
    pub fn furniture_grab_enabled(&self) -> bool {
        self.in_wave(gates::FURNITURE_GRAB) && self.settlement_enabled()
    }

    /// The square and the kind of the held piece in this area.
    pub fn furniture_grab(&self) -> Option<(Point, &'a Definition)> {
        let (spot, def) = self.held_piece()?;
        self.is_here(&spot).then_some((spot.at, def))
    }

    /// The held piece, also over a border or on the other floor of a ramp.
    fn held_piece(&self) -> Option<(Spot, &'a Definition)> {
        let grip = self.features.grip.as_deref()?;
        if self.boarded_vehicle().is_some() || self.hp == 0 {
            return None;
        }
        let spot = Spot {
            zone: grip.zone.clone(),
            at: grip.at,
        };
        self.side_in_reach(&spot)?;
        let def = self.tile(&spot)?.furniture?;
        movable(def).then_some((spot, def))
    }

    /// The furniture around the survivor, without the pieces that a creature
    /// in sight or a vehicle hides from the hand.
    pub fn furniture_handles(&self) -> Vec<FurnitureHandle<'a>> {
        self.handles_with_places()
            .into_iter()
            .map(|(_, handle)| handle)
            .collect()
    }

    fn handles_with_places(&self) -> Vec<(Spot, FurnitureHandle<'a>)> {
        if !self.furniture_grab_enabled() || self.hp == 0 || self.boarded_vehicle().is_some() {
            return Vec::new();
        }
        let here = self.here();
        Direction::ALL
            .into_iter()
            .filter_map(|side| {
                let spot = self.next_square(&here, side)?;
                let furniture = self.tile(&spot)?.furniture?;
                let creature = if self.is_here(&spot) {
                    self.zombies
                        .iter()
                        .any(|m| m.position == spot.at && self.can_see_monster(m))
                } else {
                    self.occupied(&spot)
                };
                let taken = creature
                    || self.vehicle_in_zone(&spot.zone, spot.at).is_some()
                    || self.npc_in_zone(&spot.zone, spot.at).is_some();
                let handle = FurnitureHandle {
                    side,
                    at: spot.at,
                    furniture,
                    movable: movable(furniture),
                };
                (!taken).then_some((spot, handle))
            })
            .collect()
    }

    /// Take hold of the piece at `at`. It costs no time, as in BN.
    pub fn grab_furniture(&mut self, at: Point) -> Result<FurnitureNews> {
        let side = Direction::ALL
            .into_iter()
            .find(|&dir| self.player.neighbor(dir) == Some(at))
            .context("nothing to grab there")?;
        self.grab_furniture_beside(side)
    }

    /// The same for the piece on this side, which can stand over a border.
    pub fn grab_furniture_beside(&mut self, side: Direction) -> Result<FurnitureNews> {
        let (spot, handle) = self
            .handles_with_places()
            .into_iter()
            .find(|(_, handle)| handle.side == side)
            .context("nothing to grab there")?;
        ensure!(handle.movable, "that furniture cannot be moved");
        self.release_vehicle_grab();
        self.hold_furniture(&spot, handle.furniture);
        let required = u64::from(handle.furniture.site.required_strength.unwrap_or(0));
        let how = if self.own_drag_strength() < required {
            FurnitureMove::GrabbedHeavy
        } else {
            FurnitureMove::Grabbed
        };
        Ok(FurnitureNews::new(handle.furniture, how))
    }

    /// Open the hand. The answer names the piece.
    pub fn release_furniture(&mut self) -> Option<FurnitureNews> {
        let (_, def) = self.held_piece()?;
        self.features.grip = None;
        Some(FurnitureNews::new(def, FurnitureMove::Released))
    }

    fn hold_furniture(&mut self, spot: &Spot, def: &Definition) {
        self.features.grip = Some(Box::new(Grip {
            zone: spot.zone.clone(),
            at: spot.at,
            furniture: def.id.clone(),
        }));
    }

    /// Continue the grip of a BN save, if the piece is still there.
    pub(in crate::world) fn import_furniture_grab(&mut self, at: Point) {
        let spot = self.on_this_floor(at);
        let handles = self.handles_with_places();
        if let Some((_, handle)) = handles.iter().find(|(s, h)| *s == spot && h.movable) {
            self.hold_furniture(&spot, handle.furniture);
        }
    }

    /// Mounting, dismounting and a fall open the hand.
    pub(in crate::world) fn drop_furniture_grip(&mut self) {
        if self.features.grip.take().is_some() {
            self.tell_news(WorldNews::HandsOff);
        }
    }

    /// Notice that the held piece changed, went away or is out of reach.
    pub(in crate::world) fn settle_furniture_grip(&mut self) {
        // Combat across a border works on the other map for a moment.
        if self.zones.edge.is_some() || self.hp == 0 {
            return;
        }
        let Some(grip) = self.features.grip.as_deref() else {
            return;
        };
        if let Some((spot, def)) = self.held_piece() {
            // An opened door of the piece is the same piece to the hand.
            if def.id != grip.furniture {
                self.hold_furniture(&spot, def);
            }
            return;
        }
        let left = grip.zone != self.active_zone() || self.boarded_vehicle().is_some();
        self.features.grip = None;
        self.tell_news(if left {
            WorldNews::HandsOff
        } else {
            WorldNews::HeldGone
        });
    }

    /// The survivor came to another area. A piece that they lead follows with
    /// the end of the step. The stairs and a step past the piece open the hand.
    pub(in crate::world) fn grip_after_transition(&mut self, climbed: bool) {
        let leads = self.drag.is_some();
        if self.drags_far() && (leads || climbed) {
            if !leads {
                self.drop_furniture_grip();
            }
            return;
        }
        self.settle_furniture_grip();
    }

    /// `release_avatar_grabbed_furniture_if_destroyed`: somebody smashed `at`
    /// and left `now` there.
    pub(in crate::world) fn held_furniture_smashed(
        &mut self,
        zone: &str,
        at: Point,
        now: Option<&Definition>,
    ) {
        if now.is_some_and(movable) {
            return;
        }
        let held = self.features.grip.as_deref();
        let Some(grip) = held.filter(|grip| grip.zone == zone && grip.at == at) else {
            return;
        };
        let furniture = grip.furniture.clone();
        self.features.grip = None;
        self.tell_news(WorldNews::Furniture(FurnitureNews {
            furniture,
            how: FurnitureMove::Destroyed,
        }));
    }

    /// `furniture_drag_strength`: that of the mech, or the own one without
    /// any helpers.
    fn own_drag_strength(&self) -> u64 {
        self.ridden_mech_strength().map_or_else(
            || self.spell_survivor().map_or(8, |s| u64::from(s.strength)),
            u64::from,
        )
    }

    /// The motion of the held piece in a step to `dir`, and where it goes.
    /// `None` if the step does something else first: a blow, a swim, a door.
    fn furniture_try(&self, dir: Direction) -> Option<Try<'a>> {
        let (from, def) = self.held_piece()?;
        if self.knocked_down()
            || self.webbed() > 0
            || self.mount_webbed() > 0
            || self.mutation_powered("SHELL2")
            || self.scenario_melee_target(dir)
            || self.fixed_friend(dir).is_some()
        {
            return None;
        }
        let held = self.side_in_reach(&from)?;
        let ahead = step_offset(held);
        let motion = if dir == held {
            Motion::Push
        } else if step_offset(dir) == (-ahead.0, -ahead.1) {
            Motion::Pull
        } else {
            Motion::Shift
        };
        // A step past the edge of the map leads to the next area, or the
        // step only shifts the piece.
        let dest = self
            .player
            .neighbor(dir)
            .filter(|&p| self.map.at(p).is_some());
        if let Some(dest) = dest {
            let foe = self
                .zombies
                .iter()
                .any(|m| m.position == dest && !self.befriended(m));
            let person = motion != Motion::Shift && self.npc_at(dest).is_some();
            let car = self.vehicle_at(dest).is_some();
            if foe
                || person
                || self.deep(dest) && !car
                || self.door_ahead(self.player, dest)
                || !self.mount_will_move(dest)
                || self.nyctophobia_blocks_move(dest, self.running)
            {
                return None;
            }
            // The step leaves the floor and the hand opens.
            if self.drags_far() && motion == Motion::Shift && self.ramp_exit(dest).is_some() {
                return None;
            }
        }
        let to = match motion {
            Motion::Pull => {
                match dest {
                    // A wall or a door is no way back.
                    Some(dest) => {
                        self.walk_cost(self.player, dest)?;
                        if !self.drags_far() && self.ramp_exit(dest).is_some() {
                            return None;
                        }
                    }
                    None => {
                        let way = self.next_square(&self.here(), dir)?;
                        let deep = |cell: Cell<'_>| has_flag(cell, "DEEP_WATER");
                        if self.occupied(&way) || self.tile(&way).map_or(true, deep) {
                            return None;
                        }
                    }
                }
                self.furniture_beside(&from, dir)
            }
            Motion::Push | Motion::Shift => self.furniture_beside(&from, dir),
        };
        Some(Try {
            def,
            from,
            to,
            motion,
        })
    }

    /// Whether a step to `dir` only moves the held piece. Such a step never
    /// leaves the map.
    pub fn shifts_furniture(&self, dir: Direction) -> bool {
        self.furniture_try(dir)
            .is_some_and(|held| held.motion == Motion::Shift)
    }

    /// Where a step to `dir` would put the held piece.
    pub fn furniture_destination(&self, dir: Direction) -> Option<(Point, &'a Definition)> {
        let held = self.furniture_try(dir)?;
        let to = held.to.filter(|to| self.is_here(to))?;
        Some((to.at, held.def))
    }

    /// Whether the piece has room at `to`, `canmove` of BN.
    fn furniture_fits(&self, held: &Try<'_>, dir: Direction, to: &Spot) -> bool {
        let Some((map, cell)) = self
            .zone_map(&to.zone)
            .and_then(|map| Some((map, map.resident(to.at)?)))
        else {
            return false;
        };
        let behind = || {
            let way = self.next_square(&self.here(), dir);
            way.is_some_and(|way| self.occupied(&way))
        };
        let slope =
            to.zone != held.from.zone && self.furniture_rise(held, to) != 0 || self.on_slope(to);
        cell.move_cost().is_some()
            && cell.furniture.is_none()
            && (has_flag(cell, "FLAT") || slope)
            && map.supported(cell)
            && (self.drags_far() || self.ramp_exit(to.at).is_none())
            && self.vehicle_in_zone(&to.zone, to.at).is_none()
            && !self.trap_lies(&to.zone, map, to.at)
            && !self.occupied(to)
            && !(held.motion == Motion::Pull && behind())
    }

    /// The floors that the piece goes up, below zero if it goes down.
    fn furniture_rise(&self, held: &Try<'_>, to: &Spot) -> i32 {
        let height = |spot| self.offset_of(spot).map_or(0, |[.., z]| z);
        height(to) - height(&held.from)
    }

    /// Loose liquid, which makes way for the piece.
    fn runs_off(&self, item: crate::Item) -> bool {
        self.item_definition(item).is_some_and(|def| def.liquid)
    }

    /// `u.mod_moves`, the strain and the rolls of `grabbed_furn_move`. The
    /// moves of the effort, or in the error those of a try that failed.
    fn strain_at_furniture(&mut self, held: &Try<'_>, dir: Direction) -> Result<(Spot, u32), u32> {
        let say = |world: &mut Self, how| {
            world.tell_news(WorldNews::Furniture(FurnitureNews::new(held.def, how)));
        };
        let fits = |to: &Spot| self.furniture_fits(held, dir, to);
        let Some(to) = held.to.clone().filter(fits) else {
            say(self, FurnitureMove::Collided);
            return Err(COLLISION_MOVES);
        };
        let weigh = |world: &mut Self, at| -> u64 {
            let things = world.ground_instances_at(at);
            things.map(|it| world.dimensions(it).0).sum()
        };
        let contents = self.at_spot(&held.from, weigh).unwrap_or(0);
        let own = u64::from(held.def.site.required_strength.unwrap_or(0));
        // `furniture_move_effort_for`: a slope is steeper up than down.
        let climb = self.furniture_rise(held, &to);
        let level = own + contents / CONTENTS_MG;
        let required = if climb > 0 {
            (level * 3).div_ceil(2)
        } else {
            level
        };
        let strength = self.own_drag_strength();
        let mut rolls = Random(
            EFFORT_SALT ^ self.elapsed_moves ^ u64::from(to.at.x) << 48 ^ u64::from(to.at.y) << 32,
        );
        let mut one_in = |n| rolls.below(n) == 0;
        let heavy = required > strength;
        if heavy && one_in(20_u64.saturating_sub(required + strength).max(2)) {
            say(self, FurnitureMove::Strained);
            self.add_pain(1);
            return Err(100);
        }
        let stuff = |world: &mut Self, at| {
            let things = world.items_at(at);
            things.iter().any(|&(item, _)| !world.runs_off(item))
        };
        if self.at_spot(&to, stuff).unwrap_or(false) && !keeps_contents(held.def) {
            say(self, FurnitureMove::StuffInTheWay);
            return Err(COLLISION_MOVES);
        }
        let small = |n: u64| u32::try_from(n).unwrap_or(u32::MAX);
        let mut moves = small(required * if climb == 0 { 10 } else { 20 });
        let burn = u64::from(self.map.catalog().stamina_rules().walk_burn);
        let stamina = (burn * 7 * required).div_ceil(8) * required.max(1);
        let mut stamina = stamina.div_ceil(required.max(1).max(strength));
        if climb != 0 {
            stamina = (stamina * 3).div_ceil(2);
        }
        self.spend_stamina(small(stamina));
        if heavy {
            let penalty = small(required * required + 100);
            // As in BN, enough strength counts only up to this penalty. A piece
            // that needs 31 or more yields to anybody, for its long time.
            if penalty <= 1000 {
                if strength + 3 < required {
                    say(self, FurnitureMove::TooHeavy);
                    return Err(moves + 100);
                }
                moves += (penalty * 10).max(3000);
                say(self, FurnitureMove::Heavy);
                if one_in(3) {
                    say(self, FurnitureMove::Failed);
                    return Err(moves);
                }
            }
            moves = moves.saturating_add(penalty);
            if penalty > 500 {
                say(self, FurnitureMove::Slow);
            } else if penalty > 200 && one_in(3) {
                say(self, FurnitureMove::RatherSlow);
            }
        }
        let volume = (40 + own * 2).min(80) as u8;
        // The ears of another area hear only what happens there.
        let source = match self.is_here(&to) {
            true => to.at,
            false => self.player,
        };
        self.noise(source, volume, self.elapsed_moves);
        Ok((to, moves))
    }

    /// Whether an ally stands where the survivor would go with the held piece.
    /// BN `avatar_action::swap` asks for free hands.
    pub fn hands_full_for_ally(&self, dir: Direction) -> bool {
        self.held_piece().is_some()
            && !self.shifts_furniture(dir)
            && self
                .player
                .neighbor(dir)
                .and_then(|at| self.npc_at(at))
                .is_some_and(|npc| !npc.hostile)
    }

    /// The step of a survivor who holds furniture.
    pub(in crate::world) fn furniture_step(&mut self, dir: Direction) -> Outcome {
        let Some(held) = self.furniture_try(dir) else {
            let free = !self.knocked_down() && self.webbed() == 0;
            if free && self.hands_full_for_ally(dir) {
                self.clear_action_feedback();
                return Outcome::Blocked;
            }
            return self.apply_action(Action::Step(dir), true);
        };
        // `move_effects` comes before any other part of the step.
        if self.grabbed() && (self.scenario_origin().is_none() || !self.try_escape_grab()) {
            return self.apply_action(Action::Step(dir), true);
        }
        let mut next = self.clone();
        next.clear_action_feedback();
        #[cfg(feature = "lua")]
        if held.motion == Motion::Shift {
            let from = next.player;
            let dest = from.neighbor(dir).unwrap_or(from);
            if !next.lua_try_move_player(from, dest, false) {
                return Outcome::Blocked;
            }
        }
        let (to, effort) = match next.strain_at_furniture(&held, dir) {
            Ok(done) => done,
            Err(moves) => {
                next.spend_drag(moves);
                *self = next;
                return Outcome::Blocked;
            }
        };
        let outcome = match held.motion {
            Motion::Shift => next.shift_held(&held, &to, effort),
            Motion::Push => {
                next.carry_furniture(&held, &to);
                next.rebuild_senses();
                next.walk_with_furniture(&held, &to, dir, effort)
            }
            Motion::Pull => {
                next.drag = Some(Drag {
                    effort,
                    pull: Some((held.from.clone(), to)),
                });
                next.step_in_hand(dir)
            }
        };
        // Something else refused the step before it took any time.
        if outcome == Outcome::Blocked && next.elapsed_moves == self.elapsed_moves {
            return Outcome::Blocked;
        }
        *self = next;
        outcome
    }

    /// A step that would put the piece on a passage: it only bumps.
    pub fn bump_furniture(&mut self, dir: Direction) -> Outcome {
        let Some(held) = self.furniture_try(dir) else {
            return Outcome::Blocked;
        };
        self.clear_action_feedback();
        self.tell_news(WorldNews::Furniture(FurnitureNews::new(
            held.def,
            FurnitureMove::Collided,
        )));
        self.spend_drag(COLLISION_MOVES);
        Outcome::Blocked
    }

    fn shift_held(&mut self, held: &Try<'_>, to: &Spot, effort: u32) -> Outcome {
        self.carry_furniture(held, to);
        self.refresh_senses();
        self.tell_news(WorldNews::Furniture(FurnitureNews::new(
            held.def,
            FurnitureMove::Shifted,
        )));
        if self.side_in_reach(to).is_none() {
            self.features.grip = None;
            self.tell_news(WorldNews::Furniture(FurnitureNews::new(
                held.def,
                FurnitureMove::LetGo,
            )));
        }
        self.reset_aim();
        self.spend_drag(effort);
        Outcome::Waited
    }

    /// Follow a pushed piece onto the square that it left.
    fn walk_with_furniture(
        &mut self,
        held: &Try<'_>,
        to: &Spot,
        dir: Direction,
        effort: u32,
    ) -> Outcome {
        let open = self
            .tile(&held.from)
            .is_some_and(|cell| cell.move_cost().is_some());
        if !open {
            self.features.grip = None;
            let past = self.tile(to).map(|cell| cell.terrain.id.clone());
            self.tell_news(WorldNews::Furniture(FurnitureNews::new(
                held.def,
                FurnitureMove::SlidPast(past.unwrap_or_default()),
            )));
            self.refresh_senses();
            self.spend_drag(effort);
            return Outcome::Waited;
        }
        self.drag = Some(Drag { effort, pull: None });
        self.step_in_hand(dir)
    }

    fn step_in_hand(&mut self, dir: Direction) -> Outcome {
        let inside = self.player.neighbor(dir);
        let outcome = if inside.is_some_and(|p| self.map.at(p).is_some()) {
            self.apply_action(Action::Step(dir), true)
        } else {
            let crossed = if self.is_riding() {
                self.ride_native_horizontal(dir)
            } else {
                self.travel_native_horizontal(dir)
            };
            crossed.map_or(Outcome::Blocked, |()| Outcome::Moved)
        };
        self.drag = None;
        outcome
    }

    /// The part of a drag that comes with the survivor's own step, after they
    /// stand on the new square. Returns the moves of the effort.
    pub(in crate::world) fn finish_drag(&mut self) -> u32 {
        let Some(drag) = self.drag.take() else {
            return 0;
        };
        if let Some((from, to)) = drag.pull {
            let def = self.tile(&from).and_then(|cell| cell.furniture);
            if let Some(def) = def {
                let held = Try {
                    def,
                    from,
                    to: None,
                    motion: Motion::Pull,
                };
                self.carry_furniture(&held, &to);
                self.refresh_senses();
            }
        }
        drag.effort
    }

    /// Time that goes into the piece and not into a step.
    fn spend_drag(&mut self, moves: u32) {
        let load = self.load();
        let elapsed = movement::elapsed_at_speed(moves, self.speed_with_load(load));
        self.advance_clock(Outcome::Blocked, moves, elapsed, load);
    }

    /// `map::move_furn`: the piece and what belongs to it.
    fn carry_furniture(&mut self, held: &Try<'_>, to: &Spot) {
        let from = &held.from;
        let (Some(mut old), Some(mut new)) = (self.tile(from), self.tile(to)) else {
            return;
        };
        let room = !["NOITEM", "SWIMMABLE", "DESTROY_ITEM"]
            .into_iter()
            .any(|flag| has_flag(new, flag));
        new.furniture = old.furniture.take();
        // In this order the grid never loses what the piece adds to it.
        self.put_tile(to, new);
        self.put_tile(from, old);
        self.forget_square(from);
        let (left, right) = ((from.zone.as_str(), from.at), (to.zone.as_str(), to.at));
        self.carry_fire_across(left, right, held.motion == Motion::Pull);
        self.carry_cooker_across(left, right);
        // The squeezed piece leaves no room for a puddle.
        self.at_spot(to, Self::wipe_puddle);
        let filled = self.at_spot(from, |world, at| !world.items_at(at).is_empty());
        if filled == Some(true) {
            if room && keeps_contents(held.def) {
                self.swap_ground(left, right);
            } else {
                self.tell_news(WorldNews::Furniture(FurnitureNews::new(
                    held.def,
                    FurnitureMove::Spilled,
                )));
            }
        }
        self.keep_way_back(to);
        self.invalidate_visibility();
        self.hold_furniture(to, held.def);
    }

    /// Remove the liquid of a square that holds nothing else.
    fn wipe_puddle(&mut self, at: Point) {
        if self.items_at(at).iter().all(|&(it, _)| self.runs_off(it)) {
            let puddles: Vec<u64> = self.ground_instances_at(at).map(|it| it.id).collect();
            for id in puddles {
                while self.instance(id).is_some() {
                    self.dismiss_item(id);
                }
            }
        }
    }
}
