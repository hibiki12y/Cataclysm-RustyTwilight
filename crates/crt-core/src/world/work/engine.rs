//! The engine of [`super::Job`]: what a command does with the clock, what the
//! menu offers and what a save keeps. No rule of a job is here.
//!
//! One command takes the record out of the world, works on a copy of the
//! world and assigns the copy on success. While it runs there is no current
//! work, so nothing that the clock calls can read a half-done record.

use anyhow::{bail, ensure, Context, Result};
use serde::{Deserialize, Serialize};

use super::{
    all, pace, Answer, Ask, Beat, Choice, Flow, Interruption, Job, Offer, Order, Pace, Plan,
    Target, Tool, Words, Work, WorkEnd, WorkReport, Worker,
};
use crate::{
    catalog::Stat,
    fingerprint::Fingerprint,
    gates,
    random::Random,
    world::{features::subsystem::Subsystem, Monster, World},
    Direction, Item, MonsterAttitude, Point, MOVES_PER_TURN,
};

/// A step of a resident or the survivor never takes longer than this many
/// stretches without time, so that [`Finish::next`](super::Finish) ends.
const IDLE_STRETCHES: u32 = 4096;
/// The longest saved choice and text.
const MOST_PICK: usize = 256;
const MOST_TEXT: usize = 2048;

/// What a game remembers of jobs.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::world) struct Record {
    /// The job of the survivor that is in progress or paused.
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    pub(super) work: Option<Work>,
    /// Paused work beside work that is done and only waits to be finished, as
    /// a cut tree for the way of its fall. BN asks inside the finish, so the
    /// paused work stays in its backlog meanwhile.
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    pub(super) held: Option<Work>,
    /// Jobs that started while the clock could stand: those without duration
    /// and those of residents. It tells their dice apart.
    #[serde(default, skip_serializing_if = "is_none_yet")]
    pub(super) instant: u64,
}

fn is_none_yet(count: &u64) -> bool {
    *count == 0
}

impl Subsystem for Record {
    fn wave() -> u16 {
        gates::F_SITE_WORK
    }

    fn pass(world: &mut World<'_>, start: u64) {
        let Some(work) = world.current_work() else {
            return;
        };
        // The engine takes the record out while its own time passes, so here
        // the survivor did something else.
        if world.hp == 0 || restarts(work) && world.elapsed_moves > start {
            world.take_work();
        }
    }

    fn validate(&self, world: &World<'_>, _: &World<'_>) -> Result<()> {
        ensure!(self.work.is_some() || self.instant > 0, "empty record");
        if let Some(held) = &self.held {
            ensure!(
                self.work.as_ref().is_some_and(|work| work.remaining() == 0),
                "paused work beside work that is not done"
            );
            ensure!(!restarts(held), "paused work that cannot be resumed");
            world.check_work(held)?;
        }
        match &self.work {
            Some(work) => world.check_work(work).map(drop),
            None => Ok(()),
        }
    }
}

/// Work that is lost as soon as time passes without it.
fn restarts(work: &Work) -> bool {
    Job::named(&work.job).is_some_and(|job| job.interruption == Interruption::Restart)
}

/// Only jobs that resolve the target on its own floor can cross an area edge.
fn neighbor_job(job: &Job) -> bool {
    matches!(job.id, "curtain_peek" | "curtain_tear" | "door_peephole")
}

/// The job that an open game may run.
fn open_job(world: &World<'_>, id: &str) -> Result<&'static Job> {
    let job = Job::named(id).with_context(|| format!("unknown job {id}"))?;
    ensure!(
        world.in_wave(job.wave),
        "this game does not have the job {id}"
    );
    Ok(job)
}

fn refusal(words: Words) -> anyhow::Error {
    anyhow::Error::new(words)
}

fn out_of_reach() -> Words {
    Words::new(
        "작업할 대상이 손 닿는 곳에 없습니다.",
        "The target of the work is out of reach.",
    )
}

fn tool_gone() -> Words {
    Words::new(
        "작업 도구가 손 닿는 곳에 없습니다.",
        "The tool for the work is out of reach.",
    )
}

fn no_tool() -> Words {
    Words::new(
        "필요한 도구가 손 닿는 곳에 없습니다.",
        "There is no tool for this in reach.",
    )
}

fn distance(a: Point, b: Point) -> u16 {
    a.x.abs_diff(b.x).max(a.y.abs_diff(b.y))
}

/// An item that a worker can use: its physical id, its kind and whether the
/// worker carries it.
#[derive(Clone, Copy)]
struct Held {
    id: u64,
    kind: Item,
    carried: bool,
}

/// How a run ended and whether the record stays.
struct Ending {
    end: WorkEnd,
    keep: bool,
}

impl Ending {
    fn kept(end: WorkEnd) -> Self {
        Self { end, keep: true }
    }

    fn dropped(end: WorkEnd) -> Self {
        Self { end, keep: false }
    }

    /// BN asks before it cancels, so the record stays also for a `no_resume`
    /// job: to go on at once is the answer NO. [`Record::pass`] drops such a
    /// record as soon as time passes without it.
    fn disturbed() -> Self {
        Self::kept(WorkEnd::Disturbed)
    }
}

/// What the survivor watches for while working.
#[derive(Clone, Copy)]
struct Watch {
    enemies: usize,
    pain: u16,
    hp: u16,
}

impl World<'_> {
    fn record_mut(&mut self) -> &mut Record {
        self.features.work.get_or_insert_with(Default::default)
    }

    /// Store paused work loaded from a BN save.
    pub(in crate::world) fn set_imported_work(&mut self, work: Work) {
        self.record_mut().work = Some(work);
    }

    /// Give a job dice of its own when another one with the same order can
    /// start at the same moment. The count is hashed with the seed: a multiple
    /// of the step of [`Random`] would only shift the same numbers.
    fn count_dice(&mut self, work: &mut Work) {
        let record = self.record_mut();
        record.instant = record.instant.saturating_add(1);
        let mut hash = Fingerprint::new();
        hash.record(&(work.rolls.0, record.instant))
            .expect("two numbers are plain data");
        work.rolls = Random(hash.finish());
    }

    pub(in crate::world) fn take_work(&mut self) -> Option<Work> {
        let record = self.features.work.as_mut()?;
        let work = record.work.take();
        record.held = None;
        if record.instant == 0 {
            self.features.work = None;
        }
        work
    }

    /// Where a worker stands, if the worker can work at all.
    fn worker_at(&self, worker: Worker) -> Option<Point> {
        match worker {
            Worker::Survivor => (self.hp > 0).then_some(self.player),
            Worker::Resident(id) => {
                let npc = self.npc(id)?;
                (npc.alive() && npc.zone == self.active_zone()).then_some(npc.position)
            }
        }
    }

    /// The speed of BN's `get_speed`.
    fn worker_speed(&self, worker: Worker) -> u32 {
        let Worker::Resident(id) = worker else {
            return self.speed();
        };
        let Some(npc) = self.npc(id) else {
            return MOVES_PER_TURN;
        };
        // The same sum as the turns of residents.
        let infection = self
            .mission_rewards()
            .and_then(|r| r.residents.get(&id))
            .is_some_and(|r| r.infection);
        MOVES_PER_TURN
            .saturating_add(self.companion_bonuses(id).0)
            .saturating_sub(if infection { 80 } else { 0 })
            .saturating_sub(npc.needs.speed_penalty())
            .saturating_sub(u32::from(npc.web_speed_penalty()))
            .max(25)
    }

    /// Every item within reach, one for each stack.
    fn held_items(&self, worker: Worker) -> Vec<Held> {
        let Some(at) = self.worker_at(worker) else {
            return Vec::new();
        };
        let survivor = worker == Worker::Survivor;
        let mut held: Vec<Held> = self
            .items
            .batches()
            .filter_map(|(id, batch)| {
                let carried = match batch.position {
                    None if survivor => true,
                    None => return None,
                    Some(p) if survivor && !self.can_access_items(p) => return None,
                    Some(p) if distance(at, p) > 1 => return None,
                    Some(_) => false,
                };
                Some(Held {
                    id,
                    kind: batch.kind,
                    carried,
                })
            })
            .collect();
        if let Worker::Resident(id) = worker {
            let gear = self.npc(id).and_then(|npc| npc.gear.as_ref());
            held.extend(gear.into_iter().flat_map(|g| g.ids()).filter_map(|id| {
                let item = self.cargo_item(id)?;
                Some(Held {
                    id,
                    kind: item.kind,
                    carried: true,
                })
            }));
        }
        held
    }

    /// The item with this id, if the worker can reach it.
    fn held_item(&self, worker: Worker, id: u64) -> Option<Held> {
        let at = self.worker_at(worker)?;
        if let Worker::Resident(npc) = worker {
            let gear = self.npc(npc).and_then(|npc| npc.gear.as_ref());
            if gear.is_some_and(|g| g.ids().any(|owned| owned == id)) {
                let item = self.cargo_item(id)?;
                return Some(Held {
                    id,
                    kind: item.kind,
                    carried: true,
                });
            }
        }
        let item = self.instance(id)?;
        let carried = match (worker, item.position) {
            (Worker::Survivor, None) => true,
            (Worker::Survivor, Some(p)) if self.can_access_items(p) => false,
            (Worker::Resident(_), Some(p)) if distance(at, p) <= 1 => false,
            _ => return None,
        };
        Some(Held {
            id,
            kind: item.kind,
            carried,
        })
    }

    /// The level of a quality of BN. None without the data of recipes.
    fn quality_level(&self, kind: Item, quality: &str) -> Option<i16> {
        let recipes = self.map.catalog().recipe_catalog().ok()?;
        recipes.quality(self.item_id(kind), quality)
    }

    fn fits(&self, kind: Item, tools: &[Tool]) -> bool {
        tools.iter().any(|tool| match *tool {
            Tool::Quality(quality, level) => self
                .quality_level(kind, quality)
                .is_some_and(|own| own >= level),
            Tool::Action(action) => self.item_definition(kind).is_some_and(|item| {
                item.use_actions.contains(action)
                    || item.uses.values().any(|used| used.action == action)
            }),
            Tool::Item(id) => self.item_id(kind) == id,
        })
    }

    /// The fake items of the implants, as BN's `crafting_inventory` holds
    /// them: a switched implant gives its item only while it runs.
    fn implant_tools(&self, worker: Worker) -> impl Iterator<Item = &str> + '_ {
        self.installed_bionics()
            .filter(move |(b, _)| {
                worker == Worker::Survivor
                    && (!b.flags.contains("BIONIC_TOGGLED") || self.bionic_active(&b.id))
            })
            .filter_map(|(b, _)| b.fake_item.as_deref())
    }

    /// The level of a quality among the implants.
    pub(in crate::world) fn implant_quality(&self, worker: Worker, quality: &str) -> Option<i16> {
        let recipes = self.map.catalog().recipe_catalog().ok()?;
        self.implant_tools(worker)
            .filter_map(|item| recipes.quality(item, quality))
            .max()
    }

    /// Whether an implant has a needed quality. It is no physical item, so
    /// [`Order::tool`] stays empty, and it cannot serve [`Tool::Action`] or
    /// [`Tool::Item`].
    fn implant_fits(&self, worker: Worker, tools: &[Tool]) -> bool {
        tools.iter().any(|tool| match *tool {
            Tool::Quality(quality, level) => self
                .implant_quality(worker, quality)
                .is_some_and(|own| own >= level),
            Tool::Action(_) | Tool::Item(_) => false,
        })
    }

    /// Whether the chosen item of the work is still a tool for it.
    fn item_serves(&self, job: &Job, order: &Order) -> bool {
        order
            .tool
            .and_then(|id| self.held_item(order.worker, id))
            .is_some_and(|item| self.fits(item.kind, job.tools))
    }

    /// Keep the chosen item while it serves. Else leave the work to an
    /// implant, or choose an item if none was named, as BN does not save the
    /// tool of every activity.
    fn choose_tool(&self, job: &Job, order: &mut Order) {
        if job.tools.is_empty() || self.item_serves(job, order) {
            return;
        }
        if self.implant_fits(order.worker, job.tools) {
            order.tool = None;
        } else if order.tool.is_none() {
            order.tool = self.tools_for(job, order).first().copied();
        }
    }

    /// One item of each kind that will do: the tool of the paused work for
    /// the same target and choice, then a carried one, then the lowest id.
    fn tools_for(&self, job: &Job, order: &Order) -> Vec<u64> {
        let kept = self
            .current_work()
            .filter(|work| work.zone == self.active_zone() && work.continues(job.id, order))
            .and_then(|work| work.order.tool);
        let mut held = self.held_items(order.worker);
        held.retain(|item| self.fits(item.kind, job.tools));
        held.sort_by_key(|item| (Some(item.id) != kept, !item.carried, item.id));
        let mut kinds = std::collections::BTreeSet::new();
        held.retain(|item| kinds.insert(self.item_id(item.kind)));
        held.iter().map(|item| item.id).collect()
    }

    fn target_in_reach(&self, worker: Worker, target: &Target) -> bool {
        let Some(at) = self.worker_at(worker) else {
            return false;
        };
        match *target {
            Target::Square(p) => distance(at, p) <= 1 && self.map.at(p).is_some(),
            Target::Neighbor(dir) => {
                worker == Worker::Survivor && self.neighbor_interior(dir).is_some()
            }
            Target::Item(id) => self.held_item(worker, id).is_some(),
            Target::Corpse(slot) => match worker {
                Worker::Survivor => self.reachable_body(slot).is_ok(),
                Worker::Resident(_) => self
                    .corpses()
                    .any(|c| c.slot == slot && distance(at, c.position) <= 1),
            },
            Target::Here => true,
        }
    }

    /// Why the work cannot go on now.
    fn blocked(&self, job: &Job, work: &Work) -> Option<Words> {
        let worker = work.order.worker;
        if !self.target_in_reach(worker, &work.order.target) {
            return Some(out_of_reach());
        }
        if !job.tools.is_empty()
            && !self.item_serves(job, &work.order)
            && !self.implant_fits(worker, job.tools)
        {
            return Some(tool_gone());
        }
        (job.ready)(self, work).err()
    }

    pub(super) fn offers(&self, worker: Worker, target: &Target) -> Vec<Offer> {
        if !self.jobs_enabled() || !self.target_in_reach(worker, target) {
            return Vec::new();
        }
        let mut offers = Vec::new();
        for job in all().filter(|job| self.in_wave(job.wave)) {
            if matches!(target, Target::Neighbor(_)) && !neighbor_job(job) {
                continue;
            }
            for choice in (job.choices)(self, worker, target) {
                let Choice { pick, label, ask } = choice;
                let order = Order {
                    worker,
                    target: target.clone(),
                    pick,
                    tool: None,
                    answer: Answer::None,
                };
                let tools = if job.tools.is_empty() {
                    Vec::new()
                } else {
                    self.tools_for(job, &order)
                };
                let line = |tool, plan| Offer {
                    job,
                    order: Order {
                        tool,
                        ..order.clone()
                    },
                    label: label.clone(),
                    ask: ask.clone(),
                    plan,
                };
                let plan = |tool| {
                    let order = Order {
                        tool,
                        ..order.clone()
                    };
                    (job.plan)(self, &order)
                };
                if job.tools.is_empty() {
                    offers.push(line(None, plan(None)));
                } else if tools.is_empty() && !self.implant_fits(worker, job.tools) {
                    offers.push(line(None, Err(no_tool())));
                } else if tools.is_empty() {
                    offers.push(line(None, plan(None)));
                } else {
                    offers.extend(tools.iter().map(|&id| line(Some(id), plan(Some(id)))));
                    // Examining a lock can prefer the integrated toolset over
                    // a bar on the ground. Replay must find that same row in
                    // nearby work. Keep older campaigns' tool lists intact.
                    if job.id == "pry"
                        && self.scenario_origin().is_some()
                        && self.bionic_active("bio_tools")
                        && self.implant_fits(worker, job.tools)
                    {
                        offers.push(line(None, plan(None)));
                    }
                }
            }
        }
        offers
    }

    pub(super) fn offers_nearby(&self) -> Vec<Offer> {
        if !self.jobs_enabled() || self.hp == 0 {
            return Vec::new();
        }
        let here = self.player;
        let squares = std::iter::once(here)
            .chain(Direction::ALL.into_iter().filter_map(|d| here.neighbor(d)))
            .map(Target::Square);
        let items = self
            .held_items(Worker::Survivor)
            .into_iter()
            .map(|item| Target::Item(item.id));
        let mut bodies: Vec<usize> = self.corpses().map(|c| c.slot).collect();
        bodies.sort_unstable();
        squares
            .chain(items)
            .chain(bodies.into_iter().map(Target::Corpse))
            .chain([Target::Here])
            .chain(
                Direction::ALL
                    .into_iter()
                    .filter_map(|dir| self.neighbor_interior(dir).map(|_| Target::Neighbor(dir))),
            )
            .flat_map(|target| self.offers(Worker::Survivor, &target))
            .collect()
    }

    /// BN moves of work in 100 moves of world time, at most once for each 100
    /// moves of work. A pause keeps it until the clock has gone on.
    pub(in crate::world) fn work_rate(&self, job: &Job, work: &Work) -> u32 {
        if let Some(beat) = work.beat.filter(|beat| beat.at == self.elapsed_moves) {
            return beat.rate;
        }
        match (job.pace)(self, work) {
            Pace::Worker(percent) => {
                let speed = u64::from(self.worker_speed(work.order.worker));
                u32::try_from(speed * u64::from(percent) / 100).unwrap_or(pace::MOST)
            }
            Pace::Fixed(rate) => rate,
        }
        .clamp(1, pace::MOST)
    }

    /// World moves until the rest of this stretch is done at the present pace.
    pub(in crate::world) fn stretch_time(&self, job: &Job, work: &Work) -> u32 {
        pace::need(work.remaining(), work.part, self.work_rate(job, work))
    }

    /// BN's `activity_speed` for one of its activities and a worker. Fixed,
    /// because the speed of the worker is already in the number.
    pub(super) fn bn_pace(&self, activity: &str, worker: Worker) -> Pace {
        self.benched_pace(activity, worker, None)
    }

    /// [`Self::bn_pace`] for work on something of this mass and volume, which
    /// a workbench in reach may carry better than the hands.
    pub(in crate::world) fn benched_pace(
        &self,
        activity: &str,
        worker: Worker,
        bulk: Option<(u64, u64)>,
    ) -> Pace {
        let Some(rule) = self.map.catalog().activity_rule(activity) else {
            return Pace::Worker(100);
        };
        let Some(rule) = rule.pace.as_ref().filter(|_| !rule.special) else {
            return Pace::Fixed(100);
        };
        let resident = match worker {
            Worker::Resident(id) => self.npc(id).map(|npc| (id, npc.strength)),
            Worker::Survivor => None,
        };
        let survivor = resident.is_none();
        let held = self.held_items(worker);
        let body = self.spell_survivor();
        let stat = |stat: Stat| -> i32 {
            if let Some((id, strength)) = resident {
                // Residents have only strength. The rest is BN's average.
                return match stat {
                    Stat::Strength => i32::from(strength) + i32::from(self.companion_bonuses(id).1),
                    _ => 8,
                };
            }
            i32::from(match stat {
                Stat::Strength => body.map_or(8, |s| s.strength),
                Stat::Dexterity => body.map_or(8, |s| s.dexterity),
                Stat::Intelligence => {
                    self.effective_intelligence(self.training().map_or(8, |t| t.stats.intelligence))
                }
                Stat::Perception => self.perception(),
            })
        };
        let resident_id = resident.map(|(id, _)| id);
        let skill = |id: &str| match resident_id {
            None => i32::from(self.skill(id)),
            Some(npc) if self.in_wave(gates::NPC_WORK) => i32::from(self.resident_skill(npc, id)),
            Some(_) => 0,
        };
        let quality = |id: &str| {
            held.iter()
                .filter_map(|item| self.quality_level(item.kind, id))
                .chain(self.implant_quality(worker, id))
                .max()
                .map_or(0, |level| i32::from(level).max(0))
        };
        let morale = self.training().map_or(0, |t| t.effective_morale());
        let needs_light = rule.light && survivor;
        let bench = bulk.map_or(1., |(mass, volume)| self.best_bench(mass, volume));
        let (assistants, speech) =
            if survivor && self.in_wave(gates::ITEMS_WORK_HELPERS) && rule.max_assistants > 0 {
                (
                    self.work_helpers(rule.max_assistants).len() as u32,
                    i32::from(self.skill("speech")),
                )
            } else {
                (0, 0)
            };
        Pace::Fixed(pace::rate(
            rule,
            &pace::Hand {
                bench,
                speed: self.worker_speed(worker),
                vision: if needs_light { self.fine_vision() } else { 1. },
                morale: if survivor { i32::from(morale) } else { 0 },
                assistants,
                speech,
                stat: &stat,
                skill: &skill,
                quality: &quality,
            },
        ))
    }

    fn may_command(&self, budget: u32) -> Result<()> {
        ensure!(
            self.in_wave(gates::F_SITE_WORK),
            "this game has no jobs yet"
        );
        ensure!(self.hp > 0, "the survivor is dead");
        ensure!(budget > 0, "work needs time");
        Ok(())
    }

    fn check_answer(ask: &Ask, answer: &Answer) -> Result<()> {
        let fits = match (ask, answer) {
            (Ask::Nothing, Answer::None) => true,
            (Ask::Text { limit, .. }, Answer::Text(text)) => text.len() <= (*limit).min(MOST_TEXT),
            (Ask::Amount { most }, Answer::Amount(n)) => (1..=*most).contains(n),
            _ => false,
        };
        ensure!(fits, "the answer does not fit the question");
        Ok(())
    }

    /// The line of the menu that an order names.
    fn choice(&self, job: &Job, order: &Order) -> Result<Choice> {
        (job.choices)(self, order.worker, &order.target)
            .into_iter()
            .find(|choice| choice.pick == order.pick)
            .context("the job has no such choice here")
    }

    pub(super) fn start_job(&mut self, job: &str, order: Order, budget: u32) -> Result<WorkReport> {
        self.may_command(budget)?;
        let job = open_job(self, job)?;
        ensure!(
            !matches!(order.target, Target::Neighbor(_)) || neighbor_job(job),
            "invalid work on a neighboring square"
        );
        ensure!(
            order.worker == Worker::Survivor,
            "a resident works through carry_on"
        );
        ensure!(order.pick.len() <= MOST_PICK, "choice too long");
        ensure!(
            match &order.answer {
                Answer::None => true,
                Answer::Text(text) => text.len() <= MOST_TEXT,
                Answer::Amount(amount) => *amount > 0,
            },
            "impossible answer"
        );
        let paused = self
            .current_work()
            .filter(|w| w.zone == self.active_zone() && w.continues(job.id, &order))
            // Work that starts again does so also with another tool.
            .filter(|w| {
                job.interruption != Interruption::Restart
                    || order.tool.map_or(true, |tool| w.order.tool == Some(tool))
            });
        if let Some(paused) = paused {
            let mut work = paused.clone();
            if let Some(tool) = order.tool {
                let usable = self
                    .held_item(order.worker, tool)
                    .is_some_and(|item| self.fits(item.kind, job.tools));
                if !usable {
                    return Err(refusal(tool_gone()));
                }
                work.order.tool = Some(tool);
            }
            if work.order.answer == Answer::None && order.answer != Answer::None {
                let choice = self.choice(job, &order)?;
                Self::check_answer(&choice.ask, &order.answer)?;
                work.order.answer = order.answer;
            }
            return self.run_command(job, work, budget, false);
        }
        if !self.target_in_reach(order.worker, &order.target) {
            return Err(refusal(out_of_reach()));
        }
        let usable = match order.tool {
            Some(tool) => self
                .held_item(order.worker, tool)
                .is_some_and(|item| self.fits(item.kind, job.tools)),
            None => job.tools.is_empty() || self.implant_fits(order.worker, job.tools),
        };
        if !usable {
            return Err(refusal(no_tool()));
        }
        let choice = self.choice(job, &order)?;
        let plan: Plan = (job.plan)(self, &order).map_err(refusal)?;
        Self::check_answer(&choice.ask, &order.answer)?;
        let work = Work::new(self, job, order, &plan);
        self.run_command(job, work, budget, true)
    }

    pub(super) fn continue_job(&mut self, budget: u32) -> Result<WorkReport> {
        self.may_command(budget)?;
        let work = self.current_work().context("no work in progress")?.clone();
        let job = open_job(self, &work.job)?;
        ensure!(
            work.zone == self.active_zone(),
            "the work is on another floor"
        );
        self.run_command(job, work, budget, false)
    }

    pub(super) fn resume_job(&mut self, work: Work, budget: u32) -> Result<WorkReport> {
        self.may_command(budget)?;
        let job = self.check_work(&work)?;
        ensure!(
            work.zone == self.active_zone(),
            "the work is on another floor"
        );
        self.run_command(job, work, budget, false)
    }

    /// Refuse a record that play cannot have written.
    fn check_work(&self, work: &Work) -> Result<&'static Job> {
        let job = open_job(self, &work.job)?;
        let order = &work.order;
        ensure!(order.worker == Worker::Survivor, "a resident's work");
        ensure!(!work.counted, "the dice of a resident's job");
        ensure!(self.hp > 0, "the work of a dead survivor");
        let map = self
            .zone_map(&work.zone)
            .context("work on an unknown floor")?;
        ensure!(work.worked <= work.total, "more work done than there is");
        ensure!(work.started <= self.elapsed_moves, "work from the future");
        ensure!(
            work.part < 100 && (work.part == 0 || work.worked < work.total),
            "impossible part of a move"
        );
        if let Some(beat) = work.beat {
            ensure!(
                (1..=pace::MOST).contains(&beat.rate) && beat.at <= self.elapsed_moves,
                "impossible pace"
            );
        }
        let known = |id: u64| (1..=self.items.last_id).contains(&id);
        ensure!(
            order
                .tool
                .map_or(true, |id| !job.tools.is_empty() && known(id)),
            "unexpected tool"
        );
        match order.target {
            Target::Square(p) => ensure!(map.at(p).is_some(), "work outside the map"),
            Target::Neighbor(_) => ensure!(
                self.scenario_origin().is_some() && neighbor_job(job),
                "invalid work on a neighboring square"
            ),
            Target::Item(id) => ensure!(known(id), "work on an unknown item"),
            Target::Corpse(_) | Target::Here => {}
        }
        ensure!(order.pick.len() <= MOST_PICK, "choice too long");
        ensure!(
            match &order.answer {
                Answer::None => true,
                Answer::Text(text) => text.len() <= MOST_TEXT,
                Answer::Amount(amount) => *amount > 0,
            },
            "impossible answer"
        );
        (job.check)(self, work)?;
        Ok(job)
    }

    /// Run the work of the survivor on a copy of the world. An error leaves
    /// this world as it was.
    fn run_command(
        &mut self,
        job: &'static Job,
        mut work: Work,
        budget: u32,
        fresh: bool,
    ) -> Result<WorkReport> {
        // Other work that is paused. BN keeps it in its backlog while this
        // one is done, but not work that it cannot resume.
        let paused = self
            .current_work()
            .filter(|old| old.zone != work.zone || !old.continues(&work.job, &work.order))
            .filter(|old| Job::named(&old.job).is_some() && !restarts(old))
            .cloned();
        let held = self.features.work.as_ref().and_then(|r| r.held.clone());
        let mut trial = self.clone();
        trial.take_work();
        // The report of harm covers this command.
        trial.clear_action_feedback();
        let mut report = WorkReport {
            moves: 0,
            said: Vec::new(),
            end: WorkEnd::Finished,
        };
        let watch = trial.watch();
        if fresh {
            if work.total == 0 {
                trial.count_dice(&mut work);
            }
            (job.start)(&mut trial, &mut work)?;
        }
        let ending = if trial.hp == 0 || work.zone != trial.active_zone() {
            Ending::dropped(WorkEnd::Disturbed)
        } else if job.interruption != Interruption::Ignore && trial.hurt_since(watch) {
            Ending::disturbed()
        } else {
            trial.run_job(job, &mut work, budget, &mut report)?
        };
        report.end = ending.end.clone();
        // The newer one first. A record that no save could load any more is
        // given up.
        let mut older = [paused, held]
            .into_iter()
            .flatten()
            .filter(|old| trial.check_work(old).is_ok())
            .collect::<Vec<_>>()
            .into_iter();
        if ending.keep && trial.hp > 0 && trial.check_work(&work).is_ok() {
            let done = work.remaining() == 0;
            let record = trial.record_mut();
            record.held = older.next().filter(|_| done);
            record.work = Some(work);
        } else if ending.end == WorkEnd::Finished && trial.hp > 0 {
            if let Some(old) = older.next() {
                let done = old.remaining() == 0;
                let record = trial.record_mut();
                record.held = older.next().filter(|_| done);
                record.work = Some(old);
            }
        }
        trial.reset_aim();
        trial.running = false;
        *self = trial;
        Ok(report)
    }

    /// The enemies that BN `game::mon_info` counts as seen.
    pub(in crate::world) fn enemies_seen(&self, sees: impl Fn(&Monster<'_>) -> bool) -> usize {
        let zone = self.active_zone();
        let monsters = self.zombies.iter().filter(|m| {
            matches!(
                self.monster_attitude(m),
                MonsterAttitude::Attack | MonsterAttitude::Follow
            ) && sees(m)
        });
        let residents = self
            .npcs()
            .filter(|n| n.alive() && n.hostile && n.zone == zone && self.can_see(n.position));
        monsters.count() + residents.count()
    }

    fn watch(&self) -> Watch {
        Watch {
            enemies: self.enemies_seen(|m| self.can_see(m.position)),
            pain: self.perceived_pain(),
            hp: self.hp,
        }
    }

    /// A wound or BN's two points of new pain.
    fn hurt_since(&self, before: Watch) -> bool {
        self.hp < before.hp || self.perceived_pain() >= before.pain.saturating_add(2)
    }

    /// The loop of the survivor: a step of the clock, the work of that step,
    /// its turns, the dangers and at last the effect.
    fn run_job(
        &mut self,
        job: &'static Job,
        work: &mut Work,
        mut budget: u32,
        report: &mut WorkReport,
    ) -> Result<Ending> {
        let mut harm = (0_u32, 0_u32);
        let mut idle = 0;
        let mut seen = self.watch().enemies;
        self.choose_tool(job, &mut work.order);
        let ending = loop {
            if let Some(words) = self.blocked(job, work) {
                break Ending::kept(WorkEnd::Stopped(words));
            }
            // Whether a danger arose during the last step.
            let mut calm = true;
            if work.worked < work.total {
                if budget == 0 {
                    break Ending::kept(WorkEnd::Spent);
                }
                let before = self.watch();
                let rate = self.work_rate(job, work);
                let next = (work.worked / 100 + 1).saturating_mul(100).min(work.total);
                let to_second =
                    MOVES_PER_TURN - (self.elapsed_moves % u64::from(MOVES_PER_TURN)) as u32;
                let step = pace::need(next - work.worked, work.part, rate)
                    .min(budget)
                    .min(to_second);
                // The step clears the report of harm, so keep what it says.
                harm.0 = harm.0.saturating_add(u32::from(self.damage_taken));
                harm.1 = harm.1.saturating_add(u32::from(self.blocked_damage));
                let start = self.elapsed_moves;
                calm = if matches!(job.id, "fish" | "wash_self") {
                    self.restful(|w| w.advance_guided_activity(step, |_| true))?
                } else {
                    self.advance_guided_activity(step, |_| true)?
                };
                let elapsed = u32::try_from(self.elapsed_moves - start).unwrap_or(u32::MAX);
                report.moves = report.moves.saturating_add(elapsed);
                // A fall from a mount takes more time than asked, and none of
                // that is work.
                let passed = elapsed.min(step);
                budget -= passed;
                let (gained, part) = pace::gain(work.part, passed, rate);
                let old = work.worked;
                work.worked = old.saturating_add(gained).min(work.total);
                work.part = if work.worked < work.total { part } else { 0 };
                let crossed = work.worked / 100 > old / 100;
                work.beat = (!crossed && work.worked < work.total).then_some(Beat {
                    at: self.elapsed_moves,
                    rate,
                });
                if self.hp == 0 || work.zone != self.active_zone() {
                    break Ending::dropped(WorkEnd::Disturbed);
                }
                let end = self.turns(job, work, old)?;
                if self.hp == 0 || work.zone != self.active_zone() {
                    break Ending::dropped(WorkEnd::Disturbed);
                }
                if let Some(ending) = end {
                    break ending;
                }
                let now = self.watch().enemies;
                calm &= now <= seen && !self.hurt_since(before);
                seen = now;
                if work.worked < work.total {
                    if self.passed_out() || !calm && job.interruption != Interruption::Ignore {
                        break Ending::disturbed();
                    }
                    // A step without time cannot go on for ever.
                    if passed == 0 {
                        break Ending::disturbed();
                    }
                    continue;
                }
                // The work is done. Only the loss of its means stops it now.
                if self.passed_out() {
                    break Ending::disturbed();
                }
                if let Some(words) = self.blocked(job, work) {
                    break Ending::kept(WorkEnd::Stopped(words));
                }
                idle = 0;
            }
            let before = self.watch();
            let start = self.elapsed_moves;
            let finish = (job.finish)(self, work)?;
            // A climb or a leap spends its time here and not as work.
            let elapsed = u32::try_from(self.elapsed_moves - start).unwrap_or(u32::MAX);
            report.moves = report.moves.saturating_add(elapsed);
            report.said.extend(finish.said);
            if self.hp == 0 {
                break Ending::dropped(WorkEnd::Disturbed);
            }
            let Some(moves) = finish.next else {
                break Ending::dropped(WorkEnd::Finished);
            };
            if work.zone != self.active_zone() {
                break Ending::dropped(WorkEnd::Disturbed);
            }
            (work.total, work.worked, work.part, work.beat) = (moves, 0, 0, None);
            idle += 1;
            ensure!(idle <= IDLE_STRETCHES, "the job {} never ends", job.id);
            if job.interruption != Interruption::Ignore && (!calm || self.hurt_since(before)) {
                break Ending::disturbed();
            }
        };
        let add = |last: u16, before: u32| {
            u16::try_from(before.saturating_add(last.into())).unwrap_or(u16::MAX)
        };
        self.damage_taken = add(self.damage_taken, harm.0);
        self.blocked_damage = add(self.blocked_damage, harm.1);
        Ok(ending)
    }

    /// [`Job::turn`] for each 100 moves of work that are now done. The end
    /// of the command if the job stops.
    fn turns(&mut self, job: &Job, work: &mut Work, old: u32) -> Result<Option<Ending>> {
        for hundred in old / 100 + 1..=work.worked / 100 {
            match (job.turn)(self, work)? {
                Flow::Go => {}
                Flow::Stop(words) => {
                    // Work beyond this point is not kept.
                    (work.worked, work.part, work.beat) = (hundred * 100, 0, None);
                    return Ok(Some(Ending::kept(WorkEnd::Stopped(words))));
                }
                Flow::Cancel(words) => {
                    return Ok(Some(Ending::dropped(WorkEnd::Stopped(words))));
                }
                Flow::Done => {
                    (work.worked, work.part, work.beat) = (work.total, 0, None);
                    break;
                }
            }
            if self.hp == 0 {
                break;
            }
        }
        Ok(None)
    }

    pub(super) fn carry_job(&mut self, work: &mut Work, mut budget: u32) -> Result<WorkReport> {
        ensure!(
            self.in_wave(gates::F_SITE_WORK) && budget > 0,
            "this game has no jobs yet or no time for them"
        );
        let job = open_job(self, &work.job)?;
        let Worker::Resident(id) = work.order.worker else {
            bail!("the survivor works through start_work");
        };
        ensure!(
            self.worker_at(Worker::Resident(id)).is_some() && work.zone == self.active_zone(),
            "the resident cannot work here"
        );
        let mut trial = self.clone();
        let mut next = work.clone();
        let mut report = WorkReport {
            moves: 0,
            said: Vec::new(),
            end: WorkEnd::Finished,
        };
        trial.choose_tool(job, &mut next.order);
        if !next.counted && trial.blocked(job, &next).is_none() {
            trial.count_dice(&mut next);
            next.counted = true;
        }
        let mut idle = 0;
        report.end = loop {
            if let Some(words) = trial.blocked(job, &next) {
                break WorkEnd::Stopped(words);
            }
            if next.worked < next.total {
                if budget == 0 {
                    break WorkEnd::Spent;
                }
                let rate = trial.work_rate(job, &next);
                let target = (next.worked / 100 + 1).saturating_mul(100).min(next.total);
                let step = pace::need(target - next.worked, next.part, rate).min(budget);
                budget -= step;
                report.moves = report.moves.saturating_add(step);
                let (gained, part) = pace::gain(next.part, step, rate);
                let old = next.worked;
                next.worked = old.saturating_add(gained).min(next.total);
                next.part = if next.worked < next.total { part } else { 0 };
                let crossed = next.worked / 100 > old / 100;
                next.beat = (!crossed && next.worked < next.total).then_some(Beat {
                    at: trial.elapsed_moves,
                    rate,
                });
                if let Some(ending) = trial.turns(job, &mut next, old)? {
                    break ending.end;
                }
                idle = 0;
                continue;
            }
            let finish = (job.finish)(&mut trial, &mut next)?;
            report.said.extend(finish.said);
            let Some(moves) = finish.next else {
                break WorkEnd::Finished;
            };
            (next.total, next.worked, next.part, next.beat) = (moves, 0, 0, None);
            idle += 1;
            ensure!(idle <= IDLE_STRETCHES, "the job {} never ends", job.id);
        };
        *self = trial;
        *work = next;
        Ok(report)
    }
}

#[cfg(test)]
pub(super) mod tests;
