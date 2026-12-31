//! Adjacent building jobs and furniture pushes share the ordinary site
//! validation. Pausing does not reserve an item or create a product.

use super::construction::Stage;
use super::{
    ensure, range, BTreeMap, BuildReport, Consumption, Context, Deserialize, Point, RecipeCatalog,
    Result, Serialize, World,
};
use crate::{world::gates, Cell, Direction};

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BuildActivity {
    pub blueprint: String,
    pub origin: Point,
    pub target: Point,
    pub zone: String,
    pub worked: u32,
    pub total: u32,
    /// Work completed in addition to paid time, in hundredths of a move.
    #[serde(default, skip_serializing_if = "no_bonus")]
    pub(super) bonus: u64,
    pub(super) started: u64,
}
fn no_bonus(n: &u64) -> bool {
    *n == 0
}
impl BuildActivity {
    pub(super) fn new(
        blueprint: String,
        origin: Point,
        target: Point,
        zone: String,
        total: u32,
        started: u64,
    ) -> Self {
        Self {
            blueprint,
            origin,
            target,
            zone,
            worked: 0,
            total,
            bonus: 0,
            started,
        }
    }
    pub fn remaining(&self) -> u32 {
        self.remaining_at(100)
    }
    fn remaining_at(&self, rate: u32) -> u32 {
        let left = u64::from(self.total.saturating_sub(self.worked)) * 100;
        left.saturating_sub(self.bonus).div_ceil(u64::from(rate)) as u32
    }

    pub(in crate::world) fn validate(&self, w: &World<'_>) -> Result<()> {
        let map = w.zone_map(&self.zone).context("unknown work zone")?;
        let total = w
            .build_order_plan(&self.blueprint)
            .map(|plan| w.build_total(plan.duration_moves))
            .or_else(|| w.takedown_plan(&self.blueprint).map(|p| p.duration_moves))
            .context("unknown building project")?;
        ensure!(
            !w.has_live_site(&self.zone, self.target),
            "building on an unfinished construction"
        );
        ensure!(
            w.settlement_enabled()
                && range(self.origin, self.target) == 1
                && map.at(self.origin).is_some()
                && map.at(self.target).is_some()
                && self.total == total
                && self.worked > 0
                && self.remaining() > 0
                && self.bonus
                    <= u64::from(self.worked) * u64::from(w.maximum_construction_rate() - 100)
                && self
                    .started
                    .checked_add(u64::from(self.worked))
                    .is_some_and(|t| t <= w.elapsed_moves()),
            "invalid building progress"
        );
        Ok(())
    }
}

impl World<'_> {
    pub(super) fn maximum_construction_rate(&self) -> u32 {
        #[cfg(feature = "lua")]
        if self.lua_rpg().is_some_and(|r| r.traits.is_some()) {
            if let Some(mult) = self
                .map
                .catalog()
                .mutation("RPG_TRAIT_MASTER_CRAFTSMAN")
                .and_then(|m| m.selection.construction_speed_modifier)
            {
                return ((mult * 100.).round() as u32).max(100);
            }
        }
        100
    }
    pub(super) fn construction_rate(&self) -> u32 {
        #[allow(unused_mut)]
        let mut base = 100_u32;
        #[cfg(feature = "lua")]
        if self
            .lua_rpg()
            .is_some_and(|r| r.has_rpg_trait("RPG_TRAIT_MASTER_CRAFTSMAN"))
        {
            base = self.maximum_construction_rate();
        }
        if self.in_wave(gates::ITEMS_WORK_HELPERS) {
            let helpers = self.work_helpers(u32::MAX).len();
            let mult = crate::world::work::helpers::construction_assistant_multiplier(helpers);
            ((base as f32 / mult).round() as u32).max(base)
        } else {
            base
        }
    }
    pub fn construction_time(&self, moves: u32) -> u32 {
        self.worked_moves(self.build_total(moves))
    }
    /// `(assistants, traits, game_option)` speed multipliers for construction display.
    pub fn construction_speed_factors(&self) -> (f32, f32, f32) {
        let assistants = if self.in_wave(gates::ITEMS_WORK_HELPERS) {
            let helpers = self.work_helpers(u32::MAX).len();
            1.0 / crate::world::work::helpers::construction_assistant_multiplier(helpers)
        } else {
            1.0
        };
        #[allow(unused_mut)]
        let mut traits = 1.0_f32;
        #[cfg(feature = "lua")]
        if self
            .lua_rpg()
            .is_some_and(|r| r.has_rpg_trait("RPG_TRAIT_MASTER_CRAFTSMAN"))
        {
            traits = self.maximum_construction_rate() as f32 / 100.0;
        }
        let scaling = self.world_options().construction;
        let game_option = if scaling == 0 {
            9999.0
        } else {
            100.0 / f32::from(scaling)
        };
        (assistants, traits, game_option)
    }
    /// The moves of a whole project after CONSTRUCTION_SCALING.
    pub(in crate::world) fn build_total(&self, moves: u32) -> u32 {
        self.world_options().construction_moves(moves)
    }
    fn worked_moves(&self, total: u32) -> u32 {
        (u64::from(total) * 100).div_ceil(u64::from(self.construction_rate())) as u32
    }
    pub fn construction_remaining(&self, job: &BuildActivity) -> u32 {
        job.remaining_at(self.construction_rate())
    }
    pub fn current_build(&self) -> Option<&BuildActivity> {
        self.mobility.as_ref()?.job.as_ref()
    }

    pub fn cancel_build(&mut self) -> Option<BuildActivity> {
        self.mobility.as_mut()?.job.take()
    }

    pub(super) fn building_time(&self, p: Point, id: &str, total: u32) -> Result<u32> {
        let Some(job) = self.current_build() else {
            return Ok(self.worked_moves(total));
        };
        ensure!(
            job.zone == self.active_zone()
                && job.origin == self.player
                && job.target == p
                && job.blueprint == id
                && job.total == total,
            "return to the same building site or cancel"
        );
        Ok(self.construction_remaining(job))
    }

    pub fn construct_for(
        &mut self,
        p: Point,
        id: &str,
        skills: &BTreeMap<String, u8>,
        recipes: &RecipeCatalog,
        budget: u32,
    ) -> Result<BuildReport> {
        ensure!(
            budget > 0 && self.mobility_enabled(),
            "expected an enabled, nonempty work interval"
        );
        let mut next = self.clone();
        let report = match next.takedown_plan(id) {
            Some(plan) => next.continue_takedown(p, plan, skills, recipes, budget)?,
            None => next.continue_build(p, id, skills, recipes, budget)?,
        };
        *self = next;
        Ok(report)
    }

    fn continue_build(
        &mut self,
        p: Point,
        id: &str,
        skills: &BTreeMap<String, u8>,
        recipes: &RecipeCatalog,
        budget: u32,
    ) -> Result<BuildReport> {
        let stage = self.build_stage(p, id);
        let (plan, _) = self.blueprint(p, id, skills, stage)?;
        let needs = recipes.resolve(&plan.requirements)?;
        self.check_requirements(recipes, &needs, 1)?;
        self.check_build_light(plan, stage)?;
        let duration = self.build_total(plan.duration_moves);
        let remaining = self.building_time(p, id, duration)?;
        let mut job = self.cancel_build().unwrap_or_else(|| BuildActivity {
            blueprint: id.into(),
            origin: self.player,
            target: p,
            zone: self.active_zone().into(),
            worked: 0,
            bonus: 0,
            total: duration,
            started: self.elapsed_moves,
        });
        self.reset_aim();
        self.running = false;
        let start = self.elapsed_moves;
        self.noise(p, 72, start);
        let rate = self.construction_rate();
        self.advance_tending_activity(remaining.min(budget))?;
        let moves = (self.elapsed_moves - start) as u32;
        job.worked += moves;
        job.bonus += u64::from(rate - 100) * u64::from(moves);
        if self.hp == 0 || job.remaining() > 0 || !self.work_site_clear(p) {
            if self.hp > 0 {
                #[cfg(feature = "lua")]
                if job.remaining() == 0 && !self.work_site_clear(p) {
                    self.lua_on_construction_fail(p, id);
                }
                // A creature that reaches the plot on the last turn blocks the
                // final placement. Keep the last movement point uncommitted.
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
        let (_, cell) = self.blueprint(p, id, skills, Stage::Finish)?;
        let consumed = self.consume_requirements(recipes, &needs, 1)?;
        let leftovers = self.finish_build(p, plan, cell)?;
        #[cfg(feature = "lua")]
        self.lua_on_construction_complete(p, id);
        Ok(BuildReport {
            moves,
            consumed,
            completed: true,
            leftovers,
            takedown: None,
        })
    }

    /// A copy of the world in which the survivor stands on `stand`, to ask
    /// what a blueprint chore could build from there.
    pub(in crate::world) fn standing_at(&self, stand: Point) -> Self {
        let mut probe = self.clone();
        probe.player = stand;
        probe
    }

    /// Check whether `id` can start on `p` when standing at `stand`, without
    /// cloning `World` for light checks.
    pub(in crate::world) fn blueprint_start_fit(
        &self,
        stand: Point,
        p: Point,
        id: &str,
        skills: &BTreeMap<String, u8>,
    ) -> Result<&crate::Construction> {
        let (plan, _) = self.blueprint_from(stand, p, id, skills, Stage::Start)?;
        Ok(plan)
    }

    pub(in crate::world) fn build_start_light(&self, plan: &crate::Construction) -> bool {
        self.check_build_light(plan, Stage::Start).is_ok()
    }

    /// The end of a construction whose time a chore has already paid. An
    /// error changes nothing.
    pub(in crate::world) fn construct_now(
        &mut self,
        p: Point,
        id: &str,
        skills: &BTreeMap<String, u8>,
    ) -> Result<()> {
        let mut next = self.clone();
        let (plan, cell) = next.blueprint(p, id, skills, Stage::Finish)?;
        let recipes = next.map.catalog().recipe_catalog().ok();
        let recipes = recipes.context("missing recipes")?;
        let needs = recipes.resolve(&plan.requirements)?;
        next.consume_requirements(recipes, &needs, 1)?;
        next.finish_build(p, plan, cell)?;
        // A job that was paused on this square has nothing left to do.
        if next.current_build().is_some_and(|job| job.target == p) {
            next.cancel_build();
        }
        #[cfg(feature = "lua")]
        next.lua_on_construction_complete(p, id);
        *self = next;
        Ok(())
    }

    /// The same as [`Self::construct_now`] for a resident standing at `stand`,
    /// spending only `ids` so the survivor's pack is never touched.
    pub(in crate::world) fn construct_by_resident(
        &mut self,
        p: Point,
        stand: Point,
        id: &str,
        skills: &BTreeMap<String, u8>,
        npc: u32,
        ids: &[u64],
    ) -> Result<()> {
        let mut next = self.clone();
        let probe = next.standing_at(stand);
        let (plan, cell) = probe.blueprint(p, id, skills, Stage::Finish)?;
        let recipes = next.map.catalog().recipe_catalog().ok();
        let recipes = recipes.context("missing recipes")?;
        let needs = recipes.resolve(&plan.requirements)?;
        next.consume_from_ids(recipes, &needs, npc, ids)?;
        next.finish_build(p, plan, cell)?;
        if next.current_build().is_some_and(|job| job.target == p) {
            next.cancel_build();
        }
        #[cfg(feature = "lua")]
        next.lua_on_construction_complete(p, id);
        *self = next;
        Ok(())
    }

    /// Direction points from the survivor to the furniture in both commands.
    pub fn push_furniture(&mut self, d: Direction) -> Result<()> {
        self.shift_furniture(d, false)
    }
    pub fn pull_furniture(&mut self, d: Direction) -> Result<()> {
        self.shift_furniture(d, true)
    }

    fn shift_furniture(&mut self, d: Direction, pull: bool) -> Result<()> {
        ensure!(!self.mutation_powered("SHELL2"), "leave the shell first");
        ensure!(!self.is_riding(), "dismount first");
        ensure!(self.webbed() == 0, "escape the web first");
        ensure!(!self.grabbed(), "break the grab first");
        ensure!(
            self.mobility_enabled()
                && self.boarded_vehicle().is_none()
                && self.posture() == crate::Posture::Standing
                && !self.swimming(),
            "stand on firm ground"
        );
        let from = self.player.neighbor(d).context("no adjacent furniture")?;
        let (to, landing) = if pull {
            let away = Direction::ALL
                .into_iter()
                .find(|&x| {
                    self.player
                        .neighbor(x)
                        .is_some_and(|p| p.neighbor(d) == Some(self.player))
                })
                .context("no room to pull")?;
            (
                self.player,
                self.player.neighbor(away).expect("valid landing"),
            )
        } else {
            (from.neighbor(d).context("no room to push")?, from)
        };
        let mut a = self.work_square(from)?;
        let mut b = self.map.at(to).context("outside the map")?;
        let f = a.furniture.context("no furniture")?;
        ensure!(
            self.movable(f, from, to, b)
                && self.work_site_clear(to)
                && self.work_site_clear(landing),
            "blocked furniture"
        );
        b.furniture = a.furniture.take();
        let dest = if pull {
            self.map.at(landing).context("no room to step back")?
        } else {
            a
        };
        ensure!(
            dest.move_cost().is_some()
                && !dest.terrain.flags.contains("DEEP_WATER")
                && !b.terrain.flags.contains("DEEP_WATER"),
            "unsafe footing"
        );
        let diagonal = landing.x != self.player.x && landing.y != self.player.y;
        let mut trial = self.clone();
        trial.set_site_tile(from, a);
        let step = trial
            .map
            .step_cost(self.player, landing, self.distance)
            .context("cannot move there")?;
        // Place a pulled obstacle after leaving the old square. The first
        // observation of the new layout must come from the landing square.
        trial.leave_scent();
        trial.player = landing;
        if !pull {
            trial.carry_fire(from, to, false);
        }
        trial.carry_cooker(from, to);
        trial.edit_site(to, b);
        trial.noise(to, 65, self.elapsed_moves);
        trial.move_with_effort(landing, 200 + self.movement_cost(step, diagonal, false));
        *self = trial;
        Ok(())
    }

    pub(super) fn movable(
        &self,
        f: &crate::Definition,
        from: Point,
        to: Point,
        b: Cell<'_>,
    ) -> bool {
        range(from, to) == 1
            && b.furniture.is_none()
            && self.map.standing_cost(to).is_some()
            && self.items_at(from).is_empty()
            && self.items_at(to).is_empty()
            && f.site.device.is_none()
            && !f.flags.contains("SEALED")
            && f.site
                .required_strength
                .is_some_and(|n| n <= self.strength())
    }
}
