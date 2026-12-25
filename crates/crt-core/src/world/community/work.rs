//! Work that a companion does alone, BN's `ACT_MOVE_LOOT` and the
//! `ACT_MULTIPLE_*` activities. The resident walks to the zones of the work
//! and runs the same jobs as the survivor, so tools, strength and speed set
//! the pace. While at work the resident stands guard; the duty from before
//! comes back when the work ends or is stopped.

use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};

use super::features::{Actor, Feature, Turn};
use super::{Duty, World};
use crate::{
    world::{
        chores::{
            build::BUILD,
            farm::FARM,
            gather::{MINE, PLANKS},
            sorting::SORT,
            Approach,
        },
        gates,
        work::{Job, Order, Target, Work, WorkEnd, Worker},
        ZoneSearch, YOUR_FOLLOWERS,
    },
    Point,
};

/// `ACTIVITY_SEARCH_DISTANCE` of BN.
const RANGE: u32 = 60;
/// Far more than the raw moves of any body.
const MOST_CUT: u32 = 100_000_000;

/// What a companion can be asked to do.
#[derive(Clone, Copy, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum LaborKind {
    Sort,
    /// Farming: harvest, till and sow, BN's `do_farming`.
    Till,
    ChopTrees,
    ChopPlanks,
    Fish,
    Mine,
    Butcher,
    Dissect,
    Build,
}

impl LaborKind {
    pub const ALL: [Self; 9] = [
        Self::Sort,
        Self::Till,
        Self::ChopTrees,
        Self::ChopPlanks,
        Self::Fish,
        Self::Mine,
        Self::Butcher,
        Self::Dissect,
        Self::Build,
    ];

    /// The zone job that does this work from where the resident stands.
    fn chore(self) -> Option<&'static Job> {
        match self {
            Self::Sort => Some(&SORT),
            Self::Till => Some(&FARM),
            Self::ChopPlanks => Some(&PLANKS),
            Self::Mine => Some(&MINE),
            Self::Build => Some(&BUILD),
            Self::ChopTrees | Self::Fish | Self::Butcher | Self::Dissect => None,
        }
    }

    fn zone(self) -> &'static str {
        match self {
            Self::Sort => "LOOT_UNSORTED",
            Self::Till => "FARM_PLOT",
            Self::ChopTrees => "CHOP_TREES",
            Self::ChopPlanks => "LOOT_WOOD",
            Self::Fish => "FISHING_SPOT",
            Self::Mine => "MINING",
            Self::Butcher | Self::Dissect => "LOOT_CORPSE",
            Self::Build => "CONSTRUCTION_BLUEPRINT",
        }
    }

    fn jobs(self) -> &'static [&'static str] {
        match self {
            Self::Sort => &["sort_loot"],
            Self::Till => &["farm_plots"],
            Self::ChopTrees => &["chop_tree", "chop_logs"],
            Self::ChopPlanks => &["multi_chop_planks"],
            Self::Fish => &["fish"],
            Self::Mine => &["multi_mine"],
            Self::Butcher | Self::Dissect => &[],
            Self::Build => &["build_blueprint"],
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
struct Cut {
    at: Point,
    slot: usize,
    died: u64,
    left: u32,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    dissect: bool,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Labor {
    kind: LaborKind,
    /// The duty to take up again.
    previous: Duty,
    /// The floor of the work.
    zone: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    job: Option<Box<Work>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    cut: Option<Cut>,
    /// Squares that could not be worked.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    skipped: Vec<Point>,
}

pub(super) const LABOR: Feature = Feature {
    name: "labor",
    wave: gates::NPC_WORK,
    check: Some(|case| {
        let Some(labor) = &case.npc.features.labor else {
            return Ok(());
        };
        let world = case.world;
        let map = world
            .zone_map(&labor.zone)
            .context("work of a resident on an unknown floor")?;
        ensure!(
            labor.job.is_none() || labor.cut.is_none(),
            "conflicting resident work state"
        );
        ensure!(
            match labor.kind {
                LaborKind::Butcher => world.butchery_methods_enabled(),
                LaborKind::Dissect => {
                    world.butchery_methods_enabled() && world.in_wave(gates::ITEMS_DISSECTION)
                }
                _ => true,
            },
            "unavailable resident labor"
        );
        ensure!(
            labor.skipped.iter().all(|&p| map.at(p).is_some()),
            "invalid skipped squares"
        );
        if let Some(cut) = labor.cut {
            let matches_kind = if cut.dissect {
                labor.kind == LaborKind::Dissect
            } else {
                labor.kind == LaborKind::Butcher
            };
            ensure!(
                matches_kind
                    && map.at(cut.at).is_some()
                    && cut.died <= world.elapsed_moves
                    && (1..=MOST_CUT).contains(&cut.left),
                "invalid butchering of a resident"
            );
        }
        if let Some(work) = &labor.job {
            ensure!(
                labor.kind.jobs().contains(&work.job.as_str())
                    && work.order.worker == Worker::Resident(case.npc.id)
                    && work.zone == labor.zone
                    && work.worked <= work.total,
                "invalid work of a resident"
            );
            let job = crate::world::work::Job::named(&work.job).context("unknown job")?;
            (job.check)(world, work)?;
        }
        Ok(())
    }),
    pass: |w, id, _| {
        let npc = w.resident(id);
        if npc.features.labor.is_some() && (!npc.alive() || npc.hostile || npc.duty != Duty::Guard)
        {
            w.npc_mut(id).features.labor = None;
        }
    },
    busy: |_, npc| npc.features.labor.is_some(),
    act: |w, actor| w.labor_turn(actor),
    ..Feature::NONE
};

impl World<'_> {
    /// What the resident is at work on.
    pub fn resident_labor(&self, id: u32) -> Option<LaborKind> {
        Some(self.npc(id)?.features.labor.as_ref()?.kind)
    }

    /// Whether this companion can take up the work now.
    pub fn labor_ready(&self, id: u32, kind: LaborKind) -> bool {
        self.in_wave(gates::NPC_WORK)
            && self.in_wave(gates::F_SITE_WORK)
            && self.obeys_player(id)
            && !self.is_vehicle_passenger(id)
            && self.npc(id).is_some_and(|n| {
                n.alive() && n.zone == self.active_zone() && self.resident_labor(id) != Some(kind)
            })
            && match kind {
                LaborKind::Sort
                | LaborKind::Till
                | LaborKind::ChopPlanks
                | LaborKind::Mine
                | LaborKind::Build => self.chore_order(id, kind).is_some(),
                LaborKind::ChopTrees | LaborKind::Fish => {
                    self.labor_tool(id, kind) && !self.labor_squares(id, kind).is_empty()
                }
                LaborKind::Butcher => {
                    self.butchery_methods_enabled()
                        && self.labor_tool(id, kind)
                        && !self.labor_squares(id, kind).is_empty()
                }
                LaborKind::Dissect => {
                    self.butchery_methods_enabled()
                        && self.in_wave(gates::ITEMS_DISSECTION)
                        && self.labor_tool(id, kind)
                        && !self.labor_squares(id, kind).is_empty()
                }
            }
    }

    pub(super) fn assign_labor(&mut self, id: u32, kind: LaborKind) -> Result<()> {
        ensure!(self.labor_ready(id, kind), "no such work for this resident");
        let zone = self.active_zone().to_owned();
        let npc = self.npc_mut(id);
        let previous = npc.features.labor.as_ref().map_or(npc.duty, |l| l.previous);
        npc.duty = Duty::Guard;
        npc.features.labor = Some(Labor {
            kind,
            previous,
            zone,
            job: None,
            cut: None,
            skipped: Vec::new(),
        });
        Ok(())
    }

    /// End the work and take up the duty from before.
    pub(super) fn end_labor(&mut self, id: u32) {
        let npc = self.npc_mut(id);
        if let Some(labor) = npc.features.labor.take() {
            npc.duty = labor.previous;
        }
    }

    pub(super) fn stop_labor(&mut self, id: u32) -> Result<()> {
        ensure!(
            self.resident_labor(id).is_some(),
            "this resident is not at work"
        );
        self.end_labor(id);
        Ok(())
    }

    /// Whether the resident carries the tool of the work.
    fn labor_tool(&self, id: u32, kind: LaborKind) -> bool {
        let Some(gear) = self.npc(id).and_then(|n| n.gear.as_ref()) else {
            return false;
        };
        let recipes = self.map().catalog().recipe_catalog().ok();
        gear.ids()
            .filter_map(|item| self.cargo_item(item))
            .any(|item| {
                let quality = |q: &str| {
                    recipes
                        .as_ref()
                        .and_then(|r| r.quality(self.item_id(item.kind), q))
                        .is_some_and(|level| level >= 1)
                };
                match kind {
                    LaborKind::Sort
                    | LaborKind::Till
                    | LaborKind::ChopPlanks
                    | LaborKind::Mine
                    | LaborKind::Build => true,
                    LaborKind::Butcher => quality("BUTCHER"),
                    LaborKind::Dissect => quality("CUT_FINE"),
                    LaborKind::ChopTrees => quality("AXE"),
                    LaborKind::Fish => self.item_definition(item.kind).is_some_and(|def| {
                        def.use_actions.contains("FISH_ROD")
                            || def.uses.values().any(|used| used.action == "FISH_ROD")
                    }),
                }
            })
    }

    /// Whether a zone square still has something to do.
    fn labor_wanted(&self, kind: LaborKind, at: Point) -> bool {
        let Some(cell) = self.map().at(at) else {
            return false;
        };
        match kind {
            LaborKind::Sort
            | LaborKind::Till
            | LaborKind::ChopPlanks
            | LaborKind::Mine
            | LaborKind::Build => true,
            LaborKind::Butcher | LaborKind::Dissect => {
                self.corpses().any(|body| body.position == at)
            }
            LaborKind::ChopTrees => {
                cell.terrain.flags.contains("TREE")
                    || matches!(cell.terrain.id.as_str(), "t_trunk" | "t_stump")
            }
            LaborKind::Fish => cell.terrain.flags.contains("FISHABLE"),
        }
    }

    /// The squares that are left, nearest first.
    fn labor_squares(&self, id: u32, kind: LaborKind) -> Vec<Point> {
        let Some(npc) = self.npc(id) else {
            return Vec::new();
        };
        let (Some(origin), Some(from)) = (
            self.zone_square(Point { x: 0, y: 0 }),
            self.zone_square(npc.position),
        ) else {
            return Vec::new();
        };
        let search = ZoneSearch {
            range: RANGE,
            ..ZoneSearch::new(&from)
        };
        let skipped = npc.features.labor.as_ref().map(|l| &l.skipped);
        let mut squares: Vec<Point> = self
            .loot_squares_near(kind.zone(), search, None)
            .into_iter()
            .filter(|sq| !self.has_loot_zone("LOOT_IGNORE", sq, YOUR_FOLLOWERS))
            .filter_map(|sq| {
                Some(Point {
                    x: u16::try_from(sq.at[0].checked_sub(origin.at[0])?).ok()?,
                    y: u16::try_from(sq.at[1].checked_sub(origin.at[1])?).ok()?,
                })
            })
            .filter(|&p| !skipped.is_some_and(|s| s.contains(&p)) && self.labor_wanted(kind, p))
            .collect();
        squares.sort_by_key(|&p| (self.distance_to(npc.position, p), p.y, p.x));
        squares.dedup();
        squares
    }

    fn chore_order(&self, id: u32, kind: LaborKind) -> Option<(Order, crate::world::work::Plan)> {
        let job = kind.chore()?;
        let order = Order {
            worker: Worker::Resident(id),
            target: Target::Here,
            pick: String::new(),
            tool: None,
            answer: Default::default(),
        };
        if !self.in_wave(job.wave) || (job.choices)(self, order.worker, &order.target).is_empty() {
            return None;
        }
        let plan = (job.plan)(self, &order).ok()?;
        Some((order, plan))
    }

    /// The first job of the work that can be done on a square in reach.
    fn labor_offer(&self, id: u32, kind: LaborKind, at: Point) -> Option<Box<Work>> {
        let offer = self
            .work_offers(Worker::Resident(id), &Target::Square(at))
            .into_iter()
            .find(|o| kind.jobs().contains(&o.job.id) && o.plan.is_ok())?;
        let plan = offer.plan.ok()?;
        Some(Box::new(Work::new(self, offer.job, offer.order, &plan)))
    }

    fn start_labor_job(&mut self, mut work: Box<Work>) -> Option<Box<Work>> {
        let job = crate::world::work::Job::named(&work.job)?;
        let mut next = self.clone();
        (job.start)(&mut next, &mut work).ok()?;
        *self = next;
        Some(work)
    }

    fn labor_turn(&mut self, actor: &Actor) -> Option<Turn> {
        let id = actor.id;
        let npc = self.resident(id);
        let mut labor = npc.features.labor.clone()?;
        if npc.duty != Duty::Guard || npc.zone != labor.zone || npc.hostile {
            self.npc_mut(id).features.labor = None;
            return None;
        }
        if npc.webbed > 0 {
            return None;
        }
        let moves = npc.moves;
        if let Some(mut work) = labor.job.take() {
            let zoned = labor.kind.chore().is_some();
            match self.carry_on(&mut work, moves) {
                Ok(report) => {
                    let npc = self.npc_mut(id);
                    npc.moves = npc.moves.saturating_sub(report.moves);
                    match report.end {
                        WorkEnd::Spent => labor.job = Some(work),
                        WorkEnd::Finished if !zoned => {
                            if labor.kind == LaborKind::Fish {
                                if let Target::Square(p) = work.order.target {
                                    labor.skipped.push(p);
                                }
                            }
                        }
                        _ if !zoned => {
                            if let Target::Square(p) = work.order.target {
                                labor.skipped.push(p);
                            }
                        }
                        _ => {
                            self.end_labor(id);
                            return Some(Turn::Done);
                        }
                    }
                }
                Err(_) => {
                    let Target::Square(p) = work.order.target else {
                        self.end_labor(id);
                        return Some(Turn::Done);
                    };
                    labor.skipped.push(p);
                    self.npc_mut(id).moves = 0;
                }
            }
        } else if let Some(mut cut) = labor.cut {
            let lies = self
                .corpses()
                .any(|b| b.slot == cut.slot && b.died_at == cut.died && b.position == cut.at);
            let possible = if cut.dissect {
                self.resident_dissect_moves(id, cut.slot).is_some()
            } else {
                self.resident_cut_moves(id, cut.slot).is_some()
            };
            if actor.at.x.abs_diff(cut.at.x) > 1
                || actor.at.y.abs_diff(cut.at.y) > 1
                || !lies
                || !possible
            {
                labor.cut = None;
            } else {
                let spent = moves.min(cut.left);
                cut.left -= spent;
                self.npc_mut(id).moves -= spent;
                labor.cut = Some(cut);
                if cut.left == 0 {
                    labor.cut = None;
                    let mut next = self.clone();
                    let result = if cut.dissect {
                        next.resident_dissect(id, cut.slot)
                    } else {
                        next.resident_cut(id, cut.slot)
                    };
                    match result {
                        Ok(()) => *self = next,
                        Err(_) => labor.skipped.push(cut.at),
                    }
                }
            }
        } else if let Some(chore) = labor.kind.chore() {
            let work = self.chore_order(id, labor.kind).and_then(|(order, plan)| {
                let work = Box::new(Work::new(self, chore, order, &plan));
                self.start_labor_job(work)
            });
            let Some(work) = work else {
                self.end_labor(id);
                return Some(Turn::Done);
            };
            labor.job = Some(work);
        } else {
            let squares = self.labor_squares(id, labor.kind);
            let Some(&target) = squares.first() else {
                self.end_labor(id);
                return Some(Turn::Done);
            };
            if !self.labor_tool(id, labor.kind) {
                self.end_labor(id);
                return Some(Turn::Done);
            }
            self.seek_labor(id, &mut labor, target);
        }
        self.npc_mut(id).features.labor = Some(labor);
        Some(Turn::Done)
    }

    /// Walk towards a square, or begin its work when beside it.
    fn seek_labor(&mut self, id: u32, labor: &mut Labor, target: Point) {
        let worker = Worker::Resident(id);
        let Some(stand) = self.stand_for(worker, target) else {
            labor.skipped.push(target);
            return;
        };
        match self.approach(worker, stand, false) {
            Approach::There => {
                if matches!(labor.kind, LaborKind::Butcher | LaborKind::Dissect) {
                    let dissect = labor.kind == LaborKind::Dissect;
                    let cut = self
                        .corpses()
                        .filter(|body| body.position == target)
                        .find_map(|body| {
                            let left = if dissect {
                                self.resident_dissect_moves(id, body.slot)?
                            } else {
                                self.resident_cut_moves(id, body.slot)?
                            };
                            Some(Cut {
                                at: target,
                                slot: body.slot,
                                died: body.died_at,
                                left: left.clamp(1, MOST_CUT),
                                dissect,
                            })
                        });
                    match cut {
                        Some(cut) => labor.cut = Some(cut),
                        None => labor.skipped.push(target),
                    }
                    return;
                }
                let work = self
                    .labor_offer(id, labor.kind, target)
                    .and_then(|work| self.start_labor_job(work));
                match work {
                    Some(work) => labor.job = Some(work),
                    None => {
                        labor.skipped.push(target);
                    }
                }
            }
            Approach::Go(act, cost) => {
                // Moves pile up until the step is paid.
                if self.resident(id).moves < cost {
                    return;
                }
                match self.take_step(worker, act, cost, &mut false) {
                    Ok(extra) => {
                        let npc = self.npc_mut(id);
                        npc.moves = npc.moves.saturating_sub(cost.saturating_add(extra));
                    }
                    Err(_) => {
                        labor.skipped.push(target);
                    }
                }
            }
            Approach::Blocked => {
                labor.skipped.push(target);
            }
        }
    }
}

#[cfg(test)]
mod tests;
