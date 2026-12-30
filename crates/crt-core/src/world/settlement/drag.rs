//! Furniture in hand: BN `grab` and `game::grabbed_furn_move`.
//!
//! While a piece is held, a step into it pushes it ahead, a step away from it
//! pulls it along, and any other step moves the piece and leaves the survivor
//! where they are. The contents of a container go with it, and so do a small
//! fire, a running cooker and the lamp of the piece. A piece that leaves the
//! hand of the survivor is let go of.

use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};

use super::{gates, has_flag, range, World};
use crate::{
    random::Random,
    world::{
        features::subsystem::Subsystem, movement, vehicles::step_offset, FurnitureMove,
        FurnitureNews, WorldNews,
    },
    Action, Definition, Direction, Outcome, Point,
};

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
#[derive(Clone, Copy, Debug)]
pub(in crate::world) struct Drag {
    effort: u32,
    /// A pulled piece takes the square that the survivor leaves.
    pull: Option<(Point, Point)>,
}

/// One try to move the piece.
struct Try<'a> {
    def: &'a Definition,
    from: Point,
    to: Option<Point>,
    motion: Motion,
}

/// Something beside the survivor that the hand can take.
#[derive(Clone, Copy, Debug)]
pub struct FurnitureHandle<'a> {
    pub at: Point,
    pub furniture: &'a Definition,
    /// `furn_t::is_movable`. The rest is fixed to the ground.
    pub movable: bool,
}

impl<'a> World<'a> {
    pub fn furniture_grab_enabled(&self) -> bool {
        self.in_wave(gates::FURNITURE_GRAB) && self.settlement_enabled()
    }

    /// The square and the kind of the held piece.
    pub fn furniture_grab(&self) -> Option<(Point, &'a Definition)> {
        let grip = self.features.grip.as_deref()?;
        let reachable = grip.zone == self.active_zone()
            && self.boarded_vehicle().is_none()
            && self.hp > 0
            && range(self.player, grip.at) == 1;
        let def = self.map.at(grip.at)?.furniture?;
        (reachable && movable(def)).then_some((grip.at, def))
    }

    /// The furniture around the survivor, without the pieces that a creature
    /// in sight or a vehicle hides from the hand.
    pub fn furniture_handles(&self) -> Vec<FurnitureHandle<'a>> {
        if !self.furniture_grab_enabled() || self.hp == 0 || self.boarded_vehicle().is_some() {
            return Vec::new();
        }
        Direction::ALL
            .into_iter()
            .filter_map(|dir| {
                let at = self.player.neighbor(dir)?;
                let furniture = self.map.at(at)?.furniture?;
                let taken = self.vehicle_at(at).is_some()
                    || self.npc_at(at).is_some()
                    || self
                        .zombies
                        .iter()
                        .any(|m| m.position == at && self.can_see_monster(m));
                (!taken).then(|| FurnitureHandle {
                    at,
                    furniture,
                    movable: movable(furniture),
                })
            })
            .collect()
    }

    /// Take hold of the piece at `at`. It costs no time, as in BN.
    pub fn grab_furniture(&mut self, at: Point) -> Result<FurnitureNews> {
        let handle = self
            .furniture_handles()
            .into_iter()
            .find(|handle| handle.at == at)
            .context("nothing to grab there")?;
        ensure!(handle.movable, "that furniture cannot be moved");
        self.release_vehicle_grab();
        self.hold_furniture(at, handle.furniture);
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
        let (_, def) = self.furniture_grab()?;
        self.features.grip = None;
        Some(FurnitureNews::new(def, FurnitureMove::Released))
    }

    fn hold_furniture(&mut self, at: Point, def: &Definition) {
        self.features.grip = Some(Box::new(Grip {
            zone: self.active_zone().to_owned(),
            at,
            furniture: def.id.clone(),
        }));
    }

    /// Continue the grip of a BN save, if the piece is still there.
    pub(in crate::world) fn import_furniture_grab(&mut self, at: Point) {
        let handles = self.furniture_handles();
        if let Some(handle) = handles.iter().find(|h| h.at == at && h.movable) {
            self.hold_furniture(at, handle.furniture);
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
        if let Some((at, def)) = self.furniture_grab() {
            // An opened door of the piece is the same piece to the hand.
            if def.id != grip.furniture {
                self.hold_furniture(at, def);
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
        let (from, def) = self.furniture_grab()?;
        if self.knocked_down()
            || self.webbed() > 0
            || self.mount_webbed() > 0
            || self.mutation_powered("SHELL2")
            || self.scenario_melee_target(dir)
            || self.fixed_friend(dir).is_some()
        {
            return None;
        }
        let held = Direction::ALL
            .into_iter()
            .find(|&d| self.player.neighbor(d) == Some(from))?;
        let ahead = step_offset(held);
        let motion = if dir == held {
            Motion::Push
        } else if step_offset(dir) == (-ahead.0, -ahead.1) {
            Motion::Pull
        } else {
            Motion::Shift
        };
        // Only a shift can point over the edge of the map.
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
        }
        let to = match motion {
            Motion::Pull => {
                // A wall or a door is no way back.
                let dest = dest?;
                if self.walk_cost(self.player, dest).is_none() || self.ramp_exit(dest).is_some() {
                    return None;
                }
                Some(self.player)
            }
            Motion::Push | Motion::Shift => from.neighbor(dir),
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
        Some((held.to?, held.def))
    }

    /// Whether the piece has room at `to`, `canmove` of BN.
    fn furniture_fits(&self, held: &Try<'_>, dir: Direction, to: Point) -> bool {
        let Some(cell) = self.map.resident(to) else {
            return false;
        };
        let creature = |p| {
            self.npc_at(p).is_some()
                || self
                    .zombies
                    .iter()
                    .any(|m| m.position == p && self.ridden_slot() != Some(m.spawn_index))
        };
        let behind = || self.player.neighbor(dir).is_some_and(creature);
        cell.move_cost().is_some()
            && cell.furniture.is_none()
            && has_flag(cell, "FLAT")
            && self.map.supported(cell)
            && self.ramp_exit(to).is_none()
            && self.vehicle_at(to).is_none()
            && self.traps_on(to).next().is_none()
            && !creature(to)
            && !(held.motion == Motion::Pull && behind())
    }

    /// Loose liquid, which makes way for the piece.
    fn runs_off(&self, item: crate::Item) -> bool {
        self.item_definition(item).is_some_and(|def| def.liquid)
    }

    /// `u.mod_moves`, the strain and the rolls of `grabbed_furn_move`. The
    /// moves of the effort, or in the error those of a try that failed.
    fn strain_at_furniture(&mut self, held: &Try<'_>, dir: Direction) -> Result<(Point, u32), u32> {
        let say = |world: &mut Self, how| {
            world.tell_news(WorldNews::Furniture(FurnitureNews::new(held.def, how)));
        };
        let Some(to) = held.to.filter(|&to| self.furniture_fits(held, dir, to)) else {
            say(self, FurnitureMove::Collided);
            return Err(COLLISION_MOVES);
        };
        let contents: u64 = self
            .ground_instances_at(held.from)
            .map(|it| self.dimensions(it).0)
            .sum();
        let own = u64::from(held.def.site.required_strength.unwrap_or(0));
        let required = own + contents / CONTENTS_MG;
        let strength = self.own_drag_strength();
        let mut rolls = Random(
            EFFORT_SALT ^ self.elapsed_moves ^ u64::from(to.x) << 48 ^ u64::from(to.y) << 32,
        );
        let mut one_in = |n| rolls.below(n) == 0;
        let heavy = required > strength;
        if heavy && one_in(20_u64.saturating_sub(required + strength).max(2)) {
            say(self, FurnitureMove::Strained);
            self.add_pain(1);
            return Err(100);
        }
        let in_the_way = self
            .items_at(to)
            .iter()
            .any(|&(item, _)| !self.runs_off(item));
        if in_the_way && !keeps_contents(held.def) {
            say(self, FurnitureMove::StuffInTheWay);
            return Err(COLLISION_MOVES);
        }
        let small = |n: u64| u32::try_from(n).unwrap_or(u32::MAX);
        let mut moves = small(required * 10);
        let burn = u64::from(self.map.catalog().stamina_rules().walk_burn);
        let stamina = (burn * 7 * required).div_ceil(8) * required.max(1);
        self.spend_stamina(small(stamina.div_ceil(required.max(1).max(strength))));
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
        self.noise(to, volume, self.elapsed_moves);
        Ok((to, moves))
    }

    /// Whether an ally stands where the survivor would go with the held piece.
    /// BN `avatar_action::swap` asks for free hands.
    pub fn hands_full_for_ally(&self, dir: Direction) -> bool {
        self.furniture_grab().is_some()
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
            Motion::Shift => next.shift_held(&held, to, effort),
            Motion::Push => {
                next.carry_furniture(&held, to);
                next.rebuild_senses();
                next.walk_with_furniture(&held, to, dir, effort)
            }
            Motion::Pull => {
                next.drag = Some(Drag {
                    effort,
                    pull: Some((held.from, to)),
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

    fn shift_held(&mut self, held: &Try<'_>, to: Point, effort: u32) -> Outcome {
        self.carry_furniture(held, to);
        self.refresh_senses();
        self.tell_news(WorldNews::Furniture(FurnitureNews::new(
            held.def,
            FurnitureMove::Shifted,
        )));
        if range(self.player, to) > 1 {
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
        to: Point,
        dir: Direction,
        effort: u32,
    ) -> Outcome {
        let open = self
            .map
            .at(held.from)
            .is_some_and(|cell| cell.move_cost().is_some());
        if !open {
            self.features.grip = None;
            let past = self.map.at(to).map(|cell| cell.terrain.id.clone());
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
        let outcome = self.apply_action(Action::Step(dir), true);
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
            let def = self.map.at(from).and_then(|cell| cell.furniture);
            if let Some(def) = def {
                let held = Try {
                    def,
                    from,
                    to: Some(to),
                    motion: Motion::Pull,
                };
                self.carry_furniture(&held, to);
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
    fn carry_furniture(&mut self, held: &Try<'_>, to: Point) {
        let from = held.from;
        let (Some(mut old), Some(mut new)) = (self.map.at(from), self.map.at(to)) else {
            return;
        };
        let room = !["NOITEM", "SWIMMABLE", "DESTROY_ITEM"]
            .into_iter()
            .any(|flag| has_flag(new, flag));
        new.furniture = old.furniture.take();
        // In this order the grid never loses what the piece adds to it.
        self.set_site_tile(to, new);
        self.set_site_tile(from, old);
        self.forget_tile(from);
        self.carry_fire(from, to, held.motion == Motion::Pull);
        self.carry_cooker(from, to);
        // The squeezed piece leaves no room for a puddle.
        if self.items_at(to).iter().all(|&(it, _)| self.runs_off(it)) {
            let puddles: Vec<u64> = self.ground_instances_at(to).map(|it| it.id).collect();
            for id in puddles {
                while self.instance(id).is_some() {
                    self.dismiss_item(id);
                }
            }
        }
        if !self.items_at(from).is_empty() {
            if room && keeps_contents(held.def) {
                self.swap_ground_items(from, to);
            } else {
                self.tell_news(WorldNews::Furniture(FurnitureNews::new(
                    held.def,
                    FurnitureMove::Spilled,
                )));
            }
        }
        self.invalidate_visibility();
        self.hold_furniture(to, held.def);
    }
}
