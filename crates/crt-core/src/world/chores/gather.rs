//! Zone work that gathers: butcher the corpses in a corpse zone, mine a mining
//! zone, fell and split trees, saw the logs of a wood zone and fish from a
//! fishing spot. The survivor walks to the nearest square with something to do
//! and runs the single action there, so that moves, pace, effort and products
//! are those of the single action. A square that cannot be worked is left out
//! and its reason is told once.
//! BN: `generic_multi_activity_handler` for `ACT_MULTIPLE_BUTCHER`,
//! `_MINE`, `_CHOP_TREES`, `_CHOP_PLANKS` and `_FISH`.

#[cfg(test)]
mod tests;

use std::collections::BTreeSet;

use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};

use super::{
    chebyshev,
    fetch::{Bring, Errand, Haul, Supply},
    multiple, told, Approach,
};
use crate::{
    crafting::{Component, Quality, Requirements},
    world::{
        gates,
        items::has_flag,
        work::{
            Answer, Ask, Choice, Finish, Flow, Job, Order, Pace, Plan, Target, Words, Work, Worker,
        },
        World,
    },
    Point,
};

/// BN `to_moves` of the times of `mine_activity`.
const PICK_MOVES: u32 = 180_000;
const PICK_PER_STRENGTH: u32 = 22_500;
const HAMMER_MOVES: u32 = 60_000;
const HAMMER_PER_STRENGTH: u32 = 7_500;
/// BN `MAX_STAT`.
const MAX_STAT: u32 = 20;
/// Saws take twenty minutes (BN `chop_plank_activity`).
const PLANK_MOVES: u32 = 120_000;
/// The ways a tree can fall, as the single action counts them.
const WAYS: u64 = 9;
/// BN `FINE_VISION_THRESHOLD`.
const FINE_VISION: f32 = 4.;
const MOST_REASONS: usize = 32;
const MOST_REASON: usize = 512;
const FETCH_LIMIT: u16 = 32;

#[derive(Clone, Copy, Eq, PartialEq)]
enum Kind {
    Butcher,
    Dissect,
    Mine,
    Trees,
    Planks,
    Fish,
}

impl Kind {
    const ALL: [Self; 6] = [
        Self::Butcher,
        Self::Dissect,
        Self::Mine,
        Self::Trees,
        Self::Planks,
        Self::Fish,
    ];

    fn zone(self) -> &'static str {
        match self {
            Self::Butcher | Self::Dissect => "LOOT_CORPSE",
            Self::Mine => "MINING",
            Self::Trees => "CHOP_TREES",
            Self::Planks => "LOOT_WOOD",
            Self::Fish => "FISHING_SPOT",
        }
    }

    /// The single actions that this work runs. Mining has its own.
    fn singles(self) -> &'static [&'static str] {
        match self {
            Self::Butcher => &["butcher_full"],
            Self::Dissect => &["dissect"],
            Self::Mine => &[],
            Self::Trees => &["chop_tree", "chop_logs"],
            Self::Planks => &["chop_planks"],
            Self::Fish => &["fish"],
        }
    }

    fn job(self) -> &'static Job {
        match self {
            Self::Butcher => &BUTCHER,
            Self::Dissect => &DISSECT,
            Self::Mine => &MINE,
            Self::Trees => &TREES,
            Self::Planks => &PLANKS,
            Self::Fish => &FISH,
        }
    }

    fn of(job: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.job().id == job)
    }
}

macro_rules! gather_job {
    ($id:literal, $kind:ident, $ko:literal, $en:literal) => {
        Job {
            id: $id,
            wave: gates::UI_MULTI_WORK_GATHER,
            name: ($ko, $en),
            choices: |world, worker, target| choices(world, worker, target, Kind::$kind),
            plan: |world, order| plan(world, order, Kind::$kind),
            start: |world, work| start(world, work, Kind::$kind),
            ready,
            pace,
            turn,
            finish: |world, work| finish(world, work, Kind::$kind),
            check: |world, work| check(world, work, Kind::$kind),
            ..Job::PLAIN
        }
    };
}

pub(in crate::world) const BUTCHER: Job = gather_job!(
    "multi_butcher",
    Butcher,
    "영역의 시체 해체",
    "Butcher corpses in zones"
);
pub(in crate::world) const DISSECT: Job = gather_job!(
    "multi_dissect",
    Dissect,
    "영역의 시체 해부",
    "Dissect corpses in zones"
);
pub(in crate::world) const MINE: Job =
    gather_job!("multi_mine", Mine, "채광 영역 파기", "Mine zones");
pub(in crate::world) const TREES: Job = gather_job!(
    "multi_chop_trees",
    Trees,
    "벌목 영역 나무 베기",
    "Chop trees in zones"
);
pub(in crate::world) const PLANKS: Job = gather_job!(
    "multi_chop_planks",
    Planks,
    "목재 영역 판자 켜기",
    "Chop planks in zones"
);
pub(in crate::world) const FISH: Job =
    gather_job!("multi_fish", Fish, "낚시 영역에서 낚시", "Fish in zones");

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum Deed {
    Step(Point),
    Open(Point),
    Held,
    Fetch(Haul),
    /// The single action at `at`, with its own record.
    Single {
        at: Point,
        work: Box<Work>,
    },
    /// BN `ACT_PICKAXE` or `ACT_JACKHAMMER`.
    Mine {
        at: Point,
        tool: u64,
        powered: bool,
        /// The minute of the last sound.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        heard: Option<u64>,
    },
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Gathering {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    goal: Option<Point>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    act: Option<Deed>,
    /// Squares where the work failed, so that it is not tried again.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    bad: Vec<Point>,
    /// Reasons that wait to be told, Korean and English.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    skipped: BTreeSet<(String, String)>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    reported: BTreeSet<(String, String)>,
    #[serde(default, skip_serializing_if = "is_zero")]
    done: u32,
    #[serde(default, skip_serializing_if = "is_zero_u16")]
    fetches: u16,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    run: bool,
}

fn is_zero(n: &u32) -> bool {
    *n == 0
}

fn is_zero_u16(n: &u16) -> bool {
    *n == 0
}

impl Gathering {
    fn skip(&mut self, why: Words) {
        if self.skipped.len() < MOST_REASONS {
            self.skipped.insert((why.ko, why.en));
        }
    }

    fn give_up(&mut self, at: Point) {
        if !self.bad.contains(&at) {
            self.bad.push(at);
        }
        self.goal = None;
    }

    fn lines(&mut self) -> Vec<Words> {
        std::mem::take(&mut self.skipped)
            .into_iter()
            .filter(|why| self.reported.len() < MOST_REASONS && self.reported.insert(why.clone()))
            .map(|(ko, en)| Words::new(ko, en))
            .collect()
    }
}

fn unreachable() -> Words {
    Words::new(
        "닿지 못하는 칸은 건너뛰었습니다.",
        "Skipped squares that cannot be reached.",
    )
}

fn no_tool(kind: Kind) -> Words {
    let (ko, en) = match kind {
        Kind::Butcher => (
            "해체 도구가 없어 건너뛰었습니다.",
            "Skipped corpses: no butchering tool.",
        ),
        Kind::Dissect => (
            "해부 도구가 없어 건너뛰었습니다.",
            "Skipped corpses: no dissecting tool.",
        ),
        Kind::Mine => (
            "채광 도구가 없어 건너뛰었습니다.",
            "Skipped rock: no digging tool.",
        ),
        Kind::Trees => ("도끼가 없어 건너뛰었습니다.", "Skipped trees: no axe."),
        Kind::Planks => ("도끼가 없어 건너뛰었습니다.", "Skipped logs: no axe."),
        Kind::Fish => (
            "낚싯대가 없어 건너뛰었습니다.",
            "Skipped water: no fishing rod.",
        ),
    };
    Words::new(ko, en)
}

fn too_dark() -> Words {
    Words::new(
        "여기서 일하기에는 너무 어둡다.",
        "It is too dark to work here.",
    )
}

impl World<'_> {
    /// The carried item with the most of `quality`, BN `best_quality_item`.
    fn best_quality(&self, worker: Worker, quality: &str) -> Option<u64> {
        let recipes = self.map().catalog().recipe_catalog().ok()?;
        self.gather_items(worker)
            .into_iter()
            .filter_map(|(id, kind)| {
                let level = recipes.quality(self.item_id(kind), quality)?;
                (level >= 1).then_some((level, std::cmp::Reverse(id)))
            })
            .max()
            .map(|(_, id)| id.0)
    }

    /// Everything the worker has, worn and wielded too.
    fn gather_items(&self, worker: Worker) -> Vec<(u64, crate::Item)> {
        match worker {
            Worker::Survivor => self
                .instances()
                .filter(|item| item.position.is_none())
                .map(|item| (item.id, item.kind))
                .collect(),
            Worker::Resident(_) => self.carried_by(worker),
        }
    }

    fn carried_rod(&self, worker: Worker) -> Option<u64> {
        self.gather_items(worker)
            .into_iter()
            .filter(|&(_, kind)| {
                self.item_definition(kind).is_some_and(|def| {
                    def.use_actions.contains("FISH_ROD")
                        || def.uses.values().any(|used| used.action == "FISH_ROD")
                })
            })
            .map(|(id, _)| id)
            .min()
    }

    /// The tool of BN's `mine_activity`: a charged jackhammer, else a pick.
    fn mining_tool(&self, worker: Worker) -> Option<(u64, bool)> {
        let carried = || {
            self.gather_items(worker)
                .into_iter()
                .filter_map(|(id, kind)| Some((id, self.item_definition(kind)?)))
        };
        let hammer = |def: &crate::catalog::ItemDefinition| {
            def.use_actions.contains("JACKHAMMER")
                || def.uses.values().any(|used| used.action == "JACKHAMMER")
        };
        let powered = carried()
            .filter(|(id, def)| {
                hammer(def)
                    && self
                        .power(*id)
                        .is_some_and(|(_, left)| left >= def.charges_per_use)
            })
            .map(|(id, _)| id)
            .min();
        if let Some(id) = powered {
            return Some((id, true));
        }
        carried()
            .filter(|(_, def)| def.flags.contains("DIG_TOOL") && !hammer(def))
            .map(|(id, _)| (id, false))
            .min()
    }

    /// The corpses on a square, small ones first as BN butchers them.
    fn bodies_on(&self, at: Point) -> Vec<(usize, u64)> {
        let mut bodies: Vec<(bool, usize, u64)> = self
            .corpses()
            .filter(|body| body.position == at)
            .map(|body| {
                let big = self
                    .map()
                    .catalog()
                    .monster_definition(&body.monster)
                    .is_some_and(|def| def.size_rank() >= 2);
                (big, body.slot, body.died_at)
            })
            .collect();
        bodies.sort_unstable();
        bodies
            .into_iter()
            .map(|(_, slot, died)| (slot, died))
            .collect()
    }

    fn logs_on(&self, at: Point) -> Option<u64> {
        self.instances()
            .filter(|item| item.position == Some(at) && self.item_id(item.kind) == "log")
            .filter(|item| self.foreign_item(item.id).is_none())
            .map(|item| item.id)
            .min()
    }

    /// Requirements for fetching the tool of `kind` from loot zones (`Bring::Hand`).
    fn tool_requirements(&self, kind: Kind) -> Requirements {
        let qual = |id: &str| Requirements {
            components: Vec::new(),
            tools: Vec::new(),
            qualities: vec![vec![Quality {
                id: id.into(),
                level: 1,
                amount: 1,
            }]],
        };
        match kind {
            Kind::Butcher => qual("BUTCHER"),
            Kind::Dissect => qual("CUT_FINE"),
            Kind::Trees | Kind::Planks => qual("AXE"),
            Kind::Fish => qual("FISHING"),
            Kind::Mine => {
                let mut tools = Vec::new();
                for def in self.map().catalog().item_definitions() {
                    let is_jackhammer = def.use_actions.contains("JACKHAMMER")
                        || def.uses.values().any(|used| used.action == "JACKHAMMER");
                    if is_jackhammer {
                        let count = i32::try_from(def.charges_per_use.max(1)).unwrap_or(i32::MAX);
                        tools.push(Component {
                            id: def.id.clone(),
                            count,
                            recoverable: false,
                        });
                    } else if def.flags.contains("DIG_TOOL") {
                        tools.push(Component {
                            id: def.id.clone(),
                            count: -1,
                            recoverable: false,
                        });
                    }
                }
                tools.sort_by(|a, b| a.id.cmp(&b.id));
                Requirements {
                    components: Vec::new(),
                    tools: vec![tools],
                    qualities: Vec::new(),
                }
            }
        }
    }

    fn tool_haul(&self, kind: Kind, worker: Worker) -> Option<Haul> {
        let stand = self.place_of(worker)?;
        let needs = self.tool_requirements(kind);
        match self.supply(&Errand {
            worker,
            needs: &needs,
            stand,
            bring: Bring::Hand,
        }) {
            Supply::Fetch(haul) => Some(haul),
            Supply::Ready | Supply::Missing(_) => None,
        }
    }

    /// Whether `at` has work of this kind: not at all, or not with what the
    /// worker has, with the reason.
    fn gatherable(
        &self,
        kind: Kind,
        worker: Worker,
        at: Point,
    ) -> Option<Result<(), (bool, Words)>> {
        let cell = self.map().at(at)?;
        let (there, tool) = match kind {
            Kind::Butcher => (
                !self.bodies_on(at).is_empty(),
                multiple::has_quality(self, worker, "BUTCHER", 1)
                    || worker == Worker::Survivor
                        && self.mutation_modifiers().butchering_quality > 0,
            ),
            Kind::Dissect => (
                !self.bodies_on(at).is_empty(),
                multiple::has_quality(self, worker, "CUT_FINE", 1),
            ),
            Kind::Mine => (
                has_flag(cell, "MINEABLE"),
                self.mining_tool(worker).is_some(),
            ),
            Kind::Trees => (
                has_flag(cell, "TREE") || matches!(cell.terrain.id.as_str(), "t_trunk" | "t_stump"),
                self.best_quality(worker, "AXE").is_some(),
            ),
            Kind::Planks => (
                self.logs_on(at).is_some(),
                self.best_quality(worker, "AXE").is_some(),
            ),
            Kind::Fish => (
                has_flag(cell, "DEEP_WATER") && has_flag(cell, "FISHABLE"),
                self.carried_rod(worker).is_some(),
            ),
        };
        if !there {
            return None;
        }
        Some(if !tool {
            Err((true, no_tool(kind)))
        } else if worker == Worker::Survivor && self.fine_vision() > FINE_VISION {
            Err((false, too_dark()))
        } else if kind == Kind::Mine && self.vehicle_at(at).is_some() {
            Err((
                false,
                Words::new(
                    "차량이 있는 칸은 팔 수 없습니다.",
                    "There is a vehicle in the way.",
                ),
            ))
        } else {
            Ok(())
        })
    }

    /// The single action at `at`, now that the worker stands beside it.
    fn single(&mut self, kind: Kind, worker: Worker, at: Point) -> Result<(Deed, u32), Words> {
        if kind == Kind::Mine {
            return self.mining_blow(worker, at);
        }
        let gone = || Words::new("할 일이 없습니다.", "There is nothing to do here.");
        let order = |target, pick: String, tool| Order {
            worker,
            target,
            pick,
            tool,
            answer: Answer::None,
        };
        let (id, order) = match kind {
            Kind::Butcher | Kind::Dissect => {
                let job_id = if kind == Kind::Dissect {
                    "dissect"
                } else {
                    "butcher_full"
                };
                let mut refusal = None;
                let job = Job::named(job_id).ok_or_else(gone)?;
                let found = self.bodies_on(at).into_iter().find_map(|(slot, died)| {
                    let order = order(Target::Corpse(slot), died.to_string(), None);
                    match (job.plan)(self, &order) {
                        Ok(_) => Some(order),
                        Err(why) => {
                            refusal.get_or_insert(why);
                            None
                        }
                    }
                });
                match found {
                    Some(order) => (job.id, order),
                    None => return Err(refusal.unwrap_or_else(gone)),
                }
            }
            Kind::Trees => {
                let standing = self.map().at(at).is_some_and(|c| has_flag(c, "TREE"));
                let tool = self.best_quality(worker, "AXE");
                let id = if standing { "chop_tree" } else { "chop_logs" };
                (id, order(Target::Square(at), String::new(), tool))
            }
            Kind::Planks => {
                let log = self.logs_on(at).ok_or_else(gone)?;
                let tool = self.best_quality(worker, "AXE");
                ("chop_planks", order(Target::Item(log), String::new(), tool))
            }
            Kind::Fish => {
                let tool = self.carried_rod(worker);
                ("fish", order(Target::Square(at), String::new(), tool))
            }
            Kind::Mine => return Err(gone()),
        };
        let job = Job::named(id)
            .filter(|job| self.in_wave(job.wave))
            .ok_or_else(gone)?;
        // The single action of the saw asks for more than BN's zone work does.
        let plan = if kind == Kind::Planks {
            Plan {
                moves: PLANK_MOVES,
                note: None,
            }
        } else {
            (job.plan)(self, &order)?
        };
        let mut work = Work::new(self, job, order, &plan);
        let failed = |_| gone();
        let mut trial = self.clone();
        (job.start)(&mut trial, &mut work).map_err(failed)?;
        *self = trial;
        // BN leaves the planks where the log lay.
        if kind == Kind::Planks {
            work.order.target = Target::Square(at);
        }
        let moves = work.total;
        Ok((
            Deed::Single {
                at,
                work: Box::new(work),
            },
            moves,
        ))
    }

    /// The time of BN's `mine_activity`.
    fn mining_blow(&self, worker: Worker, at: Point) -> Result<(Deed, u32), Words> {
        let (tool, powered) = self
            .mining_tool(worker)
            .ok_or_else(|| no_tool(Kind::Mine))?;
        let strength = match worker {
            Worker::Survivor => self.spell_survivor().map_or(8, |s| u32::from(s.strength)),
            Worker::Resident(id) => self.npc(id).map_or(8, |n| u32::from(n.strength)),
        }
        .min(MAX_STAT);
        let (base, each) = if powered {
            (HAMMER_MOVES, HAMMER_PER_STRENGTH)
        } else {
            (PICK_MOVES, PICK_PER_STRENGTH)
        };
        let mut moves = base + (MAX_STAT + 4 - strength) * each;
        if self.map().at(at).and_then(|c| c.move_cost()) == Some(2) {
            moves /= 2;
        }
        Ok((
            Deed::Mine {
                at,
                tool,
                powered,
                heard: None,
            },
            moves,
        ))
    }

    /// BN `pickaxe_finish` and `jackhammer_finish`.
    fn mine_through(
        &mut self,
        worker: Worker,
        at: Point,
        tool: u64,
        total: u32,
        rolls: &mut crate::random::Random,
    ) {
        if self
            .map()
            .at(at)
            .is_some_and(|c| c.furniture.is_some_and(|f| f.flags.contains("MINEABLE")))
        {
            for _ in 0..25 {
                if self.map().at(at).map_or(true, |c| c.furniture.is_none()) {
                    break;
                }
                self.batter_down(at, 999, 1, rolls);
            }
        } else if self.map().standing_cost(at).is_none() {
            for _ in 0..25 {
                self.batter_down(at, 999, 1, rolls);
                if self.map().standing_cost(at).is_some() {
                    break;
                }
            }
        } else {
            self.batter_down(at, 999, 25, rolls);
        }
        // A resident's hunger and breath are not the survivor's.
        if worker != Worker::Survivor {
            return;
        }
        let mut exertion = total;
        if self.has_mutation("STOCKY_TROGLO") {
            exertion /= 2;
        }
        let per = |moves: u32| i32::try_from(exertion / moves).unwrap_or(i32::MAX).max(1);
        if let Some(needs) = &mut self.needs {
            needs.charge_needs(per(4_500), per(36_000), per(18_000));
        }
        self.change_stamina(-per(500));
        let used = self
            .instance(tool)
            .and_then(|item| self.item_definition(item.kind))
            .map_or(0, |def| def.charges_per_use);
        if used > 0 {
            if let Some((holder, _)) = self.power(tool) {
                self.drain(holder, used);
            }
        }
    }

    /// The nearest square of the zones with work, after the present goal.
    /// Also returns a tool haul when the worker lacks the tool but one lies in a loot zone.
    fn next_goal(
        &self,
        kind: Kind,
        worker: Worker,
        notes: &mut Gathering,
    ) -> Option<Result<Point, Haul>> {
        let at = self.place_of(worker)?;
        let mut squares = multiple::zone_squares(self, worker, kind.zone(), multiple::PLOT_RANGE);
        squares.sort_by_key(|&p| (Some(p) != notes.goal, self.distance_to(at, p), p.y, p.x));
        for square in squares {
            if notes.bad.contains(&square) {
                continue;
            }
            match self.gatherable(kind, worker, square) {
                None => {}
                Some(Err((true, why))) => {
                    if notes.fetches < FETCH_LIMIT {
                        if let Some(haul) = self.tool_haul(kind, worker) {
                            return Some(Err(haul));
                        }
                    }
                    notes.skip(why);
                }
                Some(Err((false, why))) => notes.skip(why),
                Some(Ok(())) => return Some(Ok(square)),
            }
        }
        None
    }

    /// The next step or action, with its moves. None when nothing is left.
    fn zone_gather(&mut self, kind: Kind, worker: Worker, notes: &mut Gathering) -> Option<u32> {
        loop {
            let goal = match self.next_goal(kind, worker, notes)? {
                Ok(goal) => goal,
                Err(haul) => {
                    let Some(stand) = self.stand_for(worker, haul.from) else {
                        notes.skip(no_tool(kind));
                        return None;
                    };
                    match self.approach(worker, stand, notes.run) {
                        Approach::There => {
                            notes.act = Some(Deed::Fetch(haul));
                            return Some(self.haul_moves(&haul).max(1));
                        }
                        Approach::Go(super::Act::Step(p), cost) => {
                            notes.act = Some(Deed::Step(p));
                            return Some(cost);
                        }
                        Approach::Go(super::Act::Open(p), cost) => {
                            notes.act = Some(Deed::Open(p));
                            return Some(cost);
                        }
                        Approach::Go(..) | Approach::Blocked => {
                            notes.skip(no_tool(kind));
                            return None;
                        }
                    }
                }
            };
            notes.goal = Some(goal);
            let Some(stand) = self.stand_for(worker, goal) else {
                notes.skip(unreachable());
                notes.give_up(goal);
                continue;
            };
            match self.approach(worker, stand, notes.run) {
                Approach::There => match self.single(kind, worker, goal) {
                    Ok((deed, moves)) => {
                        notes.act = Some(deed);
                        return Some(moves);
                    }
                    Err(why) => {
                        notes.skip(why);
                        notes.give_up(goal);
                    }
                },
                Approach::Go(super::Act::Step(p), cost) => {
                    notes.act = Some(Deed::Step(p));
                    return Some(cost);
                }
                Approach::Go(super::Act::Open(p), cost) => {
                    notes.act = Some(Deed::Open(p));
                    return Some(cost);
                }
                Approach::Go(..) | Approach::Blocked => {
                    notes.skip(unreachable());
                    notes.give_up(goal);
                }
            }
        }
    }

    /// Whether the single action can no longer happen where the survivor is:
    /// then the work walks back or looks for other work.
    fn lost(&self, worker: Worker, at: Point, work: &Work) -> bool {
        let tool_gone = work
            .order
            .tool
            .is_some_and(|id| !self.gather_items(worker).iter().any(|&(own, _)| own == id));
        let target_gone = match work.order.target {
            Target::Corpse(slot) => !self
                .bodies_on(at)
                .iter()
                .any(|&(found, died)| found == slot && died.to_string() == work.order.pick),
            _ => false,
        };
        self.place_of(worker)
            .map_or(true, |here| chebyshev(here, at) > 1)
            || tool_gone
            || target_gone
    }
}

/// The record of the single action with the progress of the whole job.
fn synced(work: &Work, inner: &Work) -> Work {
    let mut inner = inner.clone();
    inner.total = work.total;
    inner.worked = work.worked;
    if inner.job == "chop_tree" {
        inner.order.answer = work.order.answer.clone();
    }
    inner
}

fn notes_of(work: &Work) -> Result<Gathering> {
    Ok(serde_json::from_value(work.notes.clone())?)
}

fn asks_way(world: &World<'_>, kind: Kind) -> bool {
    kind == Kind::Trees
        && world.current_work().is_some_and(|work| {
            work.job == TREES.id
                && work.zone == world.active_zone()
                && work.remaining() == 0
                && notes_of(work).is_ok_and(|notes| {
                    matches!(notes.act, Some(Deed::Single { work, .. }) if work.job == "chop_tree")
                })
        })
}

fn which_way() -> Words {
    Words::new(
        "방향: 1북 2북동 3동 4남동 5남 6남서 7서 8북서 9제자리",
        "Fall: 1 N 2 NE 3 E 4 SE 5 S 6 SW 7 W 8 NW 9 here",
    )
}

fn open(world: &World<'_>, kind: Kind) -> bool {
    world.in_wave(gates::UI_MULTI_WORK_GATHER)
        && world.settlement_enabled()
        && (!matches!(kind, Kind::Butcher | Kind::Dissect) || world.butchery_methods_enabled())
        && (kind != Kind::Dissect || world.in_wave(gates::ITEMS_DISSECTION))
        && kind
            .singles()
            .iter()
            .all(|id| Job::named(id).is_some_and(|job| world.in_wave(job.wave)))
}

fn choices(world: &World<'_>, worker: Worker, target: &Target, kind: Kind) -> Vec<Choice> {
    if (worker != Worker::Survivor
        && !(matches!(kind, Kind::Mine | Kind::Planks) && world.in_wave(gates::NPC_WORK)))
        || *target != Target::Here
        || !open(world, kind)
    {
        return Vec::new();
    }
    if asks_way(world, kind) {
        return vec![Choice {
            label: Some(which_way()),
            ask: Ask::Amount { most: WAYS },
            ..Choice::default()
        }];
    }
    if multiple::zone_squares(world, worker, kind.zone(), multiple::PLOT_RANGE).is_empty() {
        return Vec::new();
    }
    vec![Choice::default()]
}

fn plan(world: &World<'_>, order: &Order, kind: Kind) -> Result<Plan, Words> {
    if !open(world, kind) {
        return Err(Words::new(
            "이 저장에서는 이 작업을 쓸 수 없습니다.",
            "This work is unavailable in this save.",
        ));
    }
    if asks_way(world, kind) {
        return Ok(Plan {
            moves: 0,
            note: Some(which_way()),
        });
    }
    if let Some(why) = world.hindered(order.worker) {
        return Err(why);
    }
    let mut notes = Gathering {
        run: world.running && order.worker == Worker::Survivor,
        ..Gathering::default()
    };
    let mut scratch = world.clone();
    let Some(moves) = scratch.zone_gather(kind, order.worker, &mut notes) else {
        let first = notes.lines().into_iter().next();
        return Err(first.unwrap_or_else(|| {
            Words::new(
                "영역에 할 일이 없습니다.",
                "There is nothing to do in the zones.",
            )
        }));
    };
    Ok(Plan { moves, note: None })
}

fn start(world: &mut World<'_>, work: &mut Work, kind: Kind) -> Result<()> {
    let mut notes = Gathering {
        run: world.running && work.order.worker == Worker::Survivor,
        ..Gathering::default()
    };
    work.total = world
        .zone_gather(kind, work.order.worker, &mut notes)
        .context("nothing to gather")?;
    work.notes = serde_json::to_value(notes)?;
    Ok(())
}

fn ready(world: &World<'_>, work: &Work) -> Result<(), Words> {
    if let Some(why) = world.hindered(work.order.worker) {
        return Err(why);
    }
    let Ok(Some(Deed::Single { at, work: inner })) = notes_of(work).map(|n| n.act) else {
        return Ok(());
    };
    if world.lost(work.order.worker, at, &inner) {
        return Ok(());
    }
    let job = Job::named(&inner.job).ok_or_else(unreachable)?;
    (job.ready)(world, &synced(work, &inner))
}

fn pace(world: &World<'_>, work: &Work) -> Pace {
    match notes_of(work).map(|n| n.act) {
        Ok(Some(Deed::Single { work: inner, .. })) => Job::named(&inner.job)
            .map_or(Pace::Worker(100), |job| {
                (job.pace)(world, &synced(work, &inner))
            }),
        Ok(Some(Deed::Mine { powered, .. })) => world.activity_pace(
            if powered {
                "ACT_JACKHAMMER"
            } else {
                "ACT_PICKAXE"
            },
            work.order.worker,
        ),
        _ => Pace::Worker(100),
    }
}

fn turn(world: &mut World<'_>, work: &mut Work) -> Result<Flow> {
    let mut notes = notes_of(work)?;
    let flow = match &mut notes.act {
        Some(Deed::Single { at, work: inner }) => {
            let at = *at;
            if world.lost(work.order.worker, at, inner) {
                notes.act = None;
                Flow::Done
            } else {
                let job = Job::named(&inner.job).context("unknown single action")?;
                let mut now = synced(work, inner);
                let flow = (job.turn)(world, &mut now)?;
                inner.notes = now.notes;
                inner.rolls = now.rolls;
                match flow {
                    Flow::Go => Flow::Go,
                    Flow::Done => Flow::Done,
                    // For example no more fish to hope for.
                    Flow::Stop(why) | Flow::Cancel(why) => {
                        notes.act = None;
                        notes.skip(why);
                        notes.give_up(at);
                        Flow::Done
                    }
                }
            }
        }
        Some(Deed::Mine {
            at, powered, heard, ..
        }) => {
            let now = world.taste_minutes(world.elapsed_moves);
            if now > heard.unwrap_or_else(|| world.taste_minutes(work.started)) {
                let volume = if *powered { 130 } else { 90 };
                world.noise(*at, volume, world.elapsed_moves);
                *heard = Some(now);
            }
            Flow::Go
        }
        _ => return Ok(Flow::Go),
    };
    work.notes = serde_json::to_value(notes)?;
    Ok(flow)
}

fn finish(world: &mut World<'_>, work: &mut Work, kind: Kind) -> Result<Finish> {
    let worker = work.order.worker;
    let mut notes: Gathering = serde_json::from_value(work.notes.take())?;
    let mut said = Vec::new();
    match notes.act.take() {
        Some(Deed::Step(p)) => {
            let extra = world.take_step(worker, super::Act::Step(p), work.total, &mut notes.run)?;
            if extra > 0 {
                notes.act = Some(Deed::Held);
                work.notes = serde_json::to_value(notes)?;
                return Ok(Finish {
                    said,
                    next: Some(extra),
                });
            }
        }
        Some(Deed::Open(p)) => {
            world.take_step(worker, super::Act::Open(p), work.total, &mut notes.run)?;
        }
        Some(Deed::Held) | None => {}
        Some(Deed::Fetch(haul)) => {
            notes.fetches = notes.fetches.saturating_add(1);
            if world.bring(worker, &haul)?.is_none() || notes.fetches >= FETCH_LIMIT {
                notes.skip(no_tool(kind));
                if let Some(goal) = notes.goal {
                    notes.give_up(goal);
                }
            }
        }
        Some(Deed::Single { at, work: inner }) => {
            if !world.lost(worker, at, &inner) {
                let job = Job::named(&inner.job).context("unknown single action")?;
                let mut now = synced(work, &inner);
                now.worked = now.total;
                let done = (job.finish)(world, &mut now)?;
                said.extend(done.said);
                notes.done = notes.done.saturating_add(1);
                // The next tree asks for its own way.
                work.order.answer = Answer::None;
            }
        }
        Some(Deed::Mine { at, tool, .. }) => {
            let here = world
                .place_of(worker)
                .is_some_and(|p| chebyshev(p, at) <= 1)
                && world.gather_items(worker).iter().any(|&(id, _)| id == tool)
                && world.map().at(at).is_some_and(|c| has_flag(c, "MINEABLE"));
            if here {
                let mut rolls = work.rolls;
                world.mine_through(worker, at, tool, work.total, &mut rolls);
                work.rolls = rolls;
                notes.done = notes.done.saturating_add(1);
                said.push(told(
                    world,
                    worker,
                    Words::new("굴착을 마쳤습니다.", "You finish digging."),
                ));
                if world.map().at(at).is_some_and(|c| has_flag(c, "MINEABLE")) {
                    notes.give_up(at);
                }
            }
        }
    }
    let next = if world.place_of(worker).is_some() {
        world.zone_gather(kind, worker, &mut notes)
    } else {
        None
    };
    said.extend(notes.lines().into_iter().map(|w| told(world, worker, w)));
    if next.is_none() {
        said.push(told(
            world,
            worker,
            Words::new(
                format!("영역 작업을 마쳤습니다 ({}회).", notes.done),
                format!("Finished the zone work (actions: {}).", notes.done),
            ),
        ));
    } else {
        work.notes = serde_json::to_value(notes)?;
    }
    Ok(Finish { said, next })
}

fn check(world: &World<'_>, work: &Work, kind: Kind) -> Result<()> {
    ensure!(
        work.order.target == Target::Here && work.order.pick.is_empty(),
        "zone work has no target"
    );
    ensure!(Kind::of(&work.job) == Some(kind), "unexpected zone work");
    ensure!(open(world, kind), "zone work is unavailable in this save");
    ensure!(
        work.order.worker == Worker::Survivor
            || (matches!(kind, Kind::Mine | Kind::Planks) && world.in_wave(gates::NPC_WORK)),
        "resident cannot run this zone work"
    );
    let notes = notes_of(work)?;
    let map = world
        .zone_map(&work.zone)
        .context("zone work on an unknown floor")?;
    let inside = |p: Point| map.at(p).is_some();
    ensure!(
        notes.goal.into_iter().all(inside) && notes.bad.iter().copied().all(inside),
        "invalid zone work squares"
    );
    ensure!(notes.fetches <= FETCH_LIMIT, "too many tool fetches");
    ensure!(
        [&notes.skipped, &notes.reported].into_iter().all(|set| {
            set.len() <= MOST_REASONS
                && set
                    .iter()
                    .all(|(ko, en)| ko.len() <= MOST_REASON && en.len() <= MOST_REASON)
        }),
        "too many reasons"
    );
    let mut tree = false;
    match &notes.act {
        None | Some(Deed::Held) => {}
        Some(Deed::Fetch(haul)) => ensure!(
            haul.count > 0
                && haul.to.is_none()
                && inside(haul.from)
                && (1..=world.items.last_id).contains(&haul.item),
            "invalid tool fetch"
        ),
        Some(Deed::Step(p) | Deed::Open(p)) => ensure!(inside(*p), "invalid step"),
        Some(Deed::Mine { at, tool, .. }) => ensure!(
            kind == Kind::Mine && inside(*at) && (1..=world.items.last_id).contains(tool),
            "invalid mining"
        ),
        Some(Deed::Single { at, work: inner }) => {
            ensure!(
                inside(*at)
                    && kind.singles().contains(&inner.job.as_str())
                    && inner.zone == work.zone
                    && inner.order.worker == work.order.worker
                    && inner.started <= world.elapsed_moves,
                "invalid single action"
            );
            tree = inner.job == "chop_tree";
            let job = Job::named(&inner.job).context("unknown single action")?;
            (job.check)(world, &synced(work, inner))?;
        }
    }
    ensure!(
        match work.order.answer {
            Answer::None => true,
            Answer::Amount(n) => tree && (1..=WAYS).contains(&n),
            Answer::Text(_) => false,
        },
        "unexpected answer"
    );
    Ok(())
}
