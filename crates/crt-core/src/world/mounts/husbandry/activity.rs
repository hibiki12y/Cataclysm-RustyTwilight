use super::{
    AnimalProduct, AnimalWork, AnimalWorkReport, Direction, MilkUse, MilkVessel, Work, World, DAY,
    MOVES_PER_TURN, SECOND, WOOL,
};
use crate::character::StartingItem;
use anyhow::{ensure, Context, Result};

impl World<'_> {
    fn husbandry_rate(&self, product: AnimalProduct) -> u32 {
        if product == AnimalProduct::Milk {
            return self.speed().max(1);
        }
        // ACT_SHEAR has one skill requirement at threshold zero. BN
        // recomputes its contribution at each calendar minute.
        let skill = f32::from(self.skill("survival"));
        let bonus = if skill == 0.0 {
            0.0
        } else {
            (0.02 * skill.powi(3) - 0.5 * skill.powi(2) + 6.0 * skill + 1.0).clamp(-75.0, 100.0)
        };
        let light = if self.light_at(self.player) > 1 || self.has_spell_effect("dark_sight") {
            1.0
        } else {
            0.05
        };
        ((self.speed() as f32 * (1.0 + bonus / 100.0) * light).round() as u32).max(1)
    }

    pub fn animal_work(&self) -> Option<AnimalWork> {
        let job = self
            .animal_work
            .filter(|_| self.native_companions_enabled())?;
        Some(AnimalWork {
            product: job.product,
            at: job.at,
            remaining_moves: job.remaining,
            total_moves: job.total,
            temporary_tie: job.temporary_tie,
            tool: job.tool,
            vessel: job.vessel,
            moves_per_turn: self.husbandry_rate(job.product),
        })
    }

    pub fn start_animal_work(
        &mut self,
        direction: Direction,
        product: AnimalProduct,
        vessel: Option<u64>,
    ) -> Result<()> {
        ensure!(
            self.animal_work.is_none() && self.pet_stash_activity().is_none(),
            "finish the current pet activity first"
        );
        let preview = self.livestock(direction).context("no livestock here")?;
        let i = self
            .adjacent_companion(direction)
            .context("no adjacent animal")?;
        let m = &self.zombies[i];
        let (moves, tool) = match product {
            AnimalProduct::Milk => {
                ensure!(
                    preview.charges > 0 && preview.milk.is_some(),
                    "no milk left"
                );
                ensure!(
                    vessel.map_or(true, |id| preview.vessels.iter().any(|v| v.id == id)),
                    "no room for milk"
                );
                (preview.milk_moves, None)
            }
            AnimalProduct::Wool => {
                ensure!(vessel.is_none(), "unexpected wool vessel");
                (
                    preview.shear_moves.context("cannot shear this animal")?,
                    preview.shears,
                )
            }
        };
        let temporary_tie = !m.permanently_tied();
        self.animal_work = Some(Work {
            imported: false,
            product,
            at: m.position,
            slot: m.spawn_index,
            total: moves,
            remaining: moves,
            temporary_tie,
            tool,
            vessel,
        });
        self.zombies[i].timers.work_tie = temporary_tie;
        self.clear_action_feedback();
        self.reset_aim();
        Ok(())
    }

    /// Native ACT_MILK chooses a destination at completion. Never infer a
    /// different physical bottle after a player has explicitly chosen one.
    pub fn animal_work_vessels(&self) -> Vec<MilkVessel> {
        self.animal_work
            .map_or_else(Vec::new, |job| self.job_vessels(job))
    }

    fn job_vessels(&self, job: Work) -> Vec<MilkVessel> {
        if job.product != AnimalProduct::Milk {
            return vec![];
        }
        job.partner(self)
            .ok()
            .and_then(|i| self.zombies[i].definition?.milk_source())
            .and_then(|(id, _)| self.map.catalog().item_kind(id))
            .map_or_else(Vec::new, |kind| self.milk_vessels(kind))
    }

    pub fn select_milk_vessel(&mut self, id: u64) -> Result<()> {
        ensure!(
            self.animal_work_vessels().iter().any(|v| v.id == id),
            "invalid milk vessel"
        );
        let job = self.animal_work.as_mut().expect("milking");
        ensure!(
            job.vessel.map_or(true, |old| old == id),
            "milk vessel already chosen"
        );
        job.vessel = Some(id);
        Ok(())
    }

    fn release_work_tie(&mut self, job: Work) {
        if job.temporary_tie {
            if let Some(m) = self.zombies.iter_mut().find(|m| m.spawn_index == job.slot) {
                m.timers.work_tie = false;
            }
        }
    }

    pub(in crate::world) fn interrupt_animal_work(&mut self) {
        if let Some(job) = self.animal_work.take() {
            self.release_work_tie(job);
        }
    }

    pub fn cancel_animal_work(&mut self) -> Result<()> {
        ensure!(self.animal_work.is_some(), "no active animal work");
        self.interrupt_animal_work();
        Ok(())
    }

    /// The budget counts turns, as with pet play. Both jobs are marked
    /// no_resume in BN, so an interruption ends the job without a payout.
    pub fn continue_animal_work(&mut self, turns: u32) -> Result<AnimalWorkReport> {
        ensure!(
            turns != 0 && self.animal_work().is_some(),
            "no animal work to advance"
        );
        let mut next = self.clone();
        let report = next.work_with_animal(turns, None)?;
        *self = next;
        Ok(report)
    }

    /// Finish a pending or just-started milking without a container.
    /// A stale choice cannot spend time or take a second serving.
    pub fn finish_milking(&mut self, destination: MilkUse) -> Result<AnimalWorkReport> {
        ensure!(
            self.native_companion_actions_enabled()
                && self
                    .animal_work
                    .is_some_and(|j| j.product == AnimalProduct::Milk && j.vessel.is_none()),
            "no unassigned milk"
        );
        let mut next = self.clone();
        let report = next.work_with_animal(u32::MAX, Some(destination))?;
        *self = next;
        Ok(report)
    }

    fn work_with_animal(
        &mut self,
        mut turns: u32,
        destination: Option<MilkUse>,
    ) -> Result<AnimalWorkReport> {
        let mut job = self.animal_work.take().context("missing animal activity")?;
        job.partner(self)?;
        let start = self.elapsed_moves;
        let calendar = self.companion_calendar();
        let mut interrupted = false;
        while job.remaining > 0 && turns > 0 {
            let rate = self.husbandry_rate(job.product);
            let phase = calendar.seconds(self.elapsed_moves) % 60;
            let slice = job
                .remaining
                .div_ceil(rate)
                .min(turns)
                .min(60 - phase as u32);
            let before = self.elapsed_moves;
            let ok =
                self.advance_guided_activity(slice * MOVES_PER_TURN, |w| job.partner(w).is_ok())?;
            let spent = ((self.elapsed_moves - before) / SECOND) as u32;
            job.remaining = job.remaining.saturating_sub(spent.saturating_mul(rate));
            if !ok {
                interrupted = true;
                break;
            }
            turns -= slice;
        }
        // Fire can consume the chosen vessel during the work. BN chooses it
        // only at the end, so the job goes on without one.
        if self.burns_fuel()
            && job
                .vessel
                .is_some_and(|id| self.job_vessels(job).iter().all(|v| v.id != id))
        {
            job.vessel = None;
        }
        let mut result = AnimalWorkReport {
            product: job.product,
            elapsed_moves: self.elapsed_moves - start,
            remaining_moves: job.remaining,
            finished: false,
            interrupted,
            produced: 0,
            tool_charges: 0,
            milk_use: None,
            vessel: job.vessel,
        };
        if interrupted {
            self.release_work_tie(job);
        } else if job.remaining > 0
            || job.product == AnimalProduct::Milk && job.vessel.is_none() && destination.is_none()
        {
            self.animal_work = Some(job);
        } else {
            let i = job.partner(self)?;
            let mut transfer = None;
            match job.product {
                AnimalProduct::Milk => {
                    let (id, mut state) = self.zombies[i]
                        .udder(calendar, self.elapsed_moves)
                        .context("no milk source")?;
                    let milk = self.map.catalog().item_kind(id).context("unknown milk")?;
                    ensure!(state.charges > 0, "no more milk");
                    let load = self.load();
                    let (outcome, cost) = match destination {
                        Some(MilkUse::Drink) => {
                            let stats =
                                self.fresh_drink(milk).context("cannot drink this liquid")?;
                            self.ingest_serving(milk, stats, 0);
                            result.produced = 1;
                            (crate::Outcome::Consumed(milk), self.consume_moves(milk))
                        }
                        Some(MilkUse::Ground { at, charges }) => {
                            ensure!(
                                (1..=state.charges).contains(&charges),
                                "invalid amount of milk"
                            );
                            self.spill_liquid(at, milk, charges)?;
                            result.produced = charges;
                            (crate::Outcome::Poured(milk), 100)
                        }
                        None => {
                            let vessel = job.vessel.context("choose a milk vessel")?;
                            let room = self
                                .milk_vessels(milk)
                                .into_iter()
                                .find(|v| v.id == vessel)
                                .context("vessel no longer available")?
                                .room;
                            result.produced = room.min(state.charges);
                            self.add_liquid(vessel, milk, result.produced)?;
                            self.validate_liquid_load(load)?;
                            (crate::Outcome::Poured(milk), 100)
                        }
                    };
                    result.milk_use = destination;
                    state.charges -= result.produced;
                    self.zombies[i].timers.udder = Some(state);
                    if self.native_companion_actions_enabled() {
                        transfer = Some((outcome, cost, load));
                    }
                }
                AnimalProduct::Wool => {
                    let tool = job.tool.context("missing shearing tool")?;
                    let (_, cost) = self.shears(tool).context("lost shears")?;
                    ensure!(self.can_drop_at(self.player), "no room for wool");
                    self.place_bn_stack(
                        self.player,
                        &[StartingItem {
                            id: "wool_staple".into(),
                            count: u32::from(WOOL),
                            ..Default::default()
                        }],
                    )?;
                    if cost > 0 {
                        self.spend_tool_charges(tool, cost);
                    }
                    let season = u64::from(calendar.season_days()) * DAY * SECOND;
                    self.zombies[i].timers.sheared_until =
                        Some(self.elapsed_moves.saturating_add(season));
                    result.produced = WOOL;
                    result.tool_charges = cost;
                }
            }
            self.release_work_tie(job);
            if let Some((outcome, cost, load)) = transfer {
                self.advance_clock(outcome, cost, self.elapsed_cost(cost), load);
                result.elapsed_moves = self.elapsed_moves - start;
            }
            result.finished = true;
        }
        Ok(result)
    }
}
