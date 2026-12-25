//! Constructions that BN had begun. Their materials are already spent: the
//! survivor can finish one without paying again, or take it down and get them
//! back once. What BN saved stays with the map (`map/sites.rs`). This floor
//! record keeps only what happened since.

use std::collections::BTreeMap;

use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};

use super::{index, World};
use crate::{
    character::StartingItem,
    map::sites::{counter, SavedSite},
    world::items::{ItemDrop, LiquidDrop},
    Construction, Point, MOVES_PER_TURN,
};

/// Work and the rest of work are kept in hundredths of a move, so that a
/// faster builder loses nothing between two sessions.
const SCALE: u64 = 100;

/// What became of an imported site. An untouched one has no row.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Work {
    /// Work left, in hundredths of a move. Always less than at the import.
    Left(u64),
    /// Finished or taken down.
    Gone,
}

/// An unfinished construction on the current floor, for the front ends.
pub struct BuildSite<'w> {
    /// None for a site of an old BN version.
    pub plan: Option<&'w str>,
    /// Hundredths, 0 to 100, as BN shows them.
    pub percent: u32,
    /// Moves left at the present building speed. None when this version
    /// cannot finish the plan.
    pub left: Option<u32>,
    /// What comes back when it is taken down: item id and number of pieces
    /// or charges.
    pub parts: BTreeMap<&'w str, u32>,
}

/// What a session on a site did.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SiteReport {
    pub moves: u32,
    pub completed: bool,
    /// The survivor lacks a skill and had to stop after one turn.
    pub unskilled: bool,
    /// Pieces and charges of by-products that were placed.
    pub leftovers: u32,
}

/// What became of the saved items of a site that was taken down.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Reclaimed {
    pub placed: usize,
    pub spilled: usize,
    pub lost: usize,
}

fn find(sites: &[(Point, SavedSite)], p: Point) -> Option<&SavedSite> {
    let at = sites.binary_search_by_key(&(p.y, p.x), |(q, _)| (q.y, q.x));
    Some(&sites[at.ok()?].1)
}

impl<'a> World<'a> {
    fn site_work(&self, zone: &str, p: Point) -> Option<Work> {
        let map = self.zone_map(zone)?;
        let works = &self.settlement.as_ref()?.zones.get(zone)?.works;
        works.get(&index(map, p)).copied()
    }

    /// The saved record of a site that is neither finished nor taken down.
    fn saved_site(&self, zone: &str, p: Point) -> Option<&SavedSite> {
        self.settlement.as_ref()?;
        let site = find(&self.zone_map(zone)?.native.as_ref()?.sites, p)?;
        (self.site_work(zone, p) != Some(Work::Gone)).then_some(site)
    }

    pub(in crate::world) fn has_live_site(&self, zone: &str, p: Point) -> bool {
        self.saved_site(zone, p).is_some()
    }

    /// Whether the import left a site on this floor, finished ones too.
    pub fn has_build_sites(&self) -> bool {
        self.map
            .native
            .as_ref()
            .is_some_and(|floor| !floor.sites.is_empty())
    }

    /// Live unfinished construction squares on the active floor within
    /// `range` of `from`.
    pub(in crate::world) fn live_site_points(&self, from: Point, range: u32) -> Vec<Point> {
        let Some(floor) = self.map.native.as_ref() else {
            return Vec::new();
        };
        let zone = self.active_zone();
        floor
            .sites
            .iter()
            .map(|(p, _)| *p)
            .filter(|&p| {
                u32::from(p.x.abs_diff(from.x).max(p.y.abs_diff(from.y))) <= range
                    && self.has_live_site(zone, p)
            })
            .collect()
    }

    /// Moves remaining for an unfinished construction seen from `stand`.
    /// Err distinguishes dark, skill, and blocked states for blueprint chores.
    pub(in crate::world) fn site_work_left(
        &self,
        p: Point,
        stand: Point,
        skills: &BTreeMap<String, u8>,
        resident: bool,
    ) -> Result<u32, &'static str> {
        let site = self.saved_site(self.active_zone(), p).ok_or("blocked")?;
        let plan = self.site_plan(site).ok_or("blocked")?;
        if self.traps_enabled() && self.active_trap(p).is_none() {
            return Err("blocked");
        }
        if !self.site_free(p) || self.harmful_field(p) {
            return Err("blocked");
        }
        if !resident && self.standing_at(stand).check_site_light(site).is_err() {
            return Err("dark");
        }
        if !plan
            .skills
            .iter()
            .all(|(skill, &level)| skills.get(skill).copied().unwrap_or(0) >= level)
        {
            return Err("skill");
        }
        let left = self.site_left(p, site, plan);
        let rate = if resident {
            100_u64
        } else {
            u64::from(self.construction_rate())
        };
        Ok(match left.div_ceil(rate) as u32 {
            0 => MOVES_PER_TURN,
            n => n,
        })
    }

    /// Complete an unfinished construction whose time a chore has already
    /// paid. Returns `Ok(false)` if the site is no longer clear or free.
    pub(in crate::world) fn finish_site_now(&mut self, p: Point) -> Result<bool> {
        let Some(site) = self.saved_site(self.active_zone(), p) else {
            return Ok(false);
        };
        let Some(plan) = self.site_plan(site) else {
            return Ok(false);
        };
        if !self.work_site_clear(p) || !self.site_free(p) {
            return Ok(false);
        }
        let mut next = self.clone();
        let cell = next.map.at(p).context("outside the map")?;
        let cell = next.built_cell(plan, cell)?;
        next.clear_site_marker(p);
        next.record_site(p, Work::Gone);
        next.finish_build(p, plan, cell)?;
        if next.current_build().is_some_and(|job| job.target == p) {
            next.cancel_build();
        }
        *self = next;
        Ok(true)
    }

    /// Whether the construction at `p` was finished or taken down.
    pub fn build_site_gone(&self, p: Point) -> bool {
        let imported = self.map.native.as_ref();
        imported.is_some_and(|floor| find(&floor.sites, p).is_some())
            && !self.has_live_site(self.active_zone(), p)
    }

    fn site_plan(&self, site: &SavedSite) -> Option<&'a Construction> {
        self.map.catalog().construction(site.plan.as_deref()?)
    }

    /// Hundredths of a move that are left of a site with a known plan.
    fn site_left(&self, p: Point, site: &SavedSite, plan: &Construction) -> u64 {
        match self.site_work(self.active_zone(), p) {
            Some(Work::Left(left)) => left,
            _ => u64::from(site.moves_left(plan.duration_moves.max(1))) * SCALE,
        }
    }

    pub fn build_site(&self, p: Point) -> Option<BuildSite<'_>> {
        let site = self.saved_site(self.active_zone(), p)?;
        let plan = self.site_plan(site);
        let left = plan.map(|plan| self.site_left(p, site, plan));
        let percent = match (self.site_work(self.active_zone(), p), plan, left) {
            (Some(Work::Left(left)), Some(plan), _) => {
                let total = plan.duration_moves.max(1);
                counter(left.div_ceil(SCALE) as u32, total) / 100_000
            }
            _ => site.counter / 100_000,
        };
        let mut parts = BTreeMap::new();
        for part in &site.parts {
            let def = self.map.catalog().item_definition(&part.id);
            let n = match def.filter(|d| d.count_by_charges) {
                Some(d) => part.charges.unwrap_or(u32::from(d.default_charges)),
                None => part.count,
            };
            *parts.entry(part.id.as_str()).or_insert(0) += n;
        }
        Some(BuildSite {
            plan: site.plan.as_deref(),
            percent,
            left: left.map(|left| left.div_ceil(u64::from(self.construction_rate())) as u32),
            parts,
        })
    }

    /// Whether the survivor can lay hands on a site. As in BN, that needs a
    /// trap on the square, whichever. Without trap rules there is none to ask.
    fn reach_site(&self, p: Point) -> Result<&SavedSite> {
        let site = self
            .saved_site(self.active_zone(), p)
            .context("no unfinished construction")?;
        ensure!(
            !self.traps_enabled() || self.active_trap(p).is_some(),
            "unreachable unfinished construction"
        );
        self.work_square(p)?;
        ensure!(!self.is_riding(), "dismount first");
        self.check_site_light(site)?;
        Ok(site)
    }

    /// BN `iexamine::trap` asks for light before it offers to go on or to
    /// cancel. An unknown plan is not `dark_craftable` there.
    fn check_site_light(&self, site: &SavedSite) -> Result<()> {
        if !self.in_wave(super::gates::ITEMS_DECONSTRUCTION_CONDITIONS) {
            return Ok(());
        }
        let data = self.map.catalog();
        let id = site.plan.as_deref();
        let dark = self.site_plan(site).is_some_and(|p| p.rules.dark_craftable)
            || id
                .and_then(|id| data.takedown(id))
                .is_some_and(|p| p.dark_craftable);
        ensure!(
            dark || self.can_see_fine_details(),
            "too dark for construction"
        );
        Ok(())
    }

    /// Items stop the work only before the rules that move them away at the
    /// end, as BN `complete_construction` does. A crop always stops it.
    fn site_free(&self, p: Point) -> bool {
        let moves_items = self.in_wave(super::gates::ITEMS_DECONSTRUCTION_CONDITIONS);
        (moves_items || self.items_at(p).is_empty()) && self.crop_at(p).is_none()
    }

    /// Whether work can go on now. The error is the reason for the panel. Too
    /// little skill is no error: BN lets such a worker work for one turn.
    pub fn check_build_site(&self, p: Point) -> Result<()> {
        let site = self.reach_site(p)?;
        ensure!(
            self.site_plan(site).is_some(),
            "unsupported unfinished construction"
        );
        ensure!(self.site_free(p), "site occupied");
        Ok(())
    }

    pub fn site_skills(&self, p: Point, skills: &BTreeMap<String, u8>) -> bool {
        let site = self.saved_site(self.active_zone(), p);
        site.and_then(|site| self.site_plan(site))
            .map_or(true, |plan| {
                plan.skills
                    .iter()
                    .all(|(skill, &level)| skills.get(skill).copied().unwrap_or(0) >= level)
            })
    }

    /// Work on a site for up to `budget` moves. BN checks neither the start
    /// tile nor tools and materials again, only the skills after each turn.
    pub fn resume_site(
        &mut self,
        p: Point,
        skills: &BTreeMap<String, u8>,
        budget: u32,
    ) -> Result<SiteReport> {
        ensure!(budget > 0, "expected an enabled, nonempty work interval");
        let mut next = self.clone();
        let report = next.continue_site(p, skills, budget)?;
        *self = next;
        Ok(report)
    }

    fn continue_site(
        &mut self,
        p: Point,
        skills: &BTreeMap<String, u8>,
        budget: u32,
    ) -> Result<SiteReport> {
        self.check_build_site(p)?;
        let skilled = self.site_skills(p, skills);
        let site = self.saved_site(self.active_zone(), p).expect("checked");
        let plan = self.site_plan(site).expect("checked");
        let imported = u64::from(site.moves_left(plan.duration_moves.max(1))) * SCALE;
        let mut left = self.site_left(p, site, plan);
        self.reset_aim();
        self.running = false;
        let start = self.elapsed_moves;
        self.noise(p, 72, start);
        let rate = u64::from(self.construction_rate());
        // Even a finished rest costs the worker one turn in BN.
        let time = match left.div_ceil(rate) as u32 {
            0 => MOVES_PER_TURN,
            n => n,
        };
        let budget = if skilled {
            budget
        } else {
            budget.min(MOVES_PER_TURN)
        };
        self.advance_activity(time.min(budget))?;
        let moves = (self.elapsed_moves - start) as u32;
        left = left.saturating_sub(u64::from(moves) * rate);
        let completed = self.hp > 0 && left == 0 && self.work_site_clear(p) && self.site_free(p);
        let mut leftovers = 0;
        if completed {
            let cell = self.map.at(p).context("outside the map")?;
            let cell = self.built_cell(plan, cell)?;
            self.clear_site_marker(p);
            self.record_site(p, Work::Gone);
            leftovers = self.finish_build(p, plan, cell)?;
        } else {
            // Something in the way keeps one move of work.
            if left == 0 {
                left = SCALE;
            }
            if left < imported {
                self.record_site(p, Work::Left(left));
            }
        }
        Ok(SiteReport {
            moves,
            completed,
            unskilled: !skilled && !completed,
            leftovers,
        })
    }

    fn record_site(&mut self, p: Point, work: Work) {
        let i = index(&self.map, p);
        let zone = self.zones.active.as_deref().unwrap_or("valley");
        let floors = &mut self.settlement.as_mut().expect("settlement").zones;
        let floor = floors.get_mut(zone).expect("loaded floor");
        floor.works.insert(i, work);
    }

    /// Take a site down. Every material goes to the survivor's square, or as
    /// near to it as BN puts a dropped item, and the progress is lost.
    pub fn cancel_site(&mut self, p: Point) -> Result<Reclaimed> {
        let mut next = self.clone();
        let reclaimed = next.take_down_site(p)?;
        *self = next;
        Ok(reclaimed)
    }

    fn take_down_site(&mut self, p: Point) -> Result<Reclaimed> {
        let parts = self.reach_site(p)?.parts.clone();
        self.clear_action_feedback();
        self.reset_aim();
        self.running = false;
        // The marker goes without a roll. Any other trap, such as the pit
        // under the site, gets a real attempt, and BN goes on whatever
        // comes of it. Only an attempt with rolls takes time.
        let mut timed = false;
        if self.has_site_marker(p) {
            self.clear_site_marker(p);
        } else if let Some(trap) = self.active_trap(p) {
            let easy = trap.difficulty == 0 && trap.avoidance == 0;
            // BN cannot remove the trap of a terrain, so an easy one (the
            // downspout funnel) stays as it is. A telepad without its rules
            // is inert here.
            let terrain = self.map.at(p).is_some_and(|c| c.terrain.trap.is_some());
            let inert = trap.action == "telepad" && !self.trap_effects_enabled();
            if !(easy && terrain || inert) {
                self.attempt_disarm(p, trap)?;
                timed = !easy;
            }
        }
        let mut reclaimed = Reclaimed::default();
        for part in &parts {
            self.return_part(part, &mut reclaimed)?;
        }
        self.record_site(p, Work::Gone);
        self.end_imported_conjurations();
        self.tend_fuses();
        if timed {
            let cost = self.elapsed_cost(MOVES_PER_TURN);
            self.advance_clock(crate::world::Outcome::Waited, 0, cost, self.load());
        }
        Ok(reclaimed)
    }

    fn return_part(&mut self, part: &StartingItem, out: &mut Reclaimed) -> Result<()> {
        let data = self.map.catalog();
        let kind = data.item_kind(&part.id).context("unknown material")?;
        let def = data
            .definition_for_item(kind)
            .context("unknown material definition")?;
        // place_bn_stack dates a fresh food from now. It was fresh at the
        // import, which is time zero.
        let born_at = part
            .rot_seconds
            .map_or(0, |s| -i128::from(s) * i128::from(MOVES_PER_TURN));
        let loose = def.liquid
            && def.count_by_charges
            && part.container.is_none()
            && part.contents.is_empty();
        if loose {
            let charges = part.charges.unwrap_or(u32::from(def.default_charges));
            let amount = u16::try_from(charges).context("too much liquid")?;
            match self.drop_loose_liquid(self.player, kind, amount, Some(born_at))? {
                LiquidDrop::Placed => out.placed += 1,
                LiquidDrop::Spilled => out.spilled += 1,
                LiquidDrop::Refused => out.lost += 1,
            }
            return Ok(());
        }
        let drops = self.place_overflowing(self.player, std::slice::from_ref(part), false)?;
        for drop in drops {
            match drop {
                ItemDrop::Placed { ids, .. } => {
                    out.placed += 1;
                    if part.rot_seconds.is_none() && part.contents.is_empty() {
                        self.date_items(&ids, born_at);
                    }
                }
                ItemDrop::Merged { .. } => out.placed += 1,
                ItemDrop::Destroyed | ItemDrop::Refused => out.lost += 1,
            }
        }
        Ok(())
    }

    /// Check the saved rows of one floor against its imported sites, and the
    /// work of all floors together against the time that has passed.
    pub(super) fn check_site_works(&self, zone: &str, map: &crate::Map<'a>) -> Result<()> {
        let Some(settlement) = &self.settlement else {
            return Ok(());
        };
        let mut spent = 0u64;
        for (id, floor) in &settlement.zones {
            if id == zone {
                spent = spent.saturating_add(self.floor_site_work(map, &floor.works)?);
            } else if let Some(other) = self.zone_map(id) {
                spent = spent.saturating_add(self.floor_site_work(other, &floor.works)?);
            }
        }
        let most = self
            .elapsed_moves
            .saturating_mul(u64::from(self.maximum_construction_rate()));
        ensure!(spent <= most, "invalid construction progress");
        Ok(())
    }

    /// Hundredths of a move that the rows of one floor claim as done.
    fn floor_site_work(&self, map: &crate::Map<'a>, works: &BTreeMap<u32, Work>) -> Result<u64> {
        ensure!(
            works.is_empty() || self.in_wave(super::gates::B_PARTIAL_CONSTRUCTION),
            "unfinished construction before its rules"
        );
        let sites = map.native.as_ref().map(|floor| floor.sites.as_slice());
        let mut spent = 0u64;
        for (&i, &work) in works {
            let site = sites
                .into_iter()
                .flatten()
                .find(|(p, _)| index(map, *p) == i)
                .map(|(_, site)| site)
                .context("unknown construction site")?;
            let Work::Left(left) = work else {
                continue;
            };
            let plan = site
                .plan
                .as_deref()
                .and_then(|id| map.catalog().construction(id))
                .context("work on an unknown plan")?;
            let imported = u64::from(site.moves_left(plan.duration_moves.max(1))) * SCALE;
            ensure!(
                left >= 1 && left < imported,
                "invalid construction progress"
            );
            spent = spent.saturating_add(imported - left);
        }
        Ok(spent)
    }

    /// A finished or removed site must not still carry its marker. `marked`
    /// says whether the restored trap of a square is the marker: the survivor
    /// can have put another trap there since.
    pub(in crate::world) fn check_site_markers(
        &self,
        marked: impl Fn(&str, u32) -> bool,
    ) -> Result<()> {
        let Some(settlement) = &self.settlement else {
            return Ok(());
        };
        for (zone, floor) in &settlement.zones {
            for (&i, &work) in &floor.works {
                ensure!(
                    work != Work::Gone || !marked(zone, i),
                    "unfinished construction marker returned"
                );
            }
        }
        Ok(())
    }
}
