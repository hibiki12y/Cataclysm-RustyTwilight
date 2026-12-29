//! Multi-tile `FARM_PLOT` chore: harvest ready crops, till plowable soil, and
//! sow carried seeds in deterministic `(y, x)` order. Tiles lacking tools or
//! materials are skipped and each reason is emitted at most once.
//! BN: `multiple_farm_do_turn`.

use std::collections::BTreeSet;

use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};

use super::{chebyshev, multiple, told, Approach};
use crate::{
    world::{
        gates,
        work::{Choice, Finish, Job, Order, Plan, Target, Words, Work, Worker},
        World,
    },
    CropStage, Point, MOVES_PER_TURN,
};

const ZONE: &str = "FARM_PLOT";
const TILL_MOVES: u32 = 300 * MOVES_PER_TURN;
const SOW_MOVES: u32 = 30 * MOVES_PER_TURN;
const HARVEST_MOVES: u32 = 5 * MOVES_PER_TURN;

pub(in crate::world) const FARM: Job = Job {
    id: "farm_plots",
    wave: gates::UI_MULTI_WORK_FARM,
    name: ("농장 일하기", "Farm plots"),
    choices,
    plan,
    start,
    ready,
    finish,
    check,
    ..Job::PLAIN
};

/// Each reason a plot tile can be skipped; kept in a `BTreeSet` so each notice
/// is emitted at most once per chore (including across save/load).
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum SkipReason {
    NoTool,
    NoSeed,
    TooCold,
    Blocked,
    Unreachable,
}

impl SkipReason {
    fn words(self) -> Words {
        match self {
            Self::NoTool => Words::new(
                "땅을 갈 도구가 없는 칸은 건너뛰었습니다.",
                "Skipped tiles without a tilling tool.",
            ),
            Self::NoSeed => Words::new(
                "심을 씨앗이 없는 칸은 건너뛰었습니다.",
                "Skipped tiles without a seed to plant.",
            ),
            Self::TooCold => Words::new(
                "기온이 낮아 씨앗을 심지 못한 칸은 건너뛰었습니다.",
                "Skipped planting tiles because it is too cold.",
            ),
            Self::Blocked => Words::new(
                "막혀 있어 작업하지 못한 칸은 건너뛰었습니다.",
                "Skipped blocked farm tiles.",
            ),
            Self::Unreachable => Words::new(
                "닿지 못하는 칸은 건너뛰었습니다.",
                "Skipped unreachable farm tiles.",
            ),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum FarmAct {
    Step(Point),
    Open(Point),
    Held,
    Till(Point),
    Sow { at: Point, seed: u64 },
    Harvest(Point),
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Farming {
    /// Squares remaining to inspect, ascending by `(y, x)`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    rest: Vec<Point>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    act: Option<FarmAct>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    skipped: BTreeSet<SkipReason>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    reported: BTreeSet<SkipReason>,
    #[serde(default, skip_serializing_if = "is_zero")]
    harvested: u32,
    #[serde(default, skip_serializing_if = "is_zero")]
    tilled: u32,
    #[serde(default, skip_serializing_if = "is_zero")]
    sown: u32,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    run: bool,
}

fn is_zero(n: &u32) -> bool {
    *n == 0
}

enum TileAction {
    Harvest,
    Sow { seed: u64 },
    Till,
    Skip(SkipReason),
    Done,
}

impl World<'_> {
    fn farm_action(&self, worker: Worker, at: Point) -> TileAction {
        let Some(cell) = self.map().at(at) else {
            return TileAction::Skip(SkipReason::Blocked);
        };
        if let Some(crop) = self.crop_at(at) {
            return if crop.stage == CropStage::Harvest {
                TileAction::Harvest
            } else {
                TileAction::Done
            };
        }
        if cell.furniture.is_some() || !self.items_at(at).is_empty() {
            return TileAction::Skip(SkipReason::Blocked);
        }
        let wanted = multiple::plot_seed(self, at);
        if let Some((seed_id, req_flag)) =
            multiple::find_carried_seed(self, worker, wanted.as_deref())
        {
            if cell.terrain.flags.contains(&req_flag) {
                if self.weather().map_or(true, |w| w.temperature_c >= 10.) {
                    return TileAction::Sow { seed: seed_id };
                }
                return TileAction::Skip(SkipReason::TooCold);
            }
        } else if cell.terrain.flags.contains("PLANTABLE") {
            return TileAction::Skip(SkipReason::NoSeed);
        }
        if cell.terrain.flags.contains("PLOWABLE") {
            return if multiple::has_quality(self, worker, "DIG", 1) {
                TileAction::Till
            } else {
                TileAction::Skip(SkipReason::NoTool)
            };
        }
        TileAction::Done
    }

    fn next_farming(&mut self, worker: Worker, notes: &mut Farming) -> Option<u32> {
        while let Some(&target) = notes.rest.first() {
            let action = self.farm_action(worker, target);
            match action {
                TileAction::Done => {
                    notes.rest.remove(0);
                    continue;
                }
                TileAction::Skip(reason) => {
                    notes.skipped.insert(reason);
                    notes.rest.remove(0);
                    continue;
                }
                TileAction::Harvest | TileAction::Sow { .. } | TileAction::Till => {
                    let Some(stand) = self.stand_for(worker, target) else {
                        notes.skipped.insert(SkipReason::Unreachable);
                        notes.rest.remove(0);
                        continue;
                    };
                    match self.approach(worker, stand, notes.run) {
                        Approach::There => {
                            let (act, cost) = match action {
                                TileAction::Harvest => (FarmAct::Harvest(target), HARVEST_MOVES),
                                TileAction::Sow { seed } => {
                                    (FarmAct::Sow { at: target, seed }, SOW_MOVES)
                                }
                                TileAction::Till => (FarmAct::Till(target), TILL_MOVES),
                                _ => unreachable!(),
                            };
                            notes.act = Some(act);
                            return Some(cost);
                        }
                        Approach::Go(super::Act::Step(p), cost) => {
                            notes.act = Some(FarmAct::Step(p));
                            return Some(cost);
                        }
                        Approach::Go(super::Act::Open(p), cost) => {
                            notes.act = Some(FarmAct::Open(p));
                            return Some(cost);
                        }
                        Approach::Go(_, _) | Approach::Blocked => {
                            notes.skipped.insert(SkipReason::Unreachable);
                            notes.rest.remove(0);
                        }
                    }
                }
            }
        }
        None
    }
}

impl World<'_> {
    /// The farming steps of the chore for either worker.
    fn farm_harvest(&mut self, worker: Worker, at: Point) -> bool {
        match worker {
            Worker::Survivor => self.harvest(at, self.skill("survival")).is_ok(),
            Worker::Resident(id) => {
                let level = self.resident_skill(id, "survival");
                self.work_site_clear(at) && self.reap(at, level).is_ok()
            }
        }
    }

    fn farm_till(&mut self, worker: Worker, at: Point) -> bool {
        match worker {
            Worker::Survivor => matches!(self.till_now(at), Ok(true)),
            Worker::Resident(_) => {
                self.work_site_clear(at)
                    && self.map().at(at).is_some_and(|c| {
                        c.terrain.flags.contains("PLOWABLE") && c.furniture.is_none()
                    })
                    && self.items_at(at).is_empty()
                    && self.lay_terrain(at, "t_dirtmound").is_ok()
            }
        }
    }

    fn farm_sow(&mut self, worker: Worker, at: Point, seed: u64) -> bool {
        match worker {
            Worker::Survivor => matches!(self.sow_now(at, seed), Ok(true)),
            Worker::Resident(id) => matches!(self.sow_from_gear(id, at, seed), Ok(true)),
        }
    }
}

fn fresh(world: &World<'_>, worker: Worker) -> Farming {
    Farming {
        rest: multiple::zone_squares(world, worker, ZONE, multiple::PLOT_RANGE),
        run: worker == Worker::Survivor && world.running,
        ..Farming::default()
    }
}

fn new_skip_lines(notes: &mut Farming) -> Vec<Words> {
    let mut lines = Vec::new();
    for &reason in &notes.skipped {
        if notes.reported.insert(reason) {
            lines.push(reason.words());
        }
    }
    lines
}

fn choices(world: &World<'_>, worker: Worker, target: &Target) -> Vec<Choice> {
    if !world.in_wave(gates::UI_MULTI_WORK_FARM)
        || (worker != Worker::Survivor && !world.in_wave(gates::NPC_WORK))
        || *target != Target::Here
    {
        return Vec::new();
    }
    if multiple::zone_squares(world, worker, ZONE, multiple::PLOT_RANGE).is_empty() {
        return Vec::new();
    }
    vec![Choice::default()]
}

fn plan(world: &World<'_>, order: &Order) -> Result<Plan, Words> {
    if !world.in_wave(gates::UI_MULTI_WORK_FARM) {
        return Err(Words::new(
            "이 저장에서는 밭 농사 작업을 쓸 수 없습니다.",
            "Farm plot work is unavailable in this save.",
        ));
    }
    if let Some(why) = world.hindered(order.worker) {
        return Err(why);
    }
    let mut notes = fresh(world, order.worker);
    if notes.rest.is_empty() {
        return Err(Words::new(
            "근처에 밭 영역이 없습니다.",
            "There is no farm plot zone nearby.",
        ));
    }
    let squares = notes.rest.len();
    let mut scratch = world.clone();
    let Some(moves) = scratch.next_farming(order.worker, &mut notes) else {
        let first = new_skip_lines(&mut notes).into_iter().next();
        return Err(first.unwrap_or_else(|| {
            Words::new(
                "할 수 있는 농사 일이 없습니다.",
                "There is no farm work to do.",
            )
        }));
    };
    Ok(Plan {
        moves,
        note: Some(Words::new(
            format!("밭 {squares}칸"),
            format!("Plots: {squares}"),
        )),
    })
}

fn start(world: &mut World<'_>, work: &mut Work) -> Result<()> {
    let mut notes = fresh(world, work.order.worker);
    let moves = world
        .next_farming(work.order.worker, &mut notes)
        .context("no farm work")?;
    work.total = moves;
    work.notes = serde_json::to_value(notes)?;
    Ok(())
}

fn ready(world: &World<'_>, work: &Work) -> Result<(), Words> {
    world.hindered(work.order.worker).map_or(Ok(()), Err)
}

fn finish(world: &mut World<'_>, work: &mut Work) -> Result<Finish> {
    let worker = work.order.worker;
    let mut notes: Farming = serde_json::from_value(work.notes.take())?;
    match notes.act.take() {
        Some(FarmAct::Step(p)) => {
            let extra = world.take_step(worker, super::Act::Step(p), work.total, &mut notes.run)?;
            if extra > 0 {
                notes.act = Some(FarmAct::Held);
                work.notes = serde_json::to_value(notes)?;
                return Ok(Finish {
                    said: Vec::new(),
                    next: Some(extra),
                });
            }
        }
        Some(FarmAct::Open(p)) => {
            world.take_step(worker, super::Act::Open(p), work.total, &mut notes.run)?;
        }
        Some(FarmAct::Held) | None => {}
        Some(FarmAct::Harvest(at)) => {
            let done = world
                .place_of(worker)
                .is_some_and(|here| chebyshev(here, at) <= 1)
                && world.farm_harvest(worker, at);
            if done {
                notes.harvested = notes.harvested.saturating_add(1);
            } else {
                notes.skipped.insert(SkipReason::Blocked);
                if notes.rest.first() == Some(&at) {
                    notes.rest.remove(0);
                }
            }
        }
        Some(FarmAct::Till(at)) => {
            let done = world
                .place_of(worker)
                .is_some_and(|here| chebyshev(here, at) <= 1)
                && world.farm_till(worker, at);
            if done {
                notes.tilled = notes.tilled.saturating_add(1);
            } else {
                notes.skipped.insert(SkipReason::Blocked);
                if notes.rest.first() == Some(&at) {
                    notes.rest.remove(0);
                }
            }
        }
        Some(FarmAct::Sow { at, seed }) => {
            let done = world
                .place_of(worker)
                .is_some_and(|here| chebyshev(here, at) <= 1)
                && world.farm_sow(worker, at, seed);
            if done {
                notes.sown = notes.sown.saturating_add(1);
            } else {
                notes.skipped.insert(SkipReason::Blocked);
            }
            if notes.rest.first() == Some(&at) {
                notes.rest.remove(0);
            }
        }
    }
    let next = world.next_farming(worker, &mut notes);
    let mut said: Vec<Words> = new_skip_lines(&mut notes)
        .into_iter()
        .map(|w| told(world, worker, w))
        .collect();
    if next.is_none() {
        said.push(told(
            world,
            worker,
            Words::new(
                format!(
                    "밭 농사를 마쳤습니다 (수확 {}, 갈기 {}, 파종 {}).",
                    notes.harvested, notes.tilled, notes.sown
                ),
                format!(
                    "Finished farming (harvested {}, tilled {}, planted {}).",
                    notes.harvested, notes.tilled, notes.sown
                ),
            ),
        ));
    } else {
        work.notes = serde_json::to_value(notes)?;
    }
    Ok(Finish { said, next })
}

fn check(world: &World<'_>, work: &Work) -> Result<()> {
    ensure!(work.order.target == Target::Here, "farming has no target");
    ensure!(
        work.order.worker == Worker::Survivor || world.in_wave(gates::NPC_WORK),
        "resident cannot farm plots in this save"
    );
    let notes: Farming = serde_json::from_value(work.notes.clone())?;
    let map = world
        .zone_map(&work.zone)
        .context("farming on an unknown floor")?;
    let inside = |p: Point| map.at(p).is_some();
    ensure!(
        notes
            .rest
            .windows(2)
            .all(|w| (w[0].y, w[0].x) < (w[1].y, w[1].x))
            && notes.rest.iter().all(|&p| inside(p)),
        "invalid farm squares"
    );
    match notes.act {
        None | Some(FarmAct::Held) => {}
        Some(FarmAct::Step(p) | FarmAct::Open(p)) => {
            ensure!(inside(p), "invalid farm step square");
        }
        Some(FarmAct::Till(at) | FarmAct::Harvest(at)) => {
            ensure!(
                inside(at) && !notes.rest.is_empty(),
                "invalid farm action square"
            );
        }
        Some(FarmAct::Sow { at, seed }) => {
            ensure!(
                inside(at) && !notes.rest.is_empty() && (1..=world.items.last_id).contains(&seed),
                "invalid farm sow action"
            );
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Calendar, Catalog, MapSpec, Survivor, Wave};
    use serde_json::json;
    use std::sync::OnceLock;

    fn data() -> &'static Catalog {
        static DATA: OnceLock<Catalog> = OnceLock::new();
        DATA.get_or_init(|| {
            Catalog::load(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json"))
                .unwrap()
        })
    }

    fn yard(wave: Option<Wave>) -> World<'static> {
        let data = data();
        let spec: MapSpec =
            serde_json::from_value(json!({"rows":["...."],"fill_ter":"t_dirt"})).unwrap();
        let mut w = World::new(spec.build(data).unwrap(), Point { x: 0, y: 0 }).unwrap();
        if let Some(wave) = wave {
            w.enable_wave(wave).unwrap();
        }
        let noon = Calendar::new(20, 12, 14).unwrap();
        w.enable_settlement(noon).unwrap();
        w.set_survivor(Survivor::new(data)).unwrap();
        w.enable_injuries().unwrap();
        w.enable_needs().unwrap();
        w.enable_environment(noon, 42).unwrap();
        w.add_loot_zone("FARM_PLOT", Point { x: 1, y: 0 }, Point { x: 2, y: 0 })
            .unwrap();
        w
    }

    /// What: a tile lacking a `DIG` tool skips with `NoTool` emitted once across
    /// multiple tiles, and an earlier wave refuses `FARM`. Why: acceptance
    /// item 2 of `ui-multi-work-farm`. How: plan on a 2-tile `FARM_PLOT` without
    /// a hoe and check `new_skip_lines`.
    #[test]
    fn missing_tool_skips_and_reports_once() {
        let w = yard(Some(Wave::CURRENT));
        let mut notes = fresh(&w, Worker::Survivor);
        assert_eq!(notes.rest.len(), 2);
        let mut copy = w.clone();
        assert!(copy.next_farming(Worker::Survivor, &mut notes).is_none());
        assert!(notes.skipped.contains(&SkipReason::NoTool));
        assert_eq!(new_skip_lines(&mut notes).len(), 1);
        assert!(new_skip_lines(&mut notes).is_empty());

        let old = yard(Wave::of_release("0.209.0"));
        assert!(choices(&old, Worker::Survivor, &Target::Here).is_empty());
    }

    /// What: a `FARM_PLOT` with a hoe and seed tills then sows each tile in
    /// order. Why: acceptance item 1 of `ui-multi-work-farm`. How: step through
    /// `start` + `finish` on a 2-tile plot and verify `crop_at` becomes a seed.
    #[test]
    fn farm_tills_then_sows_in_order() {
        let data = data();
        let mut w = yard(Some(Wave::CURRENT));
        let hoe = data.item_kind("hoe").unwrap();
        let seed = data.item_kind("seed_wheat").unwrap();
        w.give_starting_item(hoe).unwrap();
        w.give_starting_item(seed).unwrap();
        w.give_starting_item(seed).unwrap();

        let order = Order {
            worker: Worker::Survivor,
            target: Target::Here,
            tool: None,
            pick: String::new(),
            answer: Default::default(),
        };
        let mut work = Work::new(&w, &FARM, order, &Default::default());
        start(&mut w, &mut work).unwrap();
        let mut steps = 0;
        let mut last = Vec::new();
        while steps < 20 {
            let outcome = finish(&mut w, &mut work).unwrap();
            last = outcome.said;
            steps += 1;
            if outcome.next.is_none() {
                break;
            }
        }
        assert!(
            w.crop_at(Point { x: 1, y: 0 }).is_some(),
            "tile (1,0) not sown after {steps} steps; msgs={last:?}; ter={:?}",
            w.map().at(Point { x: 1, y: 0 }).map(|c| &c.terrain.id)
        );
        assert!(w.crop_at(Point { x: 2, y: 0 }).is_some());
    }

    /// What: a failed `Till`, `Sow`, or `Harvest` marks the tile `Blocked` and
    /// pops it instead of looping forever, and `check()` validates `notes.act`
    /// bounds and seed ids. Why: review findings #1 and #2 on
    /// `ui-multi-work-farm`. How: drive `finish()` on a stale/invalid act, then
    /// run `check()` against tampered `notes.act` snapshots.
    #[test]
    fn failed_action_skips_instead_of_looping_and_check_validates_act() {
        let data = data();
        let mut w = yard(Some(Wave::CURRENT));
        let hoe = data.item_kind("hoe").unwrap();
        let seed = data.item_kind("seed_wheat").unwrap();
        w.give_starting_item(hoe).unwrap();
        w.give_starting_item(seed).unwrap();

        let order = Order {
            worker: Worker::Survivor,
            target: Target::Here,
            tool: None,
            pick: String::new(),
            answer: Default::default(),
        };
        let mut work = Work::new(&w, &FARM, order.clone(), &Default::default());
        start(&mut w, &mut work).unwrap();
        // Valid midpoint passes `check()` and round-trips through JSON.
        check(&w, &work).unwrap();
        let saved = serde_json::to_value(&work.notes).unwrap();
        let mut restored: Farming = serde_json::from_value(saved).unwrap();
        restored.act = Some(FarmAct::Till(Point { x: 99, y: 0 }));
        let mut bad = Work::new(&w, &FARM, order.clone(), &Default::default());
        bad.notes = serde_json::to_value(&restored).unwrap();
        assert!(check(&w, &bad).is_err());

        restored.act = Some(FarmAct::Sow {
            at: Point { x: 1, y: 0 },
            seed: 0,
        });
        bad.notes = serde_json::to_value(&restored).unwrap();
        assert!(check(&w, &bad).is_err());

        // Earlier release refuses a resident worker on `farm_plots`.
        let old_w = yard(Wave::of_release("0.209.0"));
        let resident_order = Order {
            worker: Worker::Resident(1),
            target: Target::Here,
            pick: String::new(),
            tool: None,
            answer: Default::default(),
        };
        let mut resident_work = Work::new(&w, &FARM, resident_order, &Default::default());
        resident_work.notes = serde_json::to_value(Farming::default()).unwrap();
        assert!(check(&old_w, &resident_work).is_err());

        // A stale Harvest on a tile with no crop must skip `Blocked` and pop the square.
        let mut stale = Farming {
            rest: vec![Point { x: 1, y: 0 }],
            act: Some(FarmAct::Harvest(Point { x: 1, y: 0 })),
            ..Farming::default()
        };
        let mut w_stale = yard(Some(Wave::CURRENT));
        let mut work_stale = Work::new(&w_stale, &FARM, order, &Default::default());
        work_stale.notes = serde_json::to_value(&stale).unwrap();
        let outcome = finish(&mut w_stale, &mut work_stale).unwrap();
        assert!(outcome.next.is_none());
        assert!(outcome
            .said
            .iter()
            .any(|msg| msg.en.contains("blocked farm tiles")));
        stale.skipped.clear();
    }
}
