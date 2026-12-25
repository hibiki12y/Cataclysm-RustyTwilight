//! ACT_TIDY_UP: bring back what a fetch moved or picked up, to the unsorted
//! loot zones. Each round looks again, as BN starts the activity anew.
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};

use super::{chebyshev, rules, told, Act, Approach};
use crate::{
    random::Random,
    world::{
        gates,
        items::{has_flag, Spot},
        work::{Choice, Finish, Job, Order, Plan, Target, Words, Work, Worker},
        World, YOUR_FOLLOWERS,
    },
    Point,
};

const UNSORTED: &str = "LOOT_UNSORTED";

pub(in crate::world) const TIDY: Job = Job {
    id: "tidy_up",
    wave: gates::UI_LOOT_SORTING,
    name: ("쓰고 난 물품 되돌리기", "Tidy up"),
    choices,
    plan,
    start,
    ready,
    finish,
    check,
    ..Job::PLAIN
};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Goal {
    /// The first marked item lies here.
    Ground(Point),
    /// The unsorted square that was drawn for the carried items.
    Carried(Point),
}

impl Goal {
    fn at(self) -> Point {
        match self {
            Self::Ground(p) | Self::Carried(p) => p,
        }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Tidying {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    goal: Option<Goal>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    stand: Option<Point>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    act: Option<Act>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    moved: bool,
    /// Whether the survivor ran when the job started.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    run: bool,
}

impl World<'_> {
    /// The first square, row by row, with an item of this worker on it.
    fn marked_on_ground(&self, worker: Worker) -> Option<Point> {
        let at = self.place_of(worker)?;
        let name = self.mark_of(worker);
        self.instances()
            .filter(|it| self.mark_on(it.id) == Some(name.as_str()))
            .filter(|it| self.foreign_item(it.id).is_none())
            .filter_map(|it| it.position)
            .filter(|&p| {
                u32::from(chebyshev(at, p)) <= rules::RANGE
                    && self.map().faction_owner(p).is_none()
                    && !self.map().at(p).is_some_and(|cell| {
                        cell.furniture.is_some_and(|f| f.flags.contains("PLANT"))
                    })
            })
            .min_by_key(|p| (p.y, p.x))
    }

    /// What the worker carries with any mark. An item that cannot be put down
    /// stays.
    fn marked_carried(&self, worker: Worker) -> Vec<u64> {
        let ids: Vec<u64> = match worker {
            Worker::Survivor => self
                .instances()
                .filter(|it| it.position.is_none())
                .filter(|it| {
                    !(self.weapon_instance() == Some(it.id)
                        && self
                            .item_definition(it.kind)
                            .is_some_and(|def| def.flags.contains("NO_UNWIELD")))
                })
                .map(|it| it.id)
                .collect(),
            Worker::Resident(id) => self.fetched_by(id).to_vec(),
        };
        ids.into_iter()
            .filter(|&id| self.mark_on(id).is_some())
            .collect()
    }

    fn takes_items(&self, p: Point) -> bool {
        self.map()
            .at(p)
            .is_some_and(|cell| !has_flag(cell, "NOITEM") && !has_flag(cell, "SEALED"))
            && self.map().faction_owner(p).is_none()
    }

    /// The nearest unsorted square to `target` that takes items.
    fn return_to(&self, target: Point) -> Option<Point> {
        self.zone_points(UNSORTED, target, rules::RANGE)
            .into_iter()
            .filter(|&p| self.takes_items(p))
            .min_by_key(|&p| (self.distance_to(target, p), p.y, p.x))
    }

    pub(super) fn drop_carried(&mut self, worker: Worker, at: Point) -> bool {
        let Some(square) = self.zone_square(at) else {
            return false;
        };
        if !self.has_loot_zone(UNSORTED, &square, YOUR_FOLLOWERS) || !self.takes_items(at) {
            return false;
        }
        let mut any = false;
        for id in self.marked_carried(worker) {
            let mark = self.mark_on(id).map(str::to_owned);
            // Cleared first, so that the item can join its like.
            self.set_mark(id, None);
            let down = match worker {
                Worker::Survivor => self.lay_down(id, at),
                Worker::Resident(npc) => {
                    let taken = self.take_fetched(npc, id);
                    if taken {
                        let zone = self.active_zone().to_owned();
                        self.drop_stored_items(&zone, at, std::iter::once(id));
                    }
                    taken
                }
            };
            if down {
                // BN's put_into_vehicle_or_drop: cargo first, else the
                // ground with its overflow.
                any |= self.relocate(id, Spot::Ground(at), at).is_ok();
            } else {
                self.set_mark(id, mark);
            }
        }
        any
    }

    /// Whether a goal can be served at all.
    fn goal_open(&self, goal: Point) -> bool {
        !self.harmful_field(goal) && self.return_to(goal).is_some()
    }

    /// The next act that takes time, after the free drops on the way. `draw`
    /// picks one of the unsorted squares for the carried items.
    fn next_tidy(
        &mut self,
        worker: Worker,
        notes: &mut Tidying,
        arrived: bool,
        rolls: &mut Random,
    ) -> Option<u32> {
        notes.act = None;
        let mut fresh = arrived;
        loop {
            let at = self.place_of(worker)?;
            let goal = match self.marked_on_ground(worker) {
                Some(p) => Goal::Ground(p),
                None => {
                    if self.marked_carried(worker).is_empty() {
                        return None;
                    }
                    match notes.goal {
                        Some(Goal::Carried(p)) if !fresh && chebyshev(at, p) > 1 => {
                            Goal::Carried(p)
                        }
                        _ => {
                            let squares = self.zone_points(UNSORTED, at, rules::RANGE);
                            if squares.is_empty() {
                                return None;
                            }
                            let pick = rolls.below(squares.len() as u64) as usize;
                            Goal::Carried(squares[pick])
                        }
                    }
                }
            };
            fresh = false;
            let target = goal.at();
            if !self.goal_open(target) {
                return None;
            }
            let stand = self.stand_for(worker, target)?;
            (notes.goal, notes.stand) = (Some(goal), Some(stand));
            if chebyshev(at, target) > 1 {
                let Approach::Go(act, moves) = self.approach(worker, stand, notes.run) else {
                    return None;
                };
                notes.act = Some(act);
                return Some(moves);
            }
            match goal {
                Goal::Carried(_) => {
                    if !self.drop_carried(worker, target) {
                        return None;
                    }
                    notes.moved = true;
                }
                Goal::Ground(_) => {
                    let name = self.mark_of(worker);
                    let item = self.instances().find(|it| {
                        it.position == Some(target)
                            && self.mark_on(it.id) == Some(name.as_str())
                            && self.foreign_item(it.id).is_none()
                    })?;
                    if self.item_definition(item.kind).is_some_and(|d| d.liquid) {
                        return None;
                    }
                    let volume = self.dimensions(item).1;
                    let to = self.return_to(target)?;
                    notes.act = Some(Act::Carry { item: item.id, to });
                    return Some(self.carry_cost(volume, target, to));
                }
            }
        }
    }

    /// The moves of the first act, without the dice: the nearest unsorted
    /// square stands in for the drawn one.
    fn first_tidy(&self, worker: Worker) -> Result<u32, Words> {
        let at = self.place_of(worker).ok_or_else(nothing)?;
        let target = match self.marked_on_ground(worker) {
            Some(p) => p,
            None => {
                if self.marked_carried(worker).is_empty() {
                    return Err(nothing());
                }
                self.zone_points(UNSORTED, at, rules::RANGE)
                    .into_iter()
                    .min_by_key(|&p| (self.distance_to(at, p), p.y, p.x))
                    .ok_or_else(no_zone)?
            }
        };
        if !self.goal_open(target) {
            return Err(no_zone());
        }
        let stand = self.stand_for(worker, target).ok_or_else(nothing)?;
        if chebyshev(at, target) > 1 {
            return match self.approach(worker, stand, self.running) {
                Approach::Go(_, moves) => Ok(moves),
                _ => Err(nothing()),
            };
        }
        if self.marked_on_ground(worker).is_none() {
            return Ok(0);
        }
        let name = self.mark_of(worker);
        let item = self
            .instances()
            .find(|it| {
                it.position == Some(target)
                    && self.mark_on(it.id) == Some(name.as_str())
                    && self.foreign_item(it.id).is_none()
            })
            .ok_or_else(nothing)?;
        let to = self.return_to(target).ok_or_else(no_zone)?;
        Ok(self.carry_cost(self.dimensions(item).1, target, to))
    }
}

fn nothing() -> Words {
    Words::new("되돌릴 물품이 없습니다.", "There is nothing to tidy up.")
}

fn no_zone() -> Words {
    Words::new(
        "가까운 곳에 미분류 구역이 없습니다.",
        "There is no unsorted loot zone nearby.",
    )
}

fn choices(world: &World<'_>, worker: Worker, target: &Target) -> Vec<Choice> {
    let marked = *target == Target::Here
        && (world.marked_on_ground(worker).is_some() || !world.marked_carried(worker).is_empty());
    if marked {
        vec![Choice::default()]
    } else {
        Vec::new()
    }
}

fn plan(world: &World<'_>, order: &Order) -> Result<Plan, Words> {
    if let Some(words) = world.hindered(order.worker) {
        return Err(words);
    }
    if order.target != Target::Here {
        return Err(nothing());
    }
    Ok(Plan {
        moves: world.first_tidy(order.worker)?,
        note: None,
    })
}

fn start(world: &mut World<'_>, work: &mut Work) -> Result<()> {
    let mut notes = Tidying {
        run: work.order.worker == Worker::Survivor && world.running,
        ..Tidying::default()
    };
    let next = world.next_tidy(work.order.worker, &mut notes, false, &mut work.rolls);
    work.total = next.unwrap_or(0);
    work.notes = serde_json::to_value(notes)?;
    Ok(())
}

fn ready(world: &World<'_>, work: &Work) -> Result<(), Words> {
    world.hindered(work.order.worker).map_or(Ok(()), Err)
}

fn finish(world: &mut World<'_>, work: &mut Work) -> Result<Finish> {
    let worker = work.order.worker;
    let mut notes: Tidying = serde_json::from_value(work.notes.take())?;
    let mut arrived = false;
    match notes.act.take() {
        Some(act @ (Act::Step(_) | Act::Open(_))) => {
            let extra = world.take_step(worker, act, work.total, &mut notes.run)?;
            if extra > 0 {
                notes.act = Some(Act::Held);
                work.notes = serde_json::to_value(notes)?;
                return Ok(Finish {
                    said: Vec::new(),
                    next: Some(extra),
                });
            }
            arrived = notes.goal.is_some_and(|g| {
                world
                    .place_of(worker)
                    .is_some_and(|at| chebyshev(at, g.at()) <= 1)
            });
        }
        Some(Act::Carry { item, to }) => {
            if let (Some(Goal::Ground(target)), Some(at)) = (notes.goal, world.place_of(worker)) {
                let here = world.instance(item).and_then(|it| it.position) == Some(target);
                let ours = world.mark_on(item) == Some(world.mark_of(worker).as_str());
                if here && ours && chebyshev(at, target) <= 1 && world.return_to(target) == Some(to)
                {
                    world.set_mark(item, None);
                    if to != target {
                        world.relocate(item, Spot::Ground(target), to)?;
                    }
                    notes.moved = true;
                    world.drop_carried(worker, target);
                }
            }
        }
        Some(Act::Held) | None => {}
    }
    let next = world.next_tidy(worker, &mut notes, arrived, &mut work.rolls);
    let mut said = Vec::new();
    if next.is_some() {
        work.notes = serde_json::to_value(notes)?;
    } else if notes.moved {
        said.push(told(
            world,
            worker,
            Words::new("쓰고 난 물품을 되돌렸습니다.", "You tidied up."),
        ));
    }
    Ok(Finish { said, next })
}

fn check(world: &World<'_>, work: &Work) -> Result<()> {
    ensure!(work.order.target == Target::Here, "tidying has no target");
    let notes: Tidying = serde_json::from_value(work.notes.clone())?;
    let map = world
        .zone_map(&work.zone)
        .context("tidying on an unknown floor")?;
    let inside = |p: Point| map.at(p).is_some();
    let goal = notes.goal.context("tidying without a goal")?;
    let stand = notes.stand.context("tidying without a stand")?;
    ensure!(
        inside(goal.at()) && inside(stand) && chebyshev(goal.at(), stand) <= 1,
        "invalid goal of tidying"
    );
    ensure!(work.total > 0, "tidying without a duration");
    match notes.act {
        Some(Act::Step(p) | Act::Open(p)) => ensure!(inside(p), "step outside the map"),
        Some(Act::Carry { item, to }) => {
            ensure!(
                matches!(goal, Goal::Ground(_)) && inside(to) && (200..=500).contains(&work.total),
                "invalid carry"
            );
            ensure!(
                (1..=world.items.last_id).contains(&item),
                "carry of an unknown item"
            );
        }
        Some(Act::Held) => {}
        None => anyhow::bail!("tidying without an act"),
    }
    Ok(())
}
