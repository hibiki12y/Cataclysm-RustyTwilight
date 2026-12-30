//! Chores that walk about: sorting loot, bringing back what was fetched, and
//! the fetching that the multi activities of BN use. The job engine keeps the
//! clock and the record; this module moves the worker, whoever it is.

pub(in crate::world) mod build;
pub(in crate::world) mod farm;
pub(in crate::world) mod fetch;
pub(in crate::world) mod gather;
mod multiple;
mod rules;
pub(in crate::world) mod sorting;
#[cfg(test)]
mod tests;
pub(in crate::world) mod tidy;

use anyhow::Result;
use serde::{Deserialize, Serialize};

use super::{
    items::has_flag,
    work::{Words, Worker},
    World,
};
use crate::{Direction, Outcome, Point};

/// The mark of the survivor on an item that a fetch moved. A resident is
/// marked with the name.
pub(in crate::world) const SURVIVOR_MARK: &str = "@survivor";
/// The variable of BN for the mark.
pub(in crate::world) const MARK: &str = "activity_var";

/// One paid stretch of a walking job.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(in crate::world) enum Act {
    Step(Point),
    Open(Point),
    /// Getting out of a trap after a step.
    Held,
    /// `to` is a square; whether it takes the item into cargo is decided at
    /// the end.
    Carry {
        item: u64,
        to: Point,
    },
}

/// The next step of a walk.
pub(in crate::world) enum Approach {
    There,
    Go(Act, u32),
    Blocked,
}

fn chebyshev(a: Point, b: Point) -> u16 {
    a.x.abs_diff(b.x).max(a.y.abs_diff(b.y))
}

fn neighbors(p: Point) -> impl Iterator<Item = Point> {
    Direction::ALL
        .into_iter()
        .filter_map(move |d| p.neighbor(d))
}

impl World<'_> {
    /// The things a worker has on them, without what is worn or wielded by
    /// the survivor.
    pub(in crate::world) fn carried_by(&self, worker: Worker) -> Vec<(u64, crate::Item)> {
        match worker {
            Worker::Survivor => self
                .instances()
                .filter(|it| it.position.is_none() && !it.equipped)
                .map(|it| (it.id, it.kind))
                .collect(),
            Worker::Resident(id) => self
                .npc(id)
                .and_then(|npc| npc.gear.as_ref())
                .into_iter()
                .flat_map(|gear| gear.ids())
                .filter_map(|item| Some((item, self.cargo_item(item)?.kind)))
                .collect(),
        }
    }

    /// Where a worker is, unless dead or on another floor.
    pub(in crate::world) fn place_of(&self, worker: Worker) -> Option<Point> {
        match worker {
            Worker::Survivor => (self.hp > 0).then_some(self.player),
            Worker::Resident(id) => {
                let npc = self.npc(id)?;
                (npc.alive() && npc.zone == self.active_zone()).then_some(npc.position)
            }
        }
    }

    /// Free volume of the survivor, whoever works: BN reads `g->u`.
    pub(in crate::world) fn pocket(&self) -> u64 {
        if self.survivor().is_none() {
            return u64::MAX;
        }
        let load = self.load();
        load.storage_ml.saturating_sub(load.volume_ml)
    }

    /// The weight and volume that this worker could still pick up.
    pub(in crate::world) fn spare(&self, worker: Worker) -> (u64, u64) {
        let Worker::Resident(id) = worker else {
            if self.survivor().is_none() {
                return (u64::MAX, u64::MAX);
            }
            let load = self.load();
            return (
                load.capacity_mg.saturating_sub(load.weight_mg),
                load.storage_ml.saturating_sub(load.volume_ml),
            );
        };
        let Some(npc) = self.npc(id) else {
            return (0, 0);
        };
        let capacity = self.survivor().map_or(u64::MAX, |mut s| {
            s.strength = u8::try_from(npc.strength).unwrap_or(u8::MAX);
            s.weight_capacity_mg()
        });
        let Some(gear) = &npc.gear else {
            return (capacity, 0);
        };
        let storage: u64 = gear
            .worn
            .iter()
            .filter_map(|&id| self.cargo_item(id))
            .filter_map(|item| self.item_definition(item.kind))
            .map(|def| def.storage_ml)
            .sum();
        let (mut weight, mut volume) = (0_u64, 0_u64);
        for item in gear.weapon.into_iter().chain(gear.carried.iter().copied()) {
            let (mg, ml) = self.cargo_dimensions(item).unwrap_or_default();
            weight = weight.saturating_add(mg);
            if gear.weapon != Some(item) {
                volume = volume.saturating_add(ml);
            }
        }
        (
            capacity.saturating_sub(weight),
            storage.saturating_sub(volume),
        )
    }

    /// Why this worker cannot walk about now.
    pub(in crate::world) fn hindered(&self, worker: Worker) -> Option<Words> {
        let held = match worker {
            Worker::Survivor => {
                self.is_riding()
                    || self.boarded_vehicle().is_some()
                    || self.webbed() > 0
                    || self.grabbed()
                    || self.knocked_down()
                    || self.swimming()
                    || self.mutation_powered("SHELL2")
            }
            Worker::Resident(id) => self.npc(id).map_or(true, |n| n.webbed > 0),
        };
        held.then(|| Words::new("지금은 돌아다닐 수 없습니다.", "You cannot walk about now."))
    }

    /// Squares that the worker cannot enter. With `crowd`, every creature
    /// blocks, as the pathfinding of a BN NPC sees them.
    pub(in crate::world) fn closed_to(&self, worker: Worker, crowd: bool) -> Vec<Point> {
        let mut closed: Vec<Point> = self.occupied_mounts().collect();
        closed.extend(
            self.known_traps()
                .filter(|(_, t)| !t.benign && t.action != "none")
                .map(|(p, _)| p),
        );
        for y in 0..self.map().height() {
            for x in 0..self.map().width() {
                let p = Point { x, y };
                if self.map().at(p).is_some_and(|c| has_flag(c, "DEEP_WATER")) {
                    closed.push(p);
                }
            }
        }
        if !crowd {
            return closed;
        }
        let zone = self.active_zone();
        closed.extend(self.zombies().iter().map(|m| m.position));
        closed.extend(
            self.npcs()
                .filter(|n| n.alive() && n.zone == zone && Worker::Resident(n.id) != worker)
                .map(|n| n.position),
        );
        if worker != Worker::Survivor {
            closed.push(self.player);
        }
        closed
    }

    /// Residents that the survivor sees block a walk too.
    fn walk_closed(&self, worker: Worker, crowd: bool) -> Vec<Point> {
        let mut closed = self.closed_to(worker, crowd || worker != Worker::Survivor);
        if worker == Worker::Survivor {
            let zone = self.active_zone();
            closed.extend(
                self.npcs()
                    .filter(|n| n.alive() && n.zone == zone && self.can_see(n.position))
                    .map(|n| n.position),
            );
        }
        closed
    }

    fn walk(&self, from: Point, to: Point, closed: &[Point]) -> Option<Vec<Point>> {
        let route = self.map().route_with(
            from,
            to,
            self.distance,
            crate::MOVES_PER_TURN,
            closed.iter().copied(),
            self.in_wave(crate::gates::W_LOCKS),
            |base, _, _| base,
            // Every vehicle square is closed to a walk, see `closed_to`.
            (&Default::default(), &|a, b| self.vehicle_wall(a, b)),
        )?;
        let mut at = from;
        let mut squares = Vec::new();
        // A door appears twice: once to open and once to enter.
        for step in route.steps {
            let next = at.neighbor(step)?;
            let opens = self.map().standing_cost(next).is_none()
                && self.map().at(next).is_some_and(|c| c.can_bump_open())
                && squares.last() != Some(&next);
            squares.push(next);
            if !opens {
                at = next;
            }
        }
        Some(squares)
    }

    /// The next step of a walk to `stand`, with its BN moves. `run` is the
    /// pace of the survivor, chosen when the job starts: the engine stops
    /// the running after each command.
    pub(in crate::world) fn approach(&self, worker: Worker, stand: Point, run: bool) -> Approach {
        let Some(at) = self.place_of(worker) else {
            return Approach::Blocked;
        };
        if at == stand {
            return Approach::There;
        }
        let taken =
            |p: Point| self.npc_at(p).is_some() || self.zombies().iter().any(|m| m.position == p);
        let mut route = self.walk(at, stand, &self.walk_closed(worker, false));
        if route
            .as_ref()
            .and_then(|r| r.first())
            .is_some_and(|&p| taken(p))
        {
            route = self.walk(at, stand, &self.walk_closed(worker, true));
        }
        let Some(&next) = route.as_ref().and_then(|r| r.first()) else {
            return Approach::Blocked;
        };
        if self.map().standing_cost(next).is_none() {
            return Approach::Go(Act::Open(next), crate::MOVES_PER_TURN);
        }
        let Some(base) = self.map().step_cost(at, next, self.distance) else {
            return Approach::Blocked;
        };
        let moves = match worker {
            Worker::Survivor => self.movement_cost(base, at.x != next.x && at.y != next.y, run),
            Worker::Resident(_) => base,
        };
        Approach::Go(Act::Step(next), moves.max(1))
    }

    /// A square within 1 of `target` to work from.
    pub(in crate::world) fn stand_for(&self, worker: Worker, target: Point) -> Option<Point> {
        let at = self.place_of(worker)?;
        if chebyshev(at, target) <= 1 {
            return Some(at);
        }
        let closed = self.walk_closed(worker, false);
        // A closed square, such as a vehicle, is worked from beside.
        if self.map().standing_cost(target).is_some() && !closed.contains(&target) {
            let mut squares = self.walk(at, target, &closed)?;
            squares.dedup();
            squares.pop();
            return squares.pop().or(Some(at));
        }
        let mut beside: Vec<Point> = neighbors(target)
            .filter(|&p| self.map().standing_cost(p).is_some())
            .collect();
        beside.sort_by_key(|&p| (self.distance_to(at, p), p.y, p.x));
        beside
            .into_iter()
            .find(|&p| self.walk(at, p, &closed).is_some())
    }

    /// The arrival or the opened door of a paid act. Returns the moves that a
    /// trap costs on top.
    pub(in crate::world) fn take_step(
        &mut self,
        worker: Worker,
        act: Act,
        paid: u32,
        run: &mut bool,
    ) -> Result<u32> {
        let Some(at) = self.place_of(worker) else {
            return Ok(0);
        };
        match act {
            Act::Open(door) => {
                if chebyshev(at, door) == 1
                    && self.may_open(door, at)
                    && self.map.change_door(door, true)
                {
                    if worker == Worker::Survivor {
                        self.action_stimulus(Outcome::Opened);
                    }
                    self.invalidate_visibility();
                }
            }
            Act::Step(target) => {
                if chebyshev(at, target) != 1 || self.map.standing_cost(target).is_none() {
                    return Ok(0);
                }
                let monster = self.zombies().iter().any(|m| m.position == target);
                match worker {
                    Worker::Survivor => {
                        if monster
                            || self.vehicle_at(target).is_some()
                            || self.npc_at(target).is_some_and(|n| n.hostile)
                        {
                            return Ok(0);
                        }
                        let load = self.load();
                        self.yield_square(target);
                        self.move_in(target, false);
                        self.stepped(paid, load, run);
                        return Ok(self.trap_delay());
                    }
                    Worker::Resident(id) => {
                        if !monster && target != self.player && self.npc_at(target).is_none() {
                            self.npc_mut(id).position = target;
                            self.enter_resident_web(id);
                        }
                    }
                }
            }
            Act::Held | Act::Carry { .. } => {}
        }
        Ok(0)
    }

    /// What an ordinary step does besides the clock, which the job engine
    /// moves as if the survivor waited.
    fn stepped(&mut self, cost: u32, load: crate::Load, run: &mut bool) {
        let now = self.elapsed_moves;
        let start = now.saturating_sub(u64::from(cost));
        self.trigger_buffs(crate::catalog::BuffEvent::Move, start, now);
        self.action_stimulus(Outcome::Moved);
        self.advance_bionics(Outcome::Moved, 0);
        let running = std::mem::replace(&mut self.running, *run);
        self.advance_stamina(Outcome::Moved, cost, 0, load, false);
        // Too little stamina ends the running for the rest of the job.
        *run = self.running;
        self.running &= running;
    }

    /// pickup time of BN for one stack carried from `from` to `to`.
    pub(in crate::world) fn carry_cost(&self, volume_ml: u64, from: Point, to: Point) -> u32 {
        rules::carry_moves(self.pocket(), volume_ml, self.distance_to(from, to))
    }

    /// The name that marks what this worker fetched.
    pub(in crate::world) fn mark_of(&self, worker: Worker) -> String {
        match worker {
            Worker::Survivor => SURVIVOR_MARK.into(),
            Worker::Resident(id) => self.npc(id).map_or_else(String::new, |n| n.name.clone()),
        }
    }

    pub(in crate::world) fn mark_on(&self, id: u64) -> Option<&str> {
        self.item_state(id)?.vars.get(MARK).map(String::as_str)
    }

    /// Set or clear the mark. Variables over their limit refuse, and the item
    /// then stays unmarked.
    pub(in crate::world) fn set_mark(&mut self, id: u64, name: Option<String>) {
        if name.is_none() && self.mark_on(id).is_none() {
            return;
        }
        let _ = self.update_item_state(id, |state| match name {
            Some(name) => {
                state.vars.insert(MARK.into(), name);
            }
            None => {
                state.vars.remove(MARK);
            }
        });
    }
}

/// A name before a line about a resident.
pub(in crate::world) fn told(world: &World<'_>, worker: Worker, words: Words) -> Words {
    match worker {
        Worker::Survivor => words,
        Worker::Resident(id) => match world.npc(id) {
            Some(npc) => Words::new(
                format!("{}: {}", world.korean_resident_name(&npc.name), words.ko),
                format!("{}: {}", npc.name, words.en),
            ),
            None => words,
        },
    }
}
