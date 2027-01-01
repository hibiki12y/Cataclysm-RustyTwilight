//! Jobs that take time: the shape of one entry, the record of a job in
//! progress and the calls that every client and every other rule uses.
//!
//! To add a job, write a `const` [`Job`] in the file of its rule and one row
//! in a table: `worksite::JOBS` for a neighbouring square,
//! `settlement::examine::JOBS` for furniture, `work::table::JOBS` for an
//! item, a body or the worker alone. The menu, the clock, the save and the
//! resumption then know it, and no client file changes. A table can only name a
//! constant that this module can see. For a rule in a private module, such as
//! `items::crafting`, write `pub(in crate::world)` before the constant and
//! before each `mod` on the way to it.
//!
//! A device that goes on by itself, like a kiln, is not a job. A job without
//! duration lights it, and its own subsystem keeps the time.
//!
//! Git merges the three table files by keeping the lines of both branches. A
//! row is one line, and all other code belongs in another file.
//!
//! The work of the survivor is one record in the save. `engine` moves the
//! clock: a step ends at each 100 moves of work, at each second of the world
//! and when the time of the command is over. A wound, new pain, a new enemy in
//! view or one that is near ends the command ([`Interruption`]).
//!
//! For the pace of a BN activity write
//! `pace: |world, work| world.activity_pace("ACT_DIG", work.order.worker)`.
//! Add fields to these types only with a default, because the entries of many
//! rules end in `..Job::PLAIN`, `..Plan::default()` or `..Finish::default()`.

mod burrow;
mod communion;
mod devices;
pub(super) mod engine;
pub(in crate::world) mod helpers;
mod pace;
mod table;
#[cfg(test)]
mod tests;

use anyhow::{ensure, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{settlement::examine, worksite, World};
use crate::{fingerprint::Fingerprint, gates, random::Random, Point};

/// Every table, in the order of the menu.
const TABLES: &[&[&Job]] = &[worksite::JOBS, examine::JOBS, table::JOBS];

/// One kind of work. Only the functions at the end know its rule. They check
/// and change the world, and the engine alone moves the clock. An error undoes
/// the whole command.
#[derive(Clone, Copy, Debug)]
pub struct Job {
    /// Saves name it, so it can never change.
    pub id: &'static str,
    /// The gate of the package in `world::gates`. Jobs came with wave 3, so
    /// every entry sets it.
    pub wave: u16,
    /// Korean and English.
    pub name: (&'static str, &'static str),
    /// The activities of BN that are this job, for one that a BN save has in
    /// progress. An activity belongs to one job at most.
    pub activities: &'static [Activity],
    /// Any one of these will do. The engine offers each kind in reach, and
    /// refuses the job if there is none. Empty means bare hands. What a job
    /// needs besides this one tool is up to `plan` and `ready`.
    pub tools: &'static [Tool],
    pub interruption: Interruption,
    /// What can be chosen for this target. Empty when the job has nothing to
    /// do with it. A choice that is impossible now still belongs here.
    pub choices: fn(&World<'_>, Worker, &Target) -> Vec<Choice>,
    /// The condition and the time, or the reason to refuse. The menu calls it
    /// with [`Answer::None`] while the player has not been asked.
    pub plan: fn(&World<'_>, &Order) -> Result<Plan, Words>,
    /// Runs once and takes what is paid in advance. A resumed job does not
    /// come here again.
    pub start: fn(&mut World<'_>, &mut Work) -> Result<()>,
    /// Whether the work can go on, asked before each stretch of it. The engine
    /// has checked that the worker lives and has target and tool in reach.
    pub ready: fn(&World<'_>, &Work) -> Result<(), Words>,
    /// How fast the work goes now, asked before each 100 moves of it.
    pub pace: fn(&World<'_>, &Work) -> Pace,
    /// Runs after each full 100 moves of work, wherever a pause divides them.
    /// That is not once per turn of world time: at another [`Job::pace`] than
    /// 100 it runs more or less often. A rule that BN times by the clock, like
    /// the noise of a pickaxe once a minute, must count by its pace. Fuel,
    /// charges, noise and effort of the work itself belong here. A last part
    /// below 100 has no turn, so [`Job::finish`] settles what is left of it.
    pub turn: fn(&mut World<'_>, &mut Work) -> Result<Flow>,
    /// The effect, after the last move of the work.
    pub finish: fn(&mut World<'_>, &mut Work) -> Result<Finish>,
    /// Refuse a saved record that this job cannot have written.
    pub check: fn(&World<'_>, &Work) -> Result<()>,
    /// The vehicle that a choice is about. Only the client can name it: the
    /// player may have given it a name, and models have translations.
    pub vehicle: fn(&Order) -> Option<u32>,
}

impl Job {
    /// The base of every entry: offered nowhere, without a tool, at once and
    /// without an effect.
    pub const PLAIN: Self = Self {
        id: "",
        wave: 0,
        name: ("", ""),
        activities: &[],
        tools: &[],
        interruption: Interruption::Resume,
        choices: |_, _, _| Vec::new(),
        plan: |_, _| Ok(Plan::default()),
        start: |_, _| Ok(()),
        ready: |_, _| Ok(()),
        pace: |_, _| Pace::Worker(100),
        turn: |_, _| Ok(Flow::Go),
        finish: |_, _| Ok(Finish::default()),
        check: |_, work| {
            ensure!(work.notes.is_null(), "unexpected notes of {}", work.job);
            Ok(())
        },
        vehicle: |_| None,
    };

    /// The entry that a save or a command names.
    pub fn named(id: &str) -> Option<&'static Self> {
        all().find(|job| job.id == id)
    }

    /// The entry for an activity of a BN save, and the way to read it.
    pub fn of_activity(id: &str) -> Option<(&'static Self, &'static Activity)> {
        all().find_map(|job| Some((job, job.activity(id)?)))
    }

    fn activity(&self, id: &str) -> Option<&'static Activity> {
        self.activities.iter().find(|activity| activity.id == id)
    }
}

fn all() -> impl Iterator<Item = &'static Job> {
    let rows = TABLES.iter().copied().flatten().copied();
    #[cfg(test)]
    let rows = rows.chain(engine::tests::samples().iter().copied());
    rows
}

/// An activity of BN that is a job here. Only the job knows what the fields of
/// the saved activity mean, so it reads them itself.
#[derive(Clone, Copy, Debug)]
pub struct Activity {
    /// The `ACT_` id.
    pub id: &'static str,
    /// The decision and the memory of the job, or why they cannot be read. The
    /// importer takes the time that is left from the activity itself.
    pub read: fn(&World<'_>, Worker, &SavedActivity<'_>) -> Result<Resumed>,
}

/// An activity as the importer hands it to its job.
pub struct SavedActivity<'a> {
    /// The object that `player_activity::serialize` wrote. Data of an actor is
    /// below `actor.actor_data`.
    pub row: &'a Value,
    /// The square of a position that BN declares as `tripoint_abs_ms`, such as
    /// `placement` and `coords`. None if it is not on the floor of the worker.
    pub absolute: &'a dyn Fn(&Value) -> Option<Point>,
    /// The square of a position that BN declares as `tripoint_bub_ms`. It
    /// counts from the corner of the loaded map of the save, as `location` of
    /// ACT_DIG and `target` of ACT_HACKSAW do. The JSON of both kinds looks the
    /// same, so look up the type in `activity_actor_definitions.h`. BN does not
    /// correct such a position when the map moves, so [`Job::ready`] must
    /// refuse a square without the target.
    pub bubble: &'a dyn Fn(&Value) -> Option<Point>,
    /// The physical id of a saved item reference, such as one in `targets`.
    pub item: &'a dyn Fn(&Value) -> Option<u64>,
}

/// What [`Work`] needs besides the time to go on with a BN activity.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Resumed {
    pub order: Order,
    /// [`Work::notes`].
    pub notes: Value,
}

/// How many moves of work fit in 100 moves of world time. Neither number may
/// be zero. Work that cannot go on is refused in [`Job::ready`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Pace {
    /// This percentage of the speed of the worker, for the activities with
    /// `speed` in the `complex_moves` of BN. Light, helpers and the like
    /// change the number.
    Worker(u32),
    /// This many at any speed, for all other activities. The number is 100 in
    /// BN, except for work that depends on light alone.
    Fixed(u32),
}

/// One way to have the right tool.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Tool {
    /// A quality of BN and its least level.
    Quality(&'static str, i16),
    /// An item with this `use_action`.
    Action(&'static str),
    /// This item id.
    Item(&'static str),
}

/// What an enemy in view, a wound or another disturbance does to a job. A
/// worker who dies always loses it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Interruption {
    /// It stops and keeps the time that is left.
    Resume,
    /// It stops and is lost as soon as time passes without it, as with
    /// `no_resume` in BN. To continue at once is BN's answer NO.
    Restart,
    /// It goes on.
    Ignore,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Worker {
    Survivor,
    /// The id of a resident.
    Resident(u32),
}

/// What the work is about, on the floor of the worker.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Target {
    /// The square of the worker or one next to it, with a vehicle part there.
    Square(Point),
    /// An adjacent square across a scenario boundary. It belongs to the
    /// parked map, so its coordinates must never index the active floor.
    Neighbor(crate::Direction),
    /// A physical item that is carried or in reach.
    Item(u64),
    /// The slot of a body in reach.
    Corpse(usize),
    /// The worker or the surroundings. Only such a job may walk about.
    Here,
}

/// One line that a job adds to the menu for a target.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Choice {
    /// Names the choice in the save, such as a BN id. Empty for the only one.
    pub pick: String,
    /// Follows the name of the job, for example what is made and its price.
    pub label: Option<Words>,
    pub ask: Ask,
}

/// What the player has to enter for a choice.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub enum Ask {
    #[default]
    Nothing,
    /// A text of at most this many bytes, and the present one.
    Text { limit: usize, now: String },
    /// A number from 1 to `most`: units, charges or cents.
    Amount { most: u64 },
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Answer {
    #[default]
    None,
    Text(String),
    Amount(u64),
}

/// Everything that was decided. An order for the same worker, target and pick
/// resumes a paused job, unless it has another answer: [`Work::continues`].
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Order {
    pub worker: Worker,
    pub target: Target,
    /// [`Choice::pick`].
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub pick: String,
    /// The physical id of the item that matched [`Job::tools`]. None also
    /// when an implant gives the needed quality.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool: Option<u64>,
    #[serde(default, skip_serializing_if = "no_answer")]
    pub answer: Answer,
}

fn no_answer(answer: &Answer) -> bool {
    *answer == Answer::None
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Plan {
    /// BN moves of work, see [`Job::pace`]. Zero is done at once.
    pub moves: u32,
    /// What it takes or gives, shown before the player decides.
    pub note: Option<Words>,
}

/// One line of the menu.
#[derive(Clone, Debug)]
pub struct Offer {
    pub job: &'static Job,
    pub order: Order,
    pub label: Option<Words>,
    pub ask: Ask,
    pub plan: Result<Plan, Words>,
}

impl Offer {
    /// The physical item named by a choice, if the job selects a particular
    /// copy for the player. Keep the id out of the saved order and row key.
    pub fn label_item(&self, world: &World<'_>) -> Option<u64> {
        if self.job.id != worksite::portal::CLOSE.id {
            return None;
        }
        let (id, _) = world.portal_bombs_of(&self.order.pick).next()?;
        world.fuse_burning(id).then_some(id)
    }

    /// A row id for a list. It depends on the job, the target, the choice and
    /// the tool alone, so a replay finds the line again. JSON clients read it
    /// without loss.
    pub fn row(&self) -> u64 {
        let mut hash = Fingerprint::new();
        let order = Order {
            answer: Answer::None,
            ..self.order.clone()
        };
        hash.record(&(self.job.id, order))
            .expect("an order is plain data");
        1 + (hash.finish() >> 16)
    }
}

/// A job in progress. It holds all that a save needs, so a rule may also keep
/// one for a resident or in a queue.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Work {
    /// [`Job::id`].
    pub job: String,
    pub order: Order,
    pub zone: String,
    /// BN moves of this stretch, and those that are done.
    pub total: u32,
    pub worked: u32,
    /// World time of the start.
    pub started: u64,
    /// The dice of this job. No other roll in the world shifts them.
    pub(crate) rolls: Random,
    /// What the job itself remembers. Another value than null needs a
    /// [`Job::check`] of its own.
    #[serde(default, skip_serializing_if = "Value::is_null")]
    pub notes: Value,
    /// Hundredths of a move of work that are done beyond `worked`.
    #[serde(default, skip_serializing_if = "no_part")]
    part: u8,
    /// The pace of the 100 moves of work that a pause divided.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    beat: Option<Beat>,
    /// [`World::carry_on`] has given the dice of this resident's job their
    /// count.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    counted: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Beat {
    /// The clock when the work paused. The pace is stale after it.
    at: u64,
    rate: u32,
}

fn no_part(part: &u8) -> bool {
    *part == 0
}

impl Work {
    /// A record at the start of the job. For one from a BN save, set `worked`
    /// and `notes` afterwards.
    ///
    /// The same order at the same moment gets the same dice, so the engine
    /// mixes a saved count into those of a job without duration and of a
    /// resident's job, for which the clock stands.
    pub fn new(world: &World<'_>, job: &Job, order: Order, plan: &Plan) -> Self {
        let mut hash = Fingerprint::new();
        hash.record(&(job.id, &order, world.elapsed_moves, world.combat))
            .expect("an order is plain data");
        Self {
            job: job.id.into(),
            order,
            zone: world.active_zone().into(),
            total: plan.moves,
            worked: 0,
            started: world.elapsed_moves,
            rolls: Random(hash.finish()),
            notes: Value::Null,
            part: 0,
            beat: None,
            counted: false,
        }
    }

    /// The record of a BN activity with `total` and `left` moves, as BN saves
    /// them: they can be negative, and `left` can exceed `total`. None if BN
    /// would give the activity up, with nothing left. Set [`Work::notes`]
    /// afterwards and go on with [`World::resume_work`].
    pub fn imported(
        world: &World<'_>,
        job: &Job,
        order: Order,
        total: i64,
        left: i64,
    ) -> Option<Self> {
        let left = u32::try_from(left.min(u32::MAX.into()))
            .ok()
            .filter(|&n| n > 0)?;
        let total = u32::try_from(total.clamp(0, u32::MAX.into())).ok()?;
        let total = total.max(left);
        let plan = Plan {
            moves: total,
            note: None,
        };
        let mut work = Self::new(world, job, order, &plan);
        work.worked = total - left;
        Some(work)
    }

    pub fn remaining(&self) -> u32 {
        self.total.saturating_sub(self.worked)
    }

    /// Whether `order` asks to go on with this work. The tool may be another
    /// one, because BN does not save the tool of every activity. An answer may
    /// be missing on either side, because the menu has not asked yet or the BN
    /// save does not have it, but a different text or amount is another job.
    /// The engine takes the tool of the new order and keeps the answer of the
    /// work, if it has one.
    pub fn continues(&self, job: &str, order: &Order) -> bool {
        let old = &self.order;
        self.job == job
            && (old.worker, &old.target, &old.pick) == (order.worker, &order.target, &order.pick)
            && (no_answer(&old.answer) || no_answer(&order.answer) || old.answer == order.answer)
    }
}

/// How a job goes on after a turn.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Flow {
    Go,
    /// BN `cancel_activity`: the job stops and its record is dropped.
    Cancel(Words),
    /// Pause and keep the rest, for example because the fuel ran out.
    Stop(Words),
    /// Nothing is left to do. Finish now.
    Done,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Finish {
    /// What happened, for the player.
    pub said: Vec<Words>,
    /// Moves of the next stretch of the same work, for example the next item
    /// of a pile. `Work::notes` tells what it is. None ends the job.
    pub next: Option<u32>,
}

/// What one command did.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WorkReport {
    /// World time that passed.
    pub moves: u32,
    pub said: Vec<Words>,
    pub end: WorkEnd,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum WorkEnd {
    Finished,
    /// The time of the command is over. The rest is kept.
    Spent,
    /// See [`Interruption`].
    Disturbed,
    /// The job cannot go on now. The rest is kept.
    Stopped(Words),
}

/// A short text in both languages. The rule writes it, so that a new job needs
/// no line in a client.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Words {
    pub ko: String,
    pub en: String,
}

impl Words {
    pub fn new(ko: impl Into<String>, en: impl Into<String>) -> Self {
        Self {
            ko: ko.into(),
            en: en.into(),
        }
    }
}

/// The English text, for logs. A client downcasts an error to [`Words`] to
/// show the language of the player.
impl std::fmt::Display for Words {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.write_str(&self.en)
    }
}

impl std::error::Error for Words {}

impl World<'_> {
    /// Whether this game has any job. The menu asks it before it opens.
    pub fn jobs_enabled(&self) -> bool {
        self.in_wave(gates::F_SITE_WORK) && all().any(|job| self.in_wave(job.wave))
    }

    /// Every line for one target, also the impossible ones with their reason.
    pub fn work_offers(&self, worker: Worker, target: &Target) -> Vec<Offer> {
        self.offers(worker, target)
    }

    /// The menu of the survivor: every target in reach, in a fixed order.
    pub fn nearby_offers(&self) -> Vec<Offer> {
        self.offers_nearby()
    }

    /// The job of the survivor that is in progress or paused.
    pub fn current_work(&self) -> Option<&Work> {
        self.features.work.as_ref()?.work.as_ref()
    }

    /// World moves that `work` still takes at the present pace, for a menu.
    /// None for an unknown job.
    pub fn work_time(&self, work: &Work) -> Option<u32> {
        let job = Job::named(&work.job)?;
        Some(if job.id == super::items::CUT_UP_ALL.id {
            self.salvage_batch_time(work)
        } else {
            self.stretch_time(job, work)
        })
    }

    /// The pace of a BN activity for [`Job::pace`]: its `complex_moves` with
    /// the speed, light, skills, stats, tools and morale of the worker, or 100
    /// at any speed without them.
    pub fn activity_pace(&self, activity: &str, worker: Worker) -> Pace {
        self.bn_pace(activity, worker)
    }

    /// Work for at most `budget` world moves. An order that the current work
    /// [`Work::continues`] resumes it, another one replaces it. Paused work
    /// that is not [`Interruption::Restart`] comes back when the other one is
    /// finished in the same command. Work that is done but waits, as for an
    /// answer, keeps it until it is finished. A refusal changes nothing.
    pub fn start_work(&mut self, job: &str, order: Order, budget: u32) -> Result<WorkReport> {
        self.start_job(job, order, budget)
    }

    /// Go on with the current work.
    pub fn continue_work(&mut self, budget: u32) -> Result<WorkReport> {
        self.continue_job(budget)
    }

    /// Go on with work that a queue or an import kept. It becomes the current
    /// one without another [`Job::start`].
    pub fn resume_work(&mut self, work: Work, budget: u32) -> Result<WorkReport> {
        self.resume_job(work, budget)
    }

    /// Give up the current work. The caller may keep it for later.
    pub fn cancel_work(&mut self) -> Option<Work> {
        self.take_work()
    }

    /// Work for at most `budget` world moves and leave the clock alone. For a
    /// resident, whose time the caller counts: [`WorkReport::moves`] is the
    /// part of the budget that was used. After [`WorkEnd::Finished`] the
    /// record is of no more use.
    pub fn carry_on(&mut self, work: &mut Work, budget: u32) -> Result<WorkReport> {
        self.carry_job(work, budget)
    }
}
