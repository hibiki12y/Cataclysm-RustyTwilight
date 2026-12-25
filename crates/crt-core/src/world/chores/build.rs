//! Multi-tile `CONSTRUCTION_BLUEPRINT` chore: bring the materials and tools
//! beside each marked square and build until the blueprint stands. Squares
//! that cannot be built are passed by, and each reason is told once.
//! BN: `multiple_construction_do_turn`, `find_base_construction`.

use std::{
    cmp::Reverse,
    collections::{BTreeMap, BTreeSet, BinaryHeap},
};

use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};

use super::{
    chebyshev,
    fetch::{Bring, Errand, Haul, Supply},
    multiple, told, Approach,
};
use crate::{
    crafting::Requirements,
    world::{
        gates,
        loot_zones::ZoneOptions,
        work::{Choice, Finish, Job, Order, Plan, Target, Words, Work, Worker},
        World, YOUR_FOLLOWERS,
    },
    Construction, Direction, Point,
};

const ZONE: &str = "CONSTRUCTION_BLUEPRINT";
const IGNORE: &str = "CONSTRUCTION_IGNORE";
/// Stops a square whose materials never add up.
const HAUL_LIMIT: u16 = 256;
/// Stops constructions of one group that undo each other.
const BUILD_LIMIT: u32 = 4096;

pub(in crate::world) const BUILD: Job = Job {
    id: "build_blueprint",
    wave: gates::UI_MULTI_WORK_BUILD,
    name: ("청사진 건설", "Build blueprints"),
    choices,
    plan,
    start,
    ready,
    finish,
    check,
    ..Job::PLAIN
};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum SkipReason {
    Materials,
    Skill,
    Dark,
    Blocked,
    Unreachable,
}

impl SkipReason {
    fn words(self, lacking: Option<&[String; 2]>) -> Words {
        let (ko, en) = match self {
            Self::Materials => (
                "도구나 재료가 없는 칸은 건너뛰었습니다.",
                "Skipped squares without the tools or materials.",
            ),
            Self::Skill => (
                "기술이 모자란 칸은 건너뛰었습니다.",
                "Skipped squares that need more skill.",
            ),
            Self::Dark => (
                "너무 어두운 칸은 건너뛰었습니다.",
                "Skipped squares that are too dark to work on.",
            ),
            Self::Blocked => (
                "지을 수 없는 상태인 칸은 건너뛰었습니다.",
                "Skipped squares where nothing can be built now.",
            ),
            Self::Unreachable => (
                "닿지 못하는 칸은 건너뛰었습니다.",
                "Skipped unreachable squares.",
            ),
        };
        match lacking {
            Some([what_ko, what_en]) if self == Self::Materials => {
                Words::new(format!("{ko} {what_ko}"), format!("{en} {what_en}"))
            }
            _ => Words::new(ko, en),
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum BuildAct {
    Step(Point),
    Open(Point),
    Held,
    Haul(Haul),
    Build(String),
    ResumeSite,
    Deconstruct(String),
}

/// The square in work and where the worker stands for it. The materials are
/// laid beside `stand`, so it stays until the square is left.
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Site {
    target: Point,
    stand: Point,
    #[serde(default)]
    hauls: u16,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Building {
    /// Squares to look at, ascending by `(y, x)`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    rest: Vec<Point>,
    /// Squares passed by. A finished construction may free them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    passed: Vec<Point>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    site: Option<Site>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    act: Option<BuildAct>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    skipped: BTreeSet<SkipReason>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    reported: BTreeSet<SkipReason>,
    /// What the first square without materials lacked, in both languages.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    lacking: Option<[String; 2]>,
    #[serde(default)]
    built: u32,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    run: bool,
}

impl Building {
    fn leave(&mut self, at: Point) {
        self.rest.retain(|&p| p != at);
        self.site = None;
    }

    fn skip(&mut self, at: Point, reason: SkipReason) {
        self.skipped.insert(reason);
        self.passed.push(at);
        self.leave(at);
    }
}

/// What a marked square or live unfinished site asks for.
enum SquareKind {
    Unfinished,
    Blueprint(String),
}

/// What can be done for one square from one stand.
enum SquareWork {
    Done,
    Fetch(Haul),
    Build(String, u32),
    ResumeSite(u32),
    Deconstruct(String, u32),
    Skip(SkipReason, Option<Words>),
}

/// Blueprint squares and live unfinished sites within `range` of `worker`,
/// excluding `CONSTRUCTION_IGNORE`. Unfinished sites take priority as in BN.
fn work_squares(world: &World<'_>, worker: Worker, range: u32) -> BTreeMap<(u16, u16), SquareKind> {
    let mut found = BTreeMap::new();
    let Some(here) = world.place_of(worker) else {
        return found;
    };
    let ignored = |p: Point| {
        world
            .zone_square(p)
            .is_some_and(|sq| world.has_loot_zone(IGNORE, &sq, YOUR_FOLLOWERS))
    };
    for zone in world.loot_zones() {
        let ZoneOptions::Blueprint { group, .. } = zone.options() else {
            continue;
        };
        if zone.kind() != ZONE || !zone.enabled() || !zone.yours() || group.is_empty() {
            continue;
        }
        for p in world.loot_zone_squares(zone) {
            if !ignored(p) && u32::from(chebyshev(here, p)) <= range {
                found.insert((p.y, p.x), SquareKind::Blueprint(group.clone()));
            }
        }
    }
    for p in world.live_site_points(here, range) {
        if !ignored(p) {
            found.insert((p.y, p.x), SquareKind::Unfinished);
        }
    }
    found
}

fn output(plan: &Construction) -> (Option<&str>, Option<&str>) {
    (plan.post_terrain.as_deref(), plan.post_furniture.as_deref())
}

impl World<'_> {
    /// get_group_roots: the last steps of a group.
    fn last_steps(&self, group: &str) -> Vec<&Construction> {
        let members: Vec<_> = self.map().catalog().constructions_in_group(group).collect();
        if members.windows(2).all(|w| output(w[0]) == output(w[1])) {
            return members;
        }
        members
            .iter()
            .copied()
            .filter(|c| {
                !members.iter().any(|next| {
                    output(c) == (next.pre_terrain.as_deref(), next.pre_furniture.as_deref())
                })
            })
            .collect()
    }

    fn stands(&self, plan: &Construction, at: Point) -> bool {
        let Some(cell) = self.map().at(at) else {
            return false;
        };
        let furniture = cell.furniture.map_or("f_null", |f| f.id.as_str());
        plan.post_terrain.as_deref() == Some(cell.terrain.id.as_str())
            || plan.post_furniture.as_deref() == Some(furniture)
    }

    fn build_duration(&self, worker: Worker, moves: u32) -> u32 {
        if worker == Worker::Survivor {
            self.construction_time(moves)
        } else {
            self.build_total(moves)
        }
    }

    /// Evaluate a deconstruction blueprint group (`deconstruct_furniture`, etc.)
    /// against `data.takedowns()`.
    fn takedown_work(
        &self,
        worker: Worker,
        site: Site,
        group: &str,
        busy: &[Point],
    ) -> Option<SquareWork> {
        if !self.in_wave(gates::ITEMS_DECONSTRUCTION_TAKE_APART) {
            return None;
        }
        let data = self.map().catalog();
        let members: Vec<_> = data.takedowns().filter(|t| t.group == group).collect();
        if members.is_empty() {
            return None;
        }
        let recipes = data.recipe_catalog().ok()?;
        let at = site.target;
        if self.harmful_field(at) {
            return Some(SquareWork::Skip(SkipReason::Blocked, None));
        }
        let check_light = worker == Worker::Survivor;
        let probe = std::cell::OnceCell::new();
        let get_probe = || {
            if self.player == site.stand {
                self
            } else {
                probe.get_or_init(|| self.standing_at(site.stand))
            }
        };
        let mut fit = Vec::new();
        let mut reason = SkipReason::Blocked;
        for plan in members {
            let skills: BTreeMap<_, _> = plan
                .skills
                .keys()
                .map(|s| (s.clone(), multiple::worker_skill(self, worker, s)))
                .collect();
            if plan.skills.iter().any(|(s, &level)| skills[s] < level) {
                reason = SkipReason::Skill;
                continue;
            }
            match get_probe().takedown_fit_at(at, &plan.id, &skills, check_light) {
                Ok(true) => fit.push(plan),
                Ok(false) => reason = SkipReason::Dark,
                Err(_) => {}
            }
        }
        if fit.is_empty() {
            return Some(SquareWork::Skip(reason, None));
        }
        let drop = match worker {
            Worker::Survivor => get_probe().drop_spot(worker, site.stand, busy),
            Worker::Resident(_) => self.drop_spot(worker, site.stand, busy),
        };
        let supply = |plan: &crate::Takedown| {
            let needs = recipes.resolve(&plan.requirements).ok()?;
            Some(self.supply(&Errand {
                worker,
                needs: &needs,
                stand: site.stand,
                bring: Bring::Beside(drop.unwrap_or(site.stand)),
            }))
        };
        if let Some(plan) = fit
            .iter()
            .find(|p| matches!(supply(p), Some(Supply::Ready)))
        {
            return Some(SquareWork::Deconstruct(
                plan.id.clone(),
                self.build_duration(worker, plan.duration_moves),
            ));
        }
        let mut lacking = None;
        for plan in fit.iter().rev() {
            match supply(plan) {
                Some(Supply::Fetch(haul)) if drop.is_some() => {
                    return Some(SquareWork::Fetch(haul));
                }
                Some(Supply::Missing(words)) => {
                    lacking.get_or_insert(words);
                }
                _ => {}
            }
        }
        Some(SquareWork::Skip(SkipReason::Materials, lacking))
    }

    /// The next thing to do for one square. The steps of the group are tried
    /// from the shortest chain of work, and a step that does not fit the
    /// square leads to the steps that make what it starts from.
    fn square_work(&self, worker: Worker, site: Site, group: &str, busy: &[Point]) -> SquareWork {
        let at = site.target;
        let roots = self.last_steps(group);
        if roots.is_empty() {
            return self
                .takedown_work(worker, site, group, busy)
                .unwrap_or(SquareWork::Skip(SkipReason::Blocked, None));
        }
        if roots.iter().any(|plan| self.stands(plan, at)) {
            return SquareWork::Done;
        }
        let data = self.map().catalog();
        let Ok(recipes) = data.recipe_catalog() else {
            return SquareWork::Skip(SkipReason::Blocked, None);
        };
        if self.harmful_field(at) {
            return SquareWork::Skip(SkipReason::Blocked, None);
        }
        let needs = |plan: &Construction| -> Option<Requirements> {
            recipes.resolve(&plan.requirements).ok()
        };
        let mut takes_apart_cache: BTreeMap<String, bool> = BTreeMap::new();
        let mut is_takes_apart = |plan: &Construction| -> bool {
            if let Some(&cached) = takes_apart_cache.get(plan.id.as_str()) {
                return cached;
            }
            let val = plan.rules.byproducts.is_some()
                && needs(plan).is_some_and(|n| n.components.is_empty());
            takes_apart_cache.insert(plan.id.clone(), val);
            val
        };
        let probe = std::cell::OnceCell::new();
        let get_probe = || {
            if self.player == site.stand {
                self
            } else {
                probe.get_or_init(|| self.standing_at(site.stand))
            }
        };
        let mut queue: BinaryHeap<_> = roots
            .iter()
            .map(|c| Reverse((u64::from(c.duration_moves), c.id.as_str())))
            .collect();
        let mut seen = BTreeSet::new();
        let mut fit = Vec::new();
        let mut reason = SkipReason::Blocked;
        while let Some(Reverse((time, id))) = queue.pop() {
            let Some(plan) = data.construction(id) else {
                continue;
            };
            if !seen.insert(id) || self.stands(plan, at) {
                continue;
            }
            let skills: BTreeMap<_, _> = plan
                .skills
                .keys()
                .map(|s| (s.clone(), multiple::worker_skill(self, worker, s)))
                .collect();
            if plan.skills.iter().any(|(s, &level)| skills[s] < level) {
                reason = SkipReason::Skill;
                continue;
            }
            let fitted = match self.blueprint_start_fit(site.stand, at, id, &skills) {
                Ok(bp) => {
                    if worker != Worker::Survivor
                        || !self.in_wave(gates::ITEMS_DECONSTRUCTION_CONDITIONS)
                        || bp.rules.dark_group
                    {
                        Ok(true)
                    } else {
                        Ok(get_probe().build_start_light(bp))
                    }
                }
                Err(err) => Err(err),
            };
            match fitted {
                Ok(true) => {
                    fit.push(plan);
                    continue;
                }
                Ok(false) => {
                    reason = SkipReason::Dark;
                    continue;
                }
                Err(_) => {}
            }
            let plan_takes_apart = is_takes_apart(plan);
            let ter_iter = plan
                .pre_terrain
                .as_deref()
                .into_iter()
                .flat_map(|t| data.constructions_with_post_terrain(t));
            let furn_iter = plan
                .pre_furniture
                .as_deref()
                .into_iter()
                .flat_map(|f| data.constructions_with_post_furniture(f));
            for next in ter_iter.chain(furn_iter) {
                if !seen.contains(next.id.as_str()) && (!plan_takes_apart || is_takes_apart(next)) {
                    queue.push(Reverse((
                        time + u64::from(next.duration_moves),
                        next.id.as_str(),
                    )));
                }
            }
        }
        if fit.is_empty() {
            return SquareWork::Skip(reason, None);
        }
        // Seen from the stand, not from where the walk for materials goes.
        let drop = match worker {
            Worker::Survivor => get_probe().drop_spot(worker, site.stand, busy),
            Worker::Resident(_) => self.drop_spot(worker, site.stand, busy),
        };
        let supply = |plan: &Construction| {
            let needs = needs(plan)?;
            Some(self.supply(&Errand {
                worker,
                needs: &needs,
                stand: site.stand,
                bring: Bring::Beside(drop.unwrap_or(site.stand)),
            }))
        };
        // A step with everything at hand first, else BN fetches for the
        // deepest step that was tried.
        if let Some(plan) = fit
            .iter()
            .find(|p| matches!(supply(p), Some(Supply::Ready)))
        {
            return SquareWork::Build(
                plan.id.clone(),
                self.build_duration(worker, plan.duration_moves),
            );
        }
        let mut lacking = None;
        for plan in fit.iter().rev() {
            match supply(plan) {
                Some(Supply::Fetch(haul)) if drop.is_some() => return SquareWork::Fetch(haul),
                Some(Supply::Missing(words)) => {
                    lacking.get_or_insert(words);
                }
                _ => {}
            }
        }
        SquareWork::Skip(SkipReason::Materials, lacking)
    }

    /// The squares beside `target` to work from, nearest first.
    fn stands_beside(&self, from: Point, target: Point) -> Vec<Point> {
        let mut beside: Vec<Point> = Direction::ALL
            .into_iter()
            .filter_map(|d| target.neighbor(d))
            .filter(|&p| self.map().standing_cost(p).is_some())
            .collect();
        beside.sort_by_key(|&p| (self.distance_to(from, p), p.y, p.x));
        beside
    }

    /// Choose the next paid stretch: a step, a haul, a resume, a takedown, or a construction.
    fn next_building(&mut self, worker: Worker, notes: &mut Building) -> Option<u32> {
        // A walk for materials must not drop a square that was chosen.
        let squares = work_squares(self, worker, u32::MAX);
        let busy: Vec<Point> = squares.keys().map(|&(y, x)| Point { x, y }).collect();
        loop {
            let from = self.place_of(worker)?;
            let site = match notes.site {
                Some(site) => site,
                None => {
                    let target = *notes
                        .rest
                        .iter()
                        .min_by_key(|&&p| (self.distance_to(from, p), p.y, p.x))?;
                    let stand = self.stands_beside(from, target).into_iter().find(|&p| {
                        !matches!(self.approach(worker, p, notes.run), Approach::Blocked)
                    });
                    let Some(stand) = stand else {
                        notes.skip(target, SkipReason::Unreachable);
                        continue;
                    };
                    let site = Site {
                        target,
                        stand,
                        hauls: 0,
                    };
                    notes.site = Some(site);
                    site
                }
            };
            let work = match squares.get(&(site.target.y, site.target.x)) {
                None => {
                    notes.leave(site.target);
                    continue;
                }
                Some(SquareKind::Unfinished) => {
                    let skills: BTreeMap<_, _> = self
                        .build_site(site.target)
                        .and_then(|s| s.plan)
                        .and_then(|id| self.map().catalog().construction(id))
                        .map(|p| {
                            p.skills
                                .keys()
                                .map(|k| (k.clone(), multiple::worker_skill(self, worker, k)))
                                .collect()
                        })
                        .unwrap_or_default();
                    match self.site_work_left(
                        site.target,
                        site.stand,
                        &skills,
                        worker != Worker::Survivor,
                    ) {
                        Ok(moves) => SquareWork::ResumeSite(moves),
                        Err("dark") => SquareWork::Skip(SkipReason::Dark, None),
                        Err("skill") => SquareWork::Skip(SkipReason::Skill, None),
                        Err(_) => SquareWork::Skip(SkipReason::Blocked, None),
                    }
                }
                Some(SquareKind::Blueprint(group)) => self.square_work(worker, site, group, &busy),
            };
            let (goal, act, moves) = match work {
                SquareWork::Done => {
                    notes.leave(site.target);
                    continue;
                }
                SquareWork::Skip(reason, lacking) => {
                    if let (None, Some(words)) = (&notes.lacking, lacking) {
                        notes.lacking = Some([words.ko, words.en]);
                    }
                    notes.skip(site.target, reason);
                    continue;
                }
                SquareWork::Fetch(haul) => {
                    let Some(goal) = self.stand_for(worker, haul.from) else {
                        notes.skip(site.target, SkipReason::Unreachable);
                        continue;
                    };
                    let moves = self.haul_moves(&haul);
                    (goal, BuildAct::Haul(haul), moves)
                }
                SquareWork::Build(id, moves) => (site.stand, BuildAct::Build(id), moves),
                SquareWork::ResumeSite(moves) => (site.stand, BuildAct::ResumeSite, moves),
                SquareWork::Deconstruct(id, moves) => {
                    (site.stand, BuildAct::Deconstruct(id), moves)
                }
            };
            match self.approach(worker, goal, notes.run) {
                Approach::There => {
                    if matches!(
                        act,
                        BuildAct::Build(_) | BuildAct::ResumeSite | BuildAct::Deconstruct(_)
                    ) {
                        self.noise(site.target, 72, self.elapsed_moves);
                    }
                    notes.act = Some(act);
                    return Some(moves.max(1));
                }
                Approach::Go(super::Act::Step(p), cost) => {
                    notes.act = Some(BuildAct::Step(p));
                    return Some(cost);
                }
                Approach::Go(super::Act::Open(p), cost) => {
                    notes.act = Some(BuildAct::Open(p));
                    return Some(cost);
                }
                Approach::Go(_, _) | Approach::Blocked => {
                    notes.skip(site.target, SkipReason::Unreachable);
                }
            }
        }
    }
}

fn fresh(world: &World<'_>, worker: Worker) -> Building {
    Building {
        rest: work_squares(world, worker, super::rules::RANGE)
            .keys()
            .map(|&(y, x)| Point { x, y })
            .collect(),
        run: worker == Worker::Survivor && world.running,
        ..Building::default()
    }
}

fn new_skip_lines(notes: &mut Building) -> Vec<Words> {
    let mut lines = Vec::new();
    for &reason in &notes.skipped {
        if notes.reported.insert(reason) {
            lines.push(reason.words(notes.lacking.as_ref()));
        }
    }
    lines
}

fn choices(world: &World<'_>, worker: Worker, target: &Target) -> Vec<Choice> {
    if !world.in_wave(gates::UI_MULTI_WORK_BUILD)
        || (worker != Worker::Survivor && !world.in_wave(gates::NPC_WORK))
        || *target != Target::Here
        || work_squares(world, worker, super::rules::RANGE).is_empty()
    {
        return Vec::new();
    }
    vec![Choice::default()]
}

fn plan(world: &World<'_>, order: &Order) -> Result<Plan, Words> {
    if !world.in_wave(gates::UI_MULTI_WORK_BUILD) {
        return Err(Words::new(
            "이 저장에서는 청사진 건설을 쓸 수 없습니다.",
            "Blueprint building is unavailable in this save.",
        ));
    }
    if let Some(why) = world.hindered(order.worker) {
        return Err(why);
    }
    let mut notes = fresh(world, order.worker);
    if notes.rest.is_empty() {
        return Err(Words::new(
            "근처에 청사진 구역이 없습니다.",
            "There is no blueprint zone nearby.",
        ));
    }
    let squares = notes.rest.len();
    let mut scratch = world.clone();
    let Some(moves) = scratch.next_building(order.worker, &mut notes) else {
        let first = new_skip_lines(&mut notes).into_iter().next();
        return Err(first
            .unwrap_or_else(|| Words::new("지을 것이 없습니다.", "There is nothing to build.")));
    };
    Ok(Plan {
        moves,
        note: Some(Words::new(
            format!("청사진 {squares}칸"),
            format!("Blueprint squares: {squares}"),
        )),
    })
}

fn start(world: &mut World<'_>, work: &mut Work) -> Result<()> {
    let mut notes = fresh(world, work.order.worker);
    let moves = world
        .next_building(work.order.worker, &mut notes)
        .context("nothing to build")?;
    work.total = moves;
    work.notes = serde_json::to_value(notes)?;
    Ok(())
}

fn ready(world: &World<'_>, work: &Work) -> Result<(), Words> {
    world.hindered(work.order.worker).map_or(Ok(()), Err)
}

/// Build the step on the square in work. False if it can no longer be done.
fn build(world: &mut World<'_>, worker: Worker, target: Point, stand: Point, id: &str) -> bool {
    let Some(plan) = world.map().catalog().construction(id) else {
        return false;
    };
    let skills = plan
        .skills
        .keys()
        .map(|s| (s.clone(), multiple::worker_skill(world, worker, s)))
        .collect();
    let beside = world
        .place_of(worker)
        .is_some_and(|here| chebyshev(here, target) == 1);
    if !beside {
        return false;
    }
    match worker {
        Worker::Survivor => world.construct_now(target, id, &skills).is_ok(),
        Worker::Resident(npc) => {
            let ids = multiple::resident_item_ids(world, npc, stand);
            world
                .construct_by_resident(target, stand, id, &skills, npc, &ids)
                .is_ok()
        }
    }
}

fn deconstruct(
    world: &mut World<'_>,
    worker: Worker,
    target: Point,
    stand: Point,
    id: &str,
) -> bool {
    let Some(plan) = world.map().catalog().takedown(id) else {
        return false;
    };
    let skills = plan
        .skills
        .keys()
        .map(|s| (s.clone(), multiple::worker_skill(world, worker, s)))
        .collect();
    let beside = world
        .place_of(worker)
        .is_some_and(|here| chebyshev(here, target) == 1);
    if !beside {
        return false;
    }
    match worker {
        Worker::Survivor => world
            .take_apart_now(target, id, stand, &skills, None)
            .is_ok(),
        Worker::Resident(npc) => {
            let ids = multiple::resident_item_ids(world, npc, stand);
            world
                .take_apart_now(target, id, stand, &skills, Some((npc, &ids)))
                .is_ok()
        }
    }
}

fn finish(world: &mut World<'_>, work: &mut Work) -> Result<Finish> {
    let worker = work.order.worker;
    let mut notes: Building = serde_json::from_value(work.notes.take())?;
    match notes.act.take() {
        Some(BuildAct::Step(p)) => {
            let extra = world.take_step(worker, super::Act::Step(p), work.total, &mut notes.run)?;
            if extra > 0 {
                notes.act = Some(BuildAct::Held);
                work.notes = serde_json::to_value(notes)?;
                return Ok(Finish {
                    said: Vec::new(),
                    next: Some(extra),
                });
            }
        }
        Some(BuildAct::Open(p)) => {
            world.take_step(worker, super::Act::Open(p), work.total, &mut notes.run)?;
        }
        Some(BuildAct::Held) | None => {}
        Some(BuildAct::Haul(haul)) => {
            if let Some(mut site) = notes.site {
                site.hauls = site.hauls.saturating_add(1);
                notes.site = Some(site);
                if world.bring(worker, &haul)?.is_none() || site.hauls >= HAUL_LIMIT {
                    notes.skip(site.target, SkipReason::Materials);
                }
            }
        }
        Some(BuildAct::Build(id)) => {
            if let Some(site) = notes.site {
                if build(world, worker, site.target, site.stand, &id) {
                    notes.built = notes.built.saturating_add(1);
                    // The square may want a further step, and others may
                    // now be possible.
                    notes.site = None;
                    notes.rest.append(&mut notes.passed);
                    notes.rest.sort_unstable_by_key(|p| (p.y, p.x));
                    notes.rest.dedup();
                    if notes.built >= BUILD_LIMIT {
                        notes.rest.clear();
                    }
                } else {
                    notes.skip(site.target, SkipReason::Blocked);
                }
            }
        }
        Some(BuildAct::ResumeSite) => {
            if let Some(site) = notes.site {
                let beside = world
                    .place_of(worker)
                    .is_some_and(|here| chebyshev(here, site.target) == 1);
                if beside && matches!(world.finish_site_now(site.target), Ok(true)) {
                    notes.built = notes.built.saturating_add(1);
                    notes.site = None;
                    notes.rest.append(&mut notes.passed);
                    notes.rest.sort_unstable_by_key(|p| (p.y, p.x));
                    notes.rest.dedup();
                    if notes.built >= BUILD_LIMIT {
                        notes.rest.clear();
                    }
                } else {
                    notes.skip(site.target, SkipReason::Blocked);
                }
            }
        }
        Some(BuildAct::Deconstruct(id)) => {
            if let Some(site) = notes.site {
                if deconstruct(world, worker, site.target, site.stand, &id) {
                    notes.built = notes.built.saturating_add(1);
                    notes.site = None;
                    notes.rest.append(&mut notes.passed);
                    notes.rest.sort_unstable_by_key(|p| (p.y, p.x));
                    notes.rest.dedup();
                    if notes.built >= BUILD_LIMIT {
                        notes.rest.clear();
                    }
                } else {
                    notes.skip(site.target, SkipReason::Blocked);
                }
            }
        }
    }
    let next = world.next_building(worker, &mut notes);
    let mut said: Vec<Words> = new_skip_lines(&mut notes)
        .into_iter()
        .map(|w| told(world, worker, w))
        .collect();
    if next.is_none() {
        said.push(told(
            world,
            worker,
            Words::new(
                format!("청사진 건설을 마쳤습니다 (건설 {}).", notes.built),
                format!("Finished the blueprints (built {}).", notes.built),
            ),
        ));
    } else {
        work.notes = serde_json::to_value(notes)?;
    }
    Ok(Finish { said, next })
}

fn check(world: &World<'_>, work: &Work) -> Result<()> {
    ensure!(
        work.order.target == Target::Here,
        "blueprint building has no target"
    );
    ensure!(
        work.order.worker == Worker::Survivor || world.in_wave(gates::NPC_WORK),
        "resident cannot build blueprints in this save"
    );
    let notes: Building = serde_json::from_value(work.notes.clone())?;
    let map = world
        .zone_map(&work.zone)
        .context("building on an unknown floor")?;
    let inside = |p: Point| map.at(p).is_some();
    ensure!(
        notes
            .rest
            .windows(2)
            .all(|w| (w[0].y, w[0].x) < (w[1].y, w[1].x))
            && notes.rest.iter().chain(&notes.passed).all(|&p| inside(p)),
        "invalid blueprint squares"
    );
    if let Some(site) = notes.site {
        ensure!(
            notes.rest.contains(&site.target)
                && inside(site.stand)
                && chebyshev(site.stand, site.target) == 1,
            "invalid building site"
        );
    }
    match notes.act {
        None | Some(BuildAct::Held) => {}
        Some(BuildAct::Step(p) | BuildAct::Open(p)) => {
            ensure!(inside(p), "invalid building step square");
        }
        Some(BuildAct::Haul(haul)) => {
            ensure!(
                notes.site.is_some()
                    && haul.count > 0
                    && inside(haul.from)
                    && haul.to.is_some_and(inside)
                    && (1..=world.items.last_id).contains(&haul.item),
                "invalid building haul"
            );
        }
        Some(BuildAct::Build(id)) => {
            ensure!(
                notes.site.is_some() && map.catalog().construction(&id).is_some(),
                "invalid building step"
            );
        }
        Some(BuildAct::ResumeSite) => {
            ensure!(
                notes
                    .site
                    .is_some_and(|site| world.has_live_site(&work.zone, site.target)),
                "invalid unfinished building site"
            );
        }
        Some(BuildAct::Deconstruct(id)) => {
            ensure!(
                world.in_wave(gates::ITEMS_DECONSTRUCTION_TAKE_APART)
                    && notes.site.is_some()
                    && map.catalog().takedown(&id).is_some(),
                "invalid deconstruction step"
            );
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        character::CharacterProfile,
        work::{WorkEnd, WorkReport},
        Calendar, Catalog, MapSpec, Survivor, Wave, WorldSnapshot,
    };
    use serde_json::json;

    fn data() -> &'static Catalog {
        crate::catalog::checkout::data()
    }

    fn at(x: u16, y: u16) -> Point {
        Point { x, y }
    }

    fn bare(wave: Option<Wave>) -> World<'static> {
        let data = data();
        let spec: MapSpec = serde_json::from_value(json!({
            "rows": vec!["............"; 4], "fill_ter": "t_dirt",
        }))
        .unwrap();
        let mut world = World::new(spec.build(data).unwrap(), at(0, 1)).unwrap();
        if let Some(wave) = wave {
            world.enable_wave(wave).unwrap();
        }
        let survivor = Survivor::new(data);
        let mut profile = CharacterProfile::valley(survivor, 0);
        profile.skills.insert("fabrication".into(), 2);
        world.set_survivor(profile.survivor(data)).unwrap();
        world.enable_training(&profile).unwrap();
        world.set_manual_pickup(true);
        let noon = Calendar::new(20, 12, 14).unwrap();
        world.enable_settlement(noon).unwrap();
        world
    }

    /// A blueprint of `group` from `from` to `to`, and a loot zone with the
    /// given stacks on the far side of the yard.
    fn yard(
        wave: Option<Wave>,
        group: &str,
        from: Point,
        to: Point,
        stock: &[(&str, u32)],
    ) -> World<'static> {
        let mut world = bare(wave);
        let zone = world.add_loot_zone(ZONE, from, to).unwrap();
        let options = data()
            .loot_catalog()
            .unwrap()
            .blueprint(group)
            .unwrap()
            .options(Default::default());
        world.set_loot_zone_options(zone, options).unwrap();
        world
            .add_loot_zone("LOOT_UNSORTED", at(8, 1), at(10, 1))
            .unwrap();
        for (i, &(id, count)) in stock.iter().enumerate() {
            world
                .place_item_by_id(at(8 + (i % 3) as u16, 1), id, count)
                .unwrap();
        }
        world
    }

    fn order() -> Order {
        Order {
            worker: Worker::Survivor,
            target: Target::Here,
            pick: String::new(),
            tool: None,
            answer: Default::default(),
        }
    }

    fn start_job(world: &mut World<'static>, budget: u32) -> Result<WorkReport> {
        world.start_work(BUILD.id, order(), budget)
    }

    fn furniture(world: &World<'_>, p: Point) -> Option<String> {
        world.map().at(p)?.furniture.map(|f| f.id.clone())
    }

    fn said(report: &WorkReport, part: &str) -> usize {
        report.said.iter().filter(|w| w.en.contains(part)).count()
    }

    fn state(world: &World<'_>) -> serde_json::Value {
        serde_json::to_value(world.snapshot().unwrap()).unwrap()
    }

    const BENCHES: [(&str, u32); 3] = [("2x4", 8), ("nail", 20), ("hammer", 1)];

    /// What: the materials and the hammer come from a loot zone and both
    /// marked benches are built. Why: first acceptance line. How: run the job
    /// to its end and look at the two squares.
    #[test]
    fn materials_are_fetched_and_the_blueprint_is_built() {
        let mut world = yard(
            Some(Wave::CURRENT),
            "build_bench",
            at(3, 1),
            at(4, 1),
            &BENCHES,
        );
        let report = start_job(&mut world, u32::MAX).unwrap();
        assert_eq!(report.end, WorkEnd::Finished, "{:?}", report.said);
        for x in [3, 4] {
            assert_eq!(
                furniture(&world, at(x, 1)).as_deref(),
                Some("f_bench"),
                "{:?}",
                report.said
            );
        }
        assert_eq!(said(&report, "built 2"), 1, "{:?}", report.said);
        assert!(!world.instances().any(|i| world.item_id(i.kind) == "2x4"));
    }

    /// What: a wall is raised in its two steps from an empty square. Why: the
    /// zone names the last step only, and BN finds the steps before it. How:
    /// mark one square with the wooden wall and check the terrain.
    #[test]
    fn the_steps_before_the_blueprint_are_built_first() {
        let mut world = yard(
            Some(Wave::CURRENT),
            "build_wood_wall",
            at(3, 1),
            at(3, 1),
            &[
                ("2x4", 10),
                ("nail", 40),
                ("hammer", 1),
                ("wood_panel", 2),
                ("saw", 1),
            ],
        );
        let report = start_job(&mut world, u32::MAX).unwrap();
        assert_eq!(report.end, WorkEnd::Finished);
        assert_eq!(
            world.map().at(at(3, 1)).unwrap().terrain.id,
            "t_wall_wood",
            "{:?}",
            report.said
        );
    }

    /// What: with material for one bench only, the other square is passed by
    /// and the reason is told once; without the tool nothing starts. Why:
    /// second acceptance line. How: run with half the planks, then plan a
    /// yard with no hammer.
    #[test]
    fn a_square_without_materials_is_skipped_and_told_once() {
        let mut world = yard(
            Some(Wave::CURRENT),
            "build_bench",
            at(3, 1),
            at(5, 1),
            &[("2x4", 4), ("nail", 10), ("hammer", 1)],
        );
        let mut reports = vec![start_job(&mut world, 3000).unwrap()];
        while reports.last().unwrap().end == WorkEnd::Spent {
            reports.push(world.continue_work(3000).unwrap());
        }
        let told: usize = reports
            .iter()
            .map(|r| said(r, "without the tools or materials"))
            .sum();
        assert_eq!(told, 1);
        let built = [3, 4, 5]
            .into_iter()
            .filter(|&x| furniture(&world, at(x, 1)).is_some())
            .count();
        assert_eq!(built, 1);

        let mut bare_handed = yard(
            Some(Wave::CURRENT),
            "build_bench",
            at(3, 1),
            at(4, 1),
            &[("2x4", 8), ("nail", 20)],
        );
        let before = state(&bare_handed);
        let why = start_job(&mut bare_handed, u32::MAX).unwrap_err();
        assert!(
            format!("{why:#}").contains("without the tools or materials"),
            "{why:#}"
        );
        assert_eq!(state(&bare_handed), before);
    }

    /// What: a save in the middle of the job loads and ends like a job that
    /// was never saved. Why: the hauls and the square in work are saved state.
    /// How: stop after each few moves, reload, and compare the final world.
    #[test]
    fn a_saved_job_goes_on_after_loading() {
        let fresh = || {
            yard(
                Some(Wave::CURRENT),
                "build_bench",
                at(3, 1),
                at(4, 1),
                &BENCHES,
            )
        };
        let mut calm = fresh();
        start_job(&mut calm, u32::MAX).unwrap();
        let mut world = fresh();
        let mut end = start_job(&mut world, 700).unwrap().end;
        let mut loads = 0;
        while end == WorkEnd::Spent {
            let save: WorldSnapshot = serde_json::from_value(state(&world)).unwrap();
            let mut next = bare(Some(Wave::CURRENT));
            next.restore_snapshot(&save, |_| Ok(bare(Some(Wave::CURRENT))))
                .unwrap();
            assert_eq!(state(&next), state(&world));
            world = next;
            loads += 1;
            end = world.continue_work(700).unwrap().end;
        }
        assert_eq!(end, WorkEnd::Finished);
        assert!(loads > 2);
        assert_eq!(state(&world), state(&calm));
    }

    /// What: a campaign of an earlier release has no blueprint job and stays
    /// as it was. Why: released saves must not change. How: ask for the
    /// choices and start the job with the gate closed.
    #[test]
    fn an_earlier_release_does_not_offer_the_job() {
        let wave = Wave::of_release("0.209.0");
        assert!(wave.is_some());
        let mut world = yard(wave, "build_bench", at(3, 1), at(4, 1), &BENCHES);
        assert!(choices(&world, Worker::Survivor, &Target::Here).is_empty());
        let before = state(&world);
        assert!(start_job(&mut world, u32::MAX).is_err());
        assert_eq!(state(&world), before);
    }

    /// What: a saved record with a square outside the map is refused. Why:
    /// saves are untrusted. How: change the notes and run `check`.
    #[test]
    fn a_bad_saved_record_is_refused() {
        let mut world = yard(
            Some(Wave::CURRENT),
            "build_bench",
            at(3, 1),
            at(4, 1),
            &BENCHES,
        );
        let mut work = Work::new(&world, &BUILD, order(), &Default::default());
        start(&mut world, &mut work).unwrap();
        check(&world, &work).unwrap();
        let mut notes: Building = serde_json::from_value(work.notes.clone()).unwrap();
        notes.act = Some(BuildAct::Step(at(99, 0)));
        work.notes = serde_json::to_value(notes).unwrap();
        assert!(check(&world, &work).is_err());
    }

    /// What: a `deconstruct_simple_furniture` blueprint takes apart an
    /// `EASY_DECONSTRUCT` workbench and survives a save mid-job. Why:
    /// `ui-multi-work-build` deconstruction blueprints. How: place
    /// `f_workbench` on `(3, 1)` under the blueprint zone, run in chunks with
    /// reload, and verify the furniture is gone and `workbench` dropped.
    #[test]
    fn a_deconstruction_blueprint_takes_apart_furniture() {
        let setup = |wave| {
            let mut world = bare(wave);
            let mut cell = world.map().at(at(3, 1)).unwrap();
            cell.furniture = Some(data().furniture("f_workbench").unwrap());
            world.edit_site(at(3, 1), cell);
            let zone = world.add_loot_zone(ZONE, at(3, 1), at(3, 1)).unwrap();
            let options = data()
                .loot_catalog()
                .unwrap()
                .blueprint("deconstruct_simple_furniture")
                .unwrap()
                .options(Default::default());
            world.set_loot_zone_options(zone, options).unwrap();
            world
        };
        let mut calm = setup(Some(Wave::CURRENT));
        let report = start_job(&mut calm, u32::MAX).unwrap();
        assert_eq!(report.end, WorkEnd::Finished, "{:?}", report.said);
        assert!(furniture(&calm, at(3, 1)).is_none());
        assert!(calm
            .instances()
            .any(|it| calm.item_id(it.kind) == "workbench"));

        let mut world = setup(Some(Wave::CURRENT));
        let first = start_job(&mut world, 500).unwrap();
        assert_eq!(first.end, WorkEnd::Spent);
        let save: WorldSnapshot = serde_json::from_value(state(&world)).unwrap();
        let mut loaded = bare(Some(Wave::CURRENT));
        loaded
            .restore_snapshot(&save, |_| Ok(bare(Some(Wave::CURRENT))))
            .unwrap();
        assert_eq!(state(&loaded), state(&world));
        let rest = loaded.continue_work(u32::MAX).unwrap();
        assert_eq!(rest.end, WorkEnd::Finished);
        assert!(furniture(&loaded, at(3, 1)).is_none());
        assert_eq!(state(&loaded), state(&calm));

        // Earlier release without deconstruction take-apart rejects it.
        let old_wave = Wave::of_release("0.209.0");
        let mut old_world = setup(old_wave);
        let before = state(&old_world);
        assert!(start_job(&mut old_world, u32::MAX).is_err());
        assert_eq!(state(&old_world), before);
        let mut work = Work::new(&world, &BUILD, order(), &Default::default());
        start(&mut world, &mut work).unwrap();
        let mut notes: Building = serde_json::from_value(work.notes.clone()).unwrap();
        notes.act = Some(BuildAct::Deconstruct("deconstruct_simple_furniture".into()));
        work.notes = serde_json::to_value(notes).unwrap();
        assert!(check(&old_world, &work).is_err());
        work.order.worker = Worker::Resident(1);
        assert!(check(&old_world, &work).is_err());
    }
}
