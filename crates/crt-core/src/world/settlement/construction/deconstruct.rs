//! Taking furniture and terrain apart, BN `check_deconstruct` and
//! `done_deconstruct`. A job asks its conditions at the start, part of them on
//! a resume, and at completion acts on whatever stands on the square then.

use std::collections::BTreeMap;

use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};

use super::super::{
    index, overhead::Overhead, smash::Hurt, smash::Spot, BuildActivity, BuildReport, World,
};
use crate::{
    character::StartingItem,
    crafting::{Consumption, RecipeCatalog},
    overmap::{LevelCoord, Vertical},
    random::Random,
    world::{gates, items::ItemDrop, senses::square},
    Cell, Deconstruct, Definition, Point, Special, Takedown,
};

/// BN `OVERMAP_DEPTH`.
const DEPTH: i8 = 10;
/// BN `FINE_VISION_THRESHOLD`.
const FINE_VISION: f32 = 4.;
/// BN `ACT_BUILD` is heard at every step of work.
const NOISE: u8 = 72;

/// Why a tile cannot be taken apart now.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TakedownBlock {
    NotPossible,
    /// Another construction of the same group replaces this one, as in BN.
    Quicker,
    UpperFloorUnseen,
    /// Somebody or something above cannot fall with the floor.
    Held,
    TooDark,
}

impl std::fmt::Display for TakedownBlock {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::NotPossible => "you cannot take this apart",
            Self::Quicker => "there is a simpler way to take this apart",
            Self::UpperFloorUnseen => "visit the floor above first",
            Self::Held => "something there cannot fall to the floor below",
            Self::TooDark => "it is too dark to work",
        })
    }
}

impl std::error::Error for TakedownBlock {}

/// Why a finished job left the tile as it was.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TakedownFailure {
    NoBlock,
    FurnitureAbove,
}

/// Items that came out of a tile and lie on a floor.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Piece {
    pub zone: String,
    pub at: Point,
    pub id: String,
    /// Pieces, or charges of a stack.
    pub amount: u32,
    /// It lies on a floor above the worker.
    pub above: bool,
}

/// What the completion of a take-apart job did.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Takedowned {
    /// The furniture or terrain that was there at completion.
    pub name: String,
    /// Nothing changed, but the job is over and paid.
    pub failed: Option<TakedownFailure>,
    pub pieces: Vec<Piece>,
    /// Items that found no room.
    pub lost: Vec<(String, u32)>,
}

/// One floor that a takedown changes, with its tile before and after.
pub type TakedownChange<'a> = (String, Cell<'a>, Cell<'a>);

struct Work {
    rolls: Random,
    done: Takedowned,
    /// Squares that lost their floor or received items, upper first.
    touched: Vec<(Spot, bool)>,
}

impl<'a> World<'a> {
    pub(in crate::world) fn takedowns_open(&self) -> bool {
        self.in_wave(gates::ITEMS_DECONSTRUCTION_TAKE_APART)
    }

    pub(in crate::world::settlement) fn takedown_plan(&self, id: &str) -> Option<&'a Takedown> {
        let data = self.map.catalog();
        data.takedown(id).filter(|_| self.takedowns_open())
    }

    /// The layer BN reads: the furniture, or the terrain under none.
    fn takedown_block(&self, cell: Cell<'_>) -> Option<&'a Deconstruct> {
        let data = self.map.catalog();
        match cell.furniture {
            Some(f) => data.furniture_takedown(&f.id),
            None => data.terrain_takedown(&cell.terrain.id),
        }
    }

    /// BN `can_construct` for one plan and the block of the tile.
    fn takedown_fits(&self, cell: Cell<'_>, plan: &Takedown) -> bool {
        let flags = &cell.furniture.unwrap_or(cell.terrain).flags;
        let furniture = cell.furniture.map(|f| f.id.as_str());
        self.takedown_block(cell).is_some()
            && plan
                .pre_terrain
                .as_deref()
                .map_or(true, |id| id == cell.terrain.id)
            && plan
                .pre_furniture
                .as_deref()
                .map_or(true, |id| Some(id) == furniture)
            && plan.pre_flags.iter().all(|flag| flags.contains(flag))
            && !plan.deny_flags.iter().any(|flag| flags.contains(flag))
    }

    fn takedown_skilled(&self, plan: &Takedown, skills: &BTreeMap<String, u8>) -> bool {
        plan.skills
            .iter()
            .all(|(skill, &level)| skills.get(skill).copied().unwrap_or(0) >= level)
    }

    /// The take-apart constructions of this game, none in older games.
    pub fn takedowns(&self) -> impl Iterator<Item = &'a Takedown> {
        let open = self.takedowns_open();
        self.map.catalog().takedowns().filter(move |_| open)
    }

    /// The last plan of the tile that can be started, as BN
    /// `place_construction` overwrites earlier ones.
    pub fn takedown_here(&self, p: Point) -> Option<&'a Takedown> {
        let cell = self.work_square(p).ok()?;
        self.takedowns()
            .filter(|plan| self.takedown_fits(cell, plan))
            .last()
    }

    /// The tests of a new job, without materials and light.
    fn takedown_start(
        &self,
        p: Point,
        plan: &Takedown,
        skills: &BTreeMap<String, u8>,
        recipes: &RecipeCatalog,
    ) -> Result<()> {
        let cell = self.work_square(p)?;
        ensure!(self.build_site(p).is_none(), "unfinished construction here");
        if !self.takedown_fits(cell, plan) {
            return Err(TakedownBlock::NotPossible.into());
        }
        let ready = |other: &Takedown| {
            self.takedown_skilled(other, skills)
                && recipes
                    .resolve(&other.requirements)
                    .is_ok_and(|needs| self.check_requirements(recipes, &needs, 1).is_ok())
        };
        let quicker = self.map.catalog().takedowns().any(|other| {
            other.group == plan.group
                && other.id > plan.id
                && self.takedown_fits(cell, other)
                && ready(other)
        });
        if quicker {
            return Err(TakedownBlock::Quicker.into());
        }
        ensure!(
            self.takedown_skilled(plan, skills),
            "insufficient construction skills"
        );
        if cell.furniture.is_none() {
            self.takedown_column(self.active_zone(), p)?;
        }
        self.takedown_held(p)
    }

    /// BN asks the group at the start and the plan itself on a resume.
    fn takedown_light(&self, plan: &Takedown, resumed: bool) -> Result<()> {
        let dark = plan.dark_craftable
            || !resumed
                && self
                    .map
                    .catalog()
                    .takedowns()
                    .any(|other| other.group == plan.group && other.dark_craftable);
        if !dark && self.fine_vision() > FINE_VISION {
            return Err(TakedownBlock::TooDark.into());
        }
        Ok(())
    }

    /// The floor above a square: `Err` if it exists but was never visited.
    fn takedown_above(&self, zone: &str) -> Result<Option<String>> {
        if let Some(upper) = self.floor_beside(zone, Vertical::Up) {
            return Ok(Some(upper));
        }
        let native = self.zone_map(zone).is_some_and(|m| m.native.is_some());
        let level = LevelCoord::from_zone_id(zone).and_then(|c| c.neighbor(Vertical::Up));
        if native || level.is_some() {
            return Err(TakedownBlock::UpperFloorUnseen.into());
        }
        Ok(None)
    }

    fn takedown_column(&self, zone: &str, p: Point) -> Result<()> {
        // A square that BN never saved cannot be taken apart or seen.
        let cell = self.zone_map(zone).and_then(|m| m.resident(p));
        let cell = cell.ok_or(TakedownBlock::UpperFloorUnseen)?;
        if self.takedown_block(cell).is_some_and(|b| b.above) {
            if let Some(upper) = self.takedown_above(zone)? {
                self.takedown_column(&upper, p)?;
            }
        }
        Ok(())
    }

    /// Every floor that changes, upper first. Empty if the tile has no block
    /// or furniture is above. Draws nothing.
    pub fn takedown_changes(&self, p: Point) -> Vec<TakedownChange<'a>> {
        let mut changes = Vec::new();
        let Some(cell) = self.map.at(p) else {
            return changes;
        };
        let zone = self.active_zone();
        if cell.furniture.is_some() {
            if let Some(block) = self.takedown_block(cell) {
                let new = Cell {
                    furniture: self.takedown_furniture(block),
                    ..cell
                };
                changes.push((zone.to_owned(), cell, new));
            }
        } else {
            self.takedown_walk(zone, p, &mut changes);
        }
        changes
    }

    fn takedown_walk(&self, zone: &str, p: Point, changes: &mut Vec<TakedownChange<'a>>) {
        let Some(cell) = self.zone_map(zone).and_then(|m| m.resident(p)) else {
            return;
        };
        let Some(block) = self.takedown_block(cell) else {
            return;
        };
        if block.above {
            if let Some(upper) = self.floor_beside(zone, Vertical::Up) {
                let over = self.zone_map(&upper).and_then(|m| m.resident(p));
                if over.is_some_and(|c| c.furniture.is_some()) {
                    return;
                }
                self.takedown_walk(&upper, p, changes);
            }
        }
        if let Some(terrain) = self.takedown_terrain(block, zone, p) {
            changes.push((zone.to_owned(), cell, Cell { terrain, ..cell }));
        }
    }

    /// Furniture above that will make the job fail.
    pub fn takedown_warning(&self, p: Point) -> Option<TakedownFailure> {
        let cell = self.map.at(p)?;
        let block = self.takedown_block(cell)?;
        let upper = (cell.furniture.is_none() && block.above)
            .then(|| self.floor_beside(self.active_zone(), Vertical::Up))??;
        let over = self.zone_map(&upper)?.resident(p)?;
        over.furniture.map(|_| TakedownFailure::FurnitureAbove)
    }

    fn takedown_furniture(&self, block: &Deconstruct) -> Option<&'a Definition> {
        let data = self.map.catalog();
        block.furniture.as_deref().and_then(|id| data.furniture(id))
    }

    fn takedown_terrain(
        &self,
        block: &Deconstruct,
        zone: &str,
        p: Point,
    ) -> Option<&'a Definition> {
        match block.terrain.as_deref()? {
            "t_null" => self.bared_floor(zone, p),
            id => self.map.catalog().terrain(id),
        }
    }

    /// BN `map::get_roof` with `allow_air`, for the floor below this one.
    fn bared_floor(&self, zone: &str, p: Point) -> Option<&'a Definition> {
        let z = self.level_of(zone);
        let below = self
            .floor_beside(zone, Vertical::Down)
            .and_then(|id| self.zone_map(&id)?.resident(p));
        let id = if z <= 1 - DEPTH {
            "t_rock_floor"
        } else {
            match below.and_then(|c| c.terrain.roof.as_deref()) {
                None => "t_open_air",
                Some("t_rock_floor") if z == 0 => "t_dirt",
                Some(id) => id,
            }
        };
        self.map.catalog().terrain(id)
    }

    /// Refuse if a square that loses its floor or closes holds something
    /// that stays.
    pub(in crate::world::settlement) fn takedown_held(&self, p: Point) -> Result<()> {
        for (zone, _, new) in self.takedown_changes(p) {
            let floorless = new.terrain.flags.contains("NO_FLOOR") && self.level_of(&zone) != 0;
            if !floorless && new.move_cost().is_some() {
                continue;
            }
            let landing = floorless
                .then(|| self.floor_beside(&zone, Vertical::Down))
                .flatten()
                .map(|below| self.footing_below(&Spot { zone: below, at: p }).0);
            let parked = self.zones.parked.get(&zone);
            let stuck = self.actors(&zone).iter().any(|m| {
                m.position == p
                    && !(parked.is_some()
                        && landing
                            .as_ref()
                            .is_some_and(|to| self.can_drop(m, &zone, to)))
            });
            let held = self.npc_in_zone(&zone, p).is_some()
                || self.vehicle_in_zone(&zone, p).is_some()
                || self.camps().any(|c| c.zone == zone && c.position == p)
                || landing.as_ref().is_some_and(|to| {
                    // Nothing can fall onto a square that BN never saved.
                    self.cell_at(to).is_none() || !self.bodies_can_fall(&zone, p)
                })
                || stuck
                || parked
                    .is_some_and(|z| z.player == p && self.takedown_refuge(&zone, p).is_none());
            // The active square is the work site, which the caller has checked.
            if held && (floorless || zone != self.active_zone()) {
                return Err(TakedownBlock::Held.into());
            }
        }
        Ok(())
    }

    /// The nearest square of a floor where its parked survivor can stand.
    fn takedown_refuge(&self, zone: &str, from: Point) -> Option<Point> {
        let map = self.zone_map(zone)?;
        square(map, from, map.width().max(map.height()))
            .filter(|&q| {
                q != from
                    && map.standing_cost(q).is_some()
                    && self.npc_in_zone(zone, q).is_none()
                    && self.vehicle_in_zone(zone, q).is_none()
                    && !self.actors(zone).iter().any(|m| m.position == q)
            })
            .min_by_key(|q| (q.x.abs_diff(from.x).max(q.y.abs_diff(from.y)), q.y, q.x))
    }

    pub(in crate::world::settlement) fn takedown_preview(
        &self,
        p: Point,
        plan: &Takedown,
        skills: &BTreeMap<String, u8>,
        recipes: &RecipeCatalog,
    ) -> Result<BuildReport> {
        let resumed = self.takedown_resumed(p, plan)?;
        if !resumed {
            self.takedown_start(p, plan, skills, recipes)?;
        } else {
            self.work_square(p)?;
            ensure!(
                self.takedown_skilled(plan, skills),
                "insufficient construction skills"
            );
        }
        let needs = recipes.resolve(&plan.requirements)?;
        let consumed = self.check_requirements(recipes, &needs, 1)?;
        self.takedown_light(plan, resumed)?;
        Ok(BuildReport {
            moves: self.building_time(p, &plan.id, plan.duration_moves)?,
            consumed,
            completed: false,
            leftovers: 0,
            takedown: None,
        })
    }

    fn takedown_resumed(&self, p: Point, plan: &Takedown) -> Result<bool> {
        if self.current_build().is_none() {
            return Ok(false);
        }
        self.building_time(p, &plan.id, plan.duration_moves)?;
        Ok(true)
    }

    /// Without interruptible work the materials go first, as for buildings.
    pub(in crate::world::settlement) fn take_apart_at_once(
        &mut self,
        p: Point,
        plan: &Takedown,
        skills: &BTreeMap<String, u8>,
        recipes: &RecipeCatalog,
    ) -> Result<BuildReport> {
        let mut next = self.clone();
        next.takedown_preview(p, plan, skills, recipes)?;
        let needs = recipes.resolve(&plan.requirements)?;
        let consumed = next.consume_requirements(recipes, &needs, 1)?;
        let start = next.elapsed_moves;
        next.noise(p, NOISE, start);
        next.work(next.construction_time(plan.duration_moves))?;
        let done = if next.hp > 0 && next.work_site_clear(p) && next.takedown_held(p).is_ok() {
            Some(next.take_apart(p, plan)?)
        } else {
            None
        };
        let moves = (next.elapsed_moves - start) as u32;
        *self = next;
        Ok(BuildReport {
            moves,
            consumed,
            completed: done.is_some(),
            leftovers: 0,
            takedown: done,
        })
    }

    /// One interval of interruptible work. The caller runs it on a copy.
    pub(in crate::world::settlement) fn continue_takedown(
        &mut self,
        p: Point,
        plan: &Takedown,
        skills: &BTreeMap<String, u8>,
        recipes: &RecipeCatalog,
        budget: u32,
    ) -> Result<BuildReport> {
        let remaining = self.takedown_preview(p, plan, skills, recipes)?.moves;
        let mut job = self.cancel_build().unwrap_or_else(|| {
            BuildActivity::new(
                plan.id.clone(),
                self.player,
                p,
                self.active_zone().to_owned(),
                plan.duration_moves,
                self.elapsed_moves,
            )
        });
        self.reset_aim();
        self.running = false;
        let start = self.elapsed_moves;
        self.noise(p, NOISE, start);
        let rate = self.construction_rate();
        self.advance_activity(remaining.min(budget))?;
        let moves = (self.elapsed_moves - start) as u32;
        job.worked += moves;
        job.bonus += u64::from(rate - 100) * u64::from(moves);
        let blocked = !self.work_site_clear(p) || self.takedown_held(p).is_err();
        if self.hp == 0 || job.remaining() > 0 || blocked {
            if self.hp > 0 {
                job.worked = job.worked.min(job.total - 1);
                job.bonus = job.bonus.min(u64::from(job.total - job.worked - 1) * 100);
                self.mobility.as_mut().expect("enabled").job = (job.worked > 0).then_some(job);
            }
            return Ok(BuildReport {
                moves,
                consumed: Consumption::default(),
                completed: false,
                leftovers: 0,
                takedown: None,
            });
        }
        let needs = recipes.resolve(&plan.requirements)?;
        let consumed = self.consume_requirements(recipes, &needs, 1)?;
        let done = self.take_apart(p, plan)?;
        Ok(BuildReport {
            moves,
            consumed,
            completed: true,
            leftovers: 0,
            takedown: Some(done),
        })
    }

    /// Whether takedown `id` could start on `p` from `self.player`, materials
    /// aside. `Ok(false)` means only light is lacking.
    pub(in crate::world) fn takedown_fit_at(
        &self,
        p: Point,
        id: &str,
        skills: &BTreeMap<String, u8>,
        check_light: bool,
    ) -> Result<bool> {
        let plan = self
            .takedown_plan(id)
            .context("unknown deconstruction plan")?;
        let recipes = self.map.catalog().recipe_catalog()?;
        self.takedown_start(p, plan, skills, recipes)?;
        Ok(!check_light || self.takedown_light(plan, false).is_ok())
    }

    /// Finish takedown `id` whose time a chore has already paid. When
    /// `resident` is `Some`, consumes strictly from those ids (plus cargo
    /// carried by that resident) and skips survivor practice.
    pub(in crate::world) fn take_apart_now(
        &mut self,
        p: Point,
        id: &str,
        stand: Point,
        skills: &BTreeMap<String, u8>,
        resident: Option<(u32, &[u64])>,
    ) -> Result<()> {
        let mut next = self.clone();
        let plan = next
            .takedown_plan(id)
            .context("unknown deconstruction plan")?;
        let recipes = next.map.catalog().recipe_catalog()?;
        let probe = next.standing_at(stand);
        probe.takedown_start(p, plan, skills, recipes)?;
        if resident.is_none() {
            probe.takedown_light(plan, true)?;
        }
        let needs = recipes.resolve(&plan.requirements)?;
        match resident {
            Some((npc, ids)) => {
                next.consume_from_ids(recipes, &needs, npc, ids)?;
            }
            None => {
                next.consume_requirements(recipes, &needs, 1)?;
            }
        }
        if !next.work_site_clear(p) || next.takedown_held(p).is_err() {
            anyhow::bail!("deconstruction blocked");
        }
        next.done_deconstruct(p, plan, resident.is_some())?;
        if next.current_build().is_some_and(|job| job.target == p) {
            next.cancel_build();
        }
        *self = next;
        Ok(())
    }

    /// BN `complete_construction` and `done_deconstruct`. The dice differ from
    /// BN only in their order: the upper square before the lower one, on each
    /// square the rows of the collection, then the neighbor, the falls last.
    pub(crate) fn take_apart(&mut self, p: Point, plan: &Takedown) -> Result<Takedowned> {
        match plan.special {
            Special::TakeApart => self.done_deconstruct(p, plan, false),
        }
    }

    fn done_deconstruct(
        &mut self,
        p: Point,
        plan: &Takedown,
        resident: bool,
    ) -> Result<Takedowned> {
        if !resident {
            for (skill, &level) in &plan.skills {
                let base = f64::from(10 + 15 * u32::from(level));
                let amount = base * (1. + f64::from(plan.duration_moves) / 60000.);
                let cap = (f64::from(level) * 1.25) as u8;
                self.practice(skill, amount as u32, cap);
            }
        }
        let mut work = Work {
            rolls: self.settlement.as_ref().context("no settlement")?.rolls,
            done: Takedowned::default(),
            touched: Vec::new(),
        };
        let cell = self.map.at(p).context("missing work site")?;
        let spot = Spot {
            zone: self.active_zone().to_owned(),
            at: p,
        };
        work.done.name = cell.furniture.unwrap_or(cell.terrain).id.clone();
        work.done.failed = match cell.furniture {
            None => self.strip(&spot, &mut work)?,
            Some(furniture) => match self.takedown_block(cell) {
                None => Some(TakedownFailure::NoBlock),
                Some(block) => {
                    if furniture.site.powered && !resident {
                        self.practice("electronics", 20, 4);
                    }
                    let new = Cell {
                        furniture: self.takedown_furniture(block),
                        ..cell
                    };
                    self.clear_away(&spot, new);
                    self.erase_sign(&spot);
                    self.shed(&spot, block, &mut work)?;
                    None
                }
            },
        };
        let hurts = self.settle_falls(&mut work);
        let here = self.level_of(self.active_zone());
        for piece in &mut work.done.pieces {
            piece.above = self.level_of(&piece.zone) > here;
        }
        self.settlement.as_mut().expect("settlement").rolls = work.rolls;
        self.deal(hurts);
        self.refresh_senses();
        Ok(work.done)
    }

    /// The terrain branch, which first runs for the square above.
    fn strip(&mut self, spot: &Spot, work: &mut Work) -> Result<Option<TakedownFailure>> {
        let cell = self.zone_map(&spot.zone).and_then(|m| m.resident(spot.at));
        let cell = cell.context("missing work site")?;
        let Some(block) = self.takedown_block(Cell {
            furniture: None,
            ..cell
        }) else {
            return Ok(Some(TakedownFailure::NoBlock));
        };
        if block.above {
            if let Some(zone) = self.takedown_above(&spot.zone)? {
                let upper = Spot { zone, at: spot.at };
                let over = self
                    .zone_map(&upper.zone)
                    .and_then(|m| m.resident(upper.at));
                if over.is_some_and(|c| c.furniture.is_some()) {
                    return Ok(Some(TakedownFailure::FurnitureAbove));
                }
                // BN ignores what happens up there.
                self.strip(&upper, work)?;
            }
        }
        let terrain = self
            .takedown_terrain(block, &spot.zone, spot.at)
            .context("unknown deconstruction result")?;
        self.clear_away(
            spot,
            Cell {
                terrain,
                furniture: None,
            },
        );
        if terrain.flags.contains("NO_FLOOR") {
            if let Some(below) = self.floor_beside(&spot.zone, Vertical::Down) {
                self.record_overhead(&below, spot.at, Overhead::Open);
            }
            work.touched.push((spot.clone(), true));
        }
        // Whoever used a stair is parked on it, and the new tile can be air
        // or a closed door.
        let parked = self.zones.parked.get(&spot.zone);
        let closed = Cell {
            terrain,
            furniture: None,
        };
        let shut = closed.move_cost().is_none()
            || terrain.flags.contains("NO_FLOOR") && self.level_of(&spot.zone) != 0;
        if shut && parked.is_some_and(|z| z.player == spot.at) {
            let to = self.takedown_refuge(&spot.zone, spot.at);
            let to = to.context("no place for the way back")?;
            let floor = self.zones.parked.get_mut(&spot.zone).expect("parked floor");
            std::sync::Arc::make_mut(floor).player = to;
        }
        self.shed(spot, block, work)?;
        Ok(None)
    }

    /// Roll the pieces and put them on the new tile, or all of them on one
    /// free neighbor.
    fn shed(&mut self, spot: &Spot, block: &Deconstruct, work: &mut Work) -> Result<()> {
        let data = self.map.catalog();
        let pieces = block.pieces(data, &mut work.rolls)?;
        if pieces.is_empty() {
            return Ok(());
        }
        let map = self.zone_map(&spot.zone).context("missing floor")?;
        let accepts = |q: Point| {
            map.resident(q).is_some_and(|c| {
                let put = |f: &str| {
                    c.terrain.flags.contains(f) || c.furniture.is_some_and(|d| d.flags.contains(f))
                };
                !put("NOITEM") && !put("SEALED") && c.terrain.id != "t_open_air"
            })
        };
        let target = if accepts(spot.at) {
            Some(spot.at)
        } else {
            let free: Vec<_> = square(map, spot.at, 1).filter(|&q| accepts(q)).collect();
            (!free.is_empty()).then(|| free[work.rolls.below(free.len() as u64) as usize])
        };
        let Some(target) = target else {
            work.done.lost.extend(
                pieces
                    .iter()
                    .map(|row| (row.id.clone(), self.piece_amount(row))),
            );
            return Ok(());
        };
        let drops = self.on_floor(&spot.zone, |world| {
            world.place_overflowing(target, &pieces, true)
        })?;
        // Every piece is one row and yields one drop.
        for (row, drop) in pieces.iter().zip(drops) {
            let amount = self.piece_amount(row);
            match drop {
                ItemDrop::Placed { at, .. } | ItemDrop::Merged { at, .. } => {
                    let landed = Spot {
                        zone: spot.zone.clone(),
                        at,
                    };
                    if !work.touched.iter().any(|(s, _)| *s == landed) {
                        work.touched.push((landed, false));
                    }
                    work.done.pieces.push(Piece {
                        zone: spot.zone.clone(),
                        at,
                        id: row.id.clone(),
                        amount,
                        above: false,
                    });
                }
                _ => work.done.lost.push((row.id.clone(), amount)),
            }
        }
        Ok(())
    }

    fn piece_amount(&self, row: &StartingItem) -> u32 {
        row.charges.unwrap_or_else(|| {
            let def = self.map.catalog().item_definition(&row.id);
            def.filter(|d| d.count_by_charges)
                .map_or(1, |d| u32::from(d.default_charges.max(1)))
        })
    }

    /// What lies or stands over a hole goes down to the first floor.
    fn settle_falls(&mut self, work: &mut Work) -> Vec<Hurt> {
        let mut hurts = Vec::new();
        for (spot, opened) in std::mem::take(&mut work.touched) {
            let hole = self
                .zone_map(&spot.zone)
                .and_then(|m| m.resident(spot.at))
                .is_some_and(|c| c.terrain.flags.contains("NO_FLOOR"));
            if !hole || self.level_of(&spot.zone) == 0 {
                continue;
            }
            let Some(below) = self.floor_beside(&spot.zone, Vertical::Down) else {
                continue;
            };
            let (landing, storeys) = self.footing_below(&Spot {
                zone: below,
                at: spot.at,
            });
            if opened && self.zones.parked.contains_key(&spot.zone) {
                let falling = self
                    .actors(&spot.zone)
                    .iter()
                    .position(|m| m.position == spot.at);
                if let Some(i) = falling {
                    let to = (&landing, storeys);
                    self.drop_monster(i, &spot, to, &mut work.rolls, &mut hurts);
                }
            }
            let from = (spot.zone.as_str(), spot.at);
            let to = (landing.zone.as_str(), landing.at);
            self.drop_ground(from, to);
            if self.bodies_can_fall(&spot.zone, spot.at) {
                self.drop_bodies(from, to);
            }
            for piece in &mut work.done.pieces {
                if piece.zone == spot.zone && piece.at == spot.at {
                    piece.zone.clone_from(&landing.zone);
                    piece.at = landing.at;
                }
            }
        }
        hurts
    }

    /// BN `delete_signage`, for every furniture that is taken apart.
    fn erase_sign(&mut self, spot: &Spot) {
        self.forget_sign(&spot.zone, spot.at);
        let (map, site) = self.floor_parts(&spot.zone).expect("visited floor");
        if map.erase_sign(spot.at) {
            site.erased.insert(index(map, spot.at));
        }
    }
}

#[cfg(test)]
mod tests;
