//! The workbench uses ordinary nearby items and the current survivor's skills.
use super::{Mission, Phase};
use anyhow::{ensure, Context, Result};
use crt_core::{
    crafting::{
        fault_left, CraftOutcome, CraftReport, CraftStop, FaultMethod, GunRepairResult,
        GunRepairStep, ItemWork, Lesson, Recipe, RecipeCatalog, WorkReport,
    },
    Direction, Point, World, MOVES_PER_TURN,
};
use std::collections::BTreeSet;

pub(super) fn stock_workshop(world: &mut World, shelter: Point) -> Result<()> {
    let shelf = shelter.neighbor(Direction::North).context("no workbench")?;
    // The shelter is mirrored on both axes. Keep bulk materials on its
    // bench, so collecting the north shelf does not also pick up the lumber.
    let bench = Direction::ALL
        .into_iter()
        .filter_map(|dir| shelter.neighbor(dir))
        .find(|&p| {
            world
                .map()
                .at(p)
                .and_then(|c| c.furniture)
                .is_some_and(|f| f.id == "f_bench")
        })
        .context("missing shelter bench")?;
    for (name, count) in [
        ("pockknife", 1),
        ("stick", 13),
        ("pan", 1),
        ("hotplate", 1),
        ("meat", 2),
        ("rag", 6),
        ("duct_tape", 1),
        ("disinfectant", 1),
        ("sewing_kit", 1),
        ("thread", 1),
        ("hammer", 1),
        ("scrap", 4),
        ("2x4", 4),
        ("nail", 1),
        ("cookbook", 1),
    ] {
        let pos = match name {
            "stick" | "scrap" | "2x4" => bench,
            _ => shelf,
        };
        world.place_item_by_id(pos, name, count)?;
    }
    let cell = world.place_single_by_id(shelf, "medium_battery_cell")?;
    world.set_initial_charge(cell, 100)?;
    let bottle = world.place_single_by_id(shelf, "bottle_plastic")?;
    let water = world
        .map()
        .catalog()
        .item_kind("water")
        .context("missing raw water")?;
    world.place_liquid(bottle, water, 2)?;
    world.place_item_by_id(shelf, "splinter", 6)?;
    let kit = world.place_single_by_id(shelf, "misc_repairkit")?;
    world.set_initial_charge(kit, 50)?;
    world.place_single_by_id(shelf, "pillow")?;
    Ok(())
}

/// A stored outcome can only name losses of this recipe, and it says why the
/// work stopped only if it did stop.
fn valid_outcome(report: &CraftReport, outcome: &CraftOutcome, recipe: &Recipe) -> bool {
    let destroyed = matches!(outcome.stop, Some(CraftStop::Materials | CraftStop::Ruined));
    *outcome != CraftOutcome::default()
        && outcome.setback <= 600 * 10_000
        && (outcome.stop.is_none() || !report.completed)
        && destroyed != outcome.lost.is_empty()
        && outcome.lost.iter().all(|(id, &count)| {
            count > 0
                && recipe
                    .requirements
                    .components
                    .iter()
                    .flatten()
                    .any(|c| c.id == *id)
        })
}

impl<'a> Mission<'a> {
    pub fn recipes(&self) -> Option<&'a RecipeCatalog> {
        self.campaign.as_ref()?.recipes
    }

    /// Known, or written in a book within reach.
    pub fn can_follow(&self, id: &str) -> bool {
        self.knows_recipe(id)
            || self
                .recipes()
                .is_some_and(|recipes| self.world.recipe_guide(recipes, id).is_some())
    }

    pub fn knows_recipe(&self, id: &str) -> bool {
        let Some(recipe) = self.recipes().and_then(|r| r.get(id)) else {
            return false;
        };
        if self.world.debug_recipes_unlocked() {
            return true;
        }
        let Some(training) = self.training() else {
            return false;
        };
        self.campaign
            .as_ref()
            .is_some_and(|c| c.learned.contains(id))
            || self.world.learned_from_npcs(id)
            || self
                .character()
                .is_some_and(|profile| recipe.can_learn(&profile.skills))
            || recipe.autolearn.as_ref().is_some_and(|requirements| {
                !recipe.never_learn
                    && requirements
                        .iter()
                        .all(|(skill, &level)| training.level(skill) >= level)
            })
    }

    /// A repair at furniture counts the known recipes, which the campaign
    /// keeps. Tell the world after each change of them.
    pub(super) fn tell_known_recipes(&mut self) {
        let Some(recipes) = self.recipes() else {
            return;
        };
        let mut known = self.learned_recipes().cloned().unwrap_or_default();
        if let Some(profile) = self.character() {
            known.extend(recipes.known_at_start(&profile.skills));
        }
        self.world.know_recipes(known);
    }

    /// A wheel contact belongs to the drive report. A save with only one of
    /// them could not be loaded.
    pub(crate) fn clear_work_reports(&mut self) {
        self.world.clear_wheel_hit();
        self.drop_reports();
    }

    /// Only for the drive report itself, which keeps the new contact.
    pub(crate) fn drop_reports(&mut self) {
        if let Some(c) = self.campaign.as_mut() {
            c.craft_report = None;
            c.work_report = None;
            c.homestead_report = None;
            c.community_report = None;
            c.cat_report = None;
            c.vehicle_report = None;
            c.tactics_report = None;
            c.powers_report = None;
        }
    }

    pub(crate) fn same_work_reports(&self, other: &Self) -> bool {
        match (&self.campaign, &other.campaign) {
            (Some(a), Some(b)) => {
                a.craft_report == b.craft_report
                    && a.work_report == b.work_report
                    && a.homestead_report == b.homestead_report
                    && a.community_report == b.community_report
                    && a.cat_report == b.cat_report
                    && a.vehicle_report == b.vehicle_report
                    && a.tactics_report == b.tactics_report
                    && a.powers_report == b.powers_report
            }
            _ => true,
        }
    }

    pub(crate) fn cat_report(&self) -> Option<crt_core::community::CatReport> {
        self.campaign.as_ref()?.cat_report
    }

    pub fn work_report(&self) -> Option<&WorkReport> {
        self.campaign.as_ref()?.work_report.as_ref()
    }

    #[cfg(test)]
    pub(crate) fn learn_for_test(&mut self, id: &str) {
        let campaign = self.campaign.as_mut().expect("crafting campaign");
        campaign.learned.insert(id.to_owned());
    }

    pub fn learned_recipes(&self) -> Option<&BTreeSet<String>> {
        self.campaign.as_ref().map(|c| &c.learned)
    }

    pub fn purify_water(&mut self, id: u64) -> Result<()> {
        ensure!(!self.phase.finished(), "work is unavailable");
        self.world.purify_water(id)?;
        if self.world.hp() == 0 {
            self.phase = Phase::Dead;
        }
        self.last = None;
        self.clear_work_reports();
        Ok(())
    }

    fn repair_knowledge(&self, id: u64) -> BTreeSet<String> {
        let Some((recipes, item)) = self.recipes().zip(self.world.instance(id)) else {
            return BTreeSet::new();
        };
        recipes
            .for_result(recipes.repair_base(self.world.item_id(item.kind)))
            .filter(|r| self.knows_recipe(&r.id))
            .map(|r| r.id.clone())
            .collect()
    }

    pub fn repair_preview(&self, id: u64) -> Option<crt_core::crafting::RepairChance> {
        self.world
            .repair_preview(self.recipes()?, id, &self.repair_knowledge(id))
            .ok()
    }

    /// The recipes that the work on `id` could teach and that the survivor
    /// knows already. Practice during the work can teach more of them, so
    /// this is asked before the work.
    fn known_lessons(&self, id: u64, action: &ItemWork) -> BTreeSet<String> {
        let Some((recipes, item)) = self.recipes().zip(self.world.instance(id)) else {
            return BTreeSet::new();
        };
        let kind = self.world.item_id(item.kind);
        let ids: Vec<&String> = match action {
            ItemWork::Dismantle => recipes
                .disassembly(kind)
                .map(|r| &r.id)
                .into_iter()
                .collect(),
            ItemWork::Study => recipes
                .recipes
                .values()
                .filter(|r| r.book_learn.contains_key(kind))
                .map(|r| &r.id)
                .collect(),
            _ => Vec::new(),
        };
        ids.into_iter()
            .filter(|id| self.knows_recipe(id))
            .cloned()
            .collect()
    }

    pub fn item_work(&mut self, id: u64, action: ItemWork) -> Result<()> {
        ensure!(!self.phase.finished(), "work is unavailable");
        let recipes = self.recipes().context("crafting is unavailable")?;
        let learning = self.world.recipe_learning();
        let known = if action == ItemWork::Repair && self.world.repair_outcomes() {
            self.repair_knowledge(id)
        } else if learning {
            self.known_lessons(id, &action)
        } else {
            BTreeSet::new()
        };
        let budget = if action == ItemWork::Study {
            u32::MAX
        } else {
            600 * MOVES_PER_TURN
        };
        let mut report = self
            .world
            .item_work_for(recipes, id, action, budget, &known)?;
        if self.world.hp() == 0 {
            self.phase = Phase::Dead;
        }
        self.last = None;
        self.clear_work_reports();
        if !learning {
            report.learned.retain(|id| !self.knows_recipe(id));
        }
        let campaign = self.campaign.as_mut().expect("crafting campaign");
        campaign.learned.extend(report.learned.iter().cloned());
        campaign.work_report = Some(report);
        self.tell_known_recipes();
        Ok(())
    }

    pub(crate) fn restore_work(
        &mut self,
        report: Option<WorkReport>,
        learned: &BTreeSet<String>,
    ) -> Result<()> {
        let initial = self.learned_recipes();
        ensure!(
            initial.map_or(true, |ids| ids.is_subset(learned)),
            "lost imported recipe"
        );
        if report.is_none() && learned.is_empty() {
            self.tell_known_recipes();
            return Ok(());
        }
        let recipes = self.recipes().context("unexpected item work")?;
        let learning = self.world.recipe_learning();
        ensure!(
            learned
                .iter()
                .all(|id| initial.is_some_and(|ids| ids.contains(id))
                    || recipes.get(id).is_some_and(|r| !r.never_learn
                        && (!r.book_learn.is_empty()
                            || self.world.recalled_from_reader(id)
                            || learning && recipes.taught_by_parts(id)))),
            "invalid book knowledge"
        );
        if let Some(r) = &report {
            let modern = self.world.repair_outcomes();
            ensure!(
                r.repair.is_some()
                    == (modern
                        && r.action == ItemWork::Repair
                        && r.completed
                        && r.gun_repair.is_none())
                    && (r.gun_repair.is_none()
                        || (modern && r.action == ItemWork::Repair && r.completed))
                    && r.recovery.is_some()
                        == (modern && r.action == ItemWork::Dismantle && r.completed)
                    && (r.remaining.is_none()
                        || (!r.completed
                            && r.remaining == self.world.work_remaining(r.item, r.action.clone())
                            && r.produced.is_empty()
                            && r.consumption == Default::default())),
                "invalid workshop result"
            );
            if let ItemWork::Maintain(method) = &r.action {
                let upkeep = self.world.gun_upkeep();
                let data = recipes.fault_method(method).filter(|_| upkeep);
                let service = if upkeep {
                    data.map(|m| &m.service)
                } else {
                    recipes.gun_service(method)
                };
                let service = service.context("missing gun service")?;
                let mended = if let Some(data) = data {
                    !r.completed || self.valid_mending(r, method.fault(), data)
                } else {
                    let condition = self.world.gun_condition(r.item);
                    condition.is_some_and(|state| !method.applies(state))
                };
                ensure!(
                    self.world.gun_maintenance_enabled()
                        && r.moves > 0
                        && r.moves <= service.moves
                        && r.skill.is_none()
                        && r.practice == 0
                        && r.produced.is_empty()
                        && (!r.completed || mended)
                        && (!r.completed
                            || self
                                .world
                                .instance(r.item)
                                .is_some_and(|i| self.world.item_id(i.kind) == r.kind))
                        && (r.completed || r.consumption == Default::default()),
                    "invalid gun maintenance report"
                );
            }
            if let Some(repair) = &r.gun_repair {
                ensure!(
                    self.valid_gun_repair(r, repair),
                    "invalid gun repair result"
                );
            }
            if let Some(m) = &r.repair {
                use crt_core::crafting::RepairOutcome::*;
                let expected = match m.outcome {
                    Repaired => m.before.checked_sub(1),
                    Refitted | Downsized | Upsized | Reinforced => Some(0),
                    Unchanged => Some(m.before),
                    Damaged
                        if m.before == 0
                            && m.after == Some(0)
                            && self.world.garment_sizing_enabled()
                            && m.chance.tailoring.is_some_and(|t| {
                                matches!(
                                    t.action,
                                    crt_core::crafting::Adjustment::Downsize
                                        | crt_core::crafting::Adjustment::Upsize
                                )
                            }) =>
                    {
                        Some(0)
                    }
                    Damaged => m.before.checked_add(1),
                    Destroyed => None,
                };
                let actual = self
                    .world
                    .weapon_condition(r.item)
                    .map(|c| c.damage)
                    .or_else(|| self.world.armor_damage(r.item));
                let adjusted = if let Some(t) = m.chance.tailoring {
                    use crt_core::crafting::Adjustment;
                    let state = self.world.garment_adjustments(r.item);
                    self.world.tailoring_enabled()
                        && (self.world.garment_sizing_enabled()
                            || !matches!(t.action, Adjustment::Downsize | Adjustment::Upsize))
                        && m.before == 0
                        && t.moves >= r.moves
                        && self.world.valid_tailoring_after(
                            &r.kind,
                            t.action,
                            t.encumbrance,
                            t.after,
                        )
                        && r.consumption.total_charges() == u64::from(t.charges)
                        && match m.outcome {
                            Refitted => {
                                t.action == Adjustment::Refit && state.is_some_and(|a| a.fitted)
                            }
                            Downsized | Upsized => {
                                let down = m.outcome == Downsized;
                                self.world.garment_sizing_enabled()
                                    && t.action
                                        == if down {
                                            Adjustment::Downsize
                                        } else {
                                            Adjustment::Upsize
                                        }
                                    && state.is_some_and(|a| {
                                        a.fitted
                                            && a.size
                                                == down.then_some(
                                                    crt_core::crafting::GarmentSize::Undersize,
                                                )
                                    })
                            }
                            Reinforced => {
                                t.action == Adjustment::Reinforce
                                    && (state.is_some_and(|a| a.reinforced)
                                        || self.world.reinforced(r.item))
                            }
                            Repaired => false,
                            _ => true,
                        }
                } else {
                    m.before > 0
                        && !matches!(m.outcome, Refitted | Downsized | Upsized | Reinforced)
                };
                ensure!(
                    m.chance.needed > 0
                        && u32::from(m.chance.success) + u32::from(m.chance.damage) <= 10000
                        && adjusted
                        && m.after == expected
                        && m.after == actual
                        && (m.outcome == Destroyed) == self.world.instance(r.item).is_none()
                        && matches!(
                            m.outcome,
                            Repaired | Refitted | Downsized | Upsized | Reinforced
                        ) != r.consumption.components.is_empty()
                        && r.consumption
                            .components
                            .iter()
                            .all(|c| c.kind == m.chance.material)
                        && self.world.map().catalog().has_item(&m.chance.tool)
                        && self.world.map().catalog().has_item(&m.chance.material),
                    "invalid repair result"
                );
            }
            let entry = recipes
                .disassembly(&r.kind)
                .filter(|d| !d.decomp_learn.is_empty());
            if let Some(lesson) = r.lesson {
                ensure!(
                    learning
                        && r.action == ItemWork::Dismantle
                        && r.completed
                        && entry.is_some_and(|d| if lesson == Lesson::Learned {
                            r.learned.len() == 1 && r.learned.contains(&d.id)
                        } else {
                            r.learned.is_empty()
                        }),
                    "invalid disassembly lesson"
                );
            }
            let sourced = match r.action {
                ItemWork::Study => {
                    !learning
                        || r.learned.is_empty()
                        || r.completed
                            && r.learned.iter().all(|id| {
                                recipes
                                    .get(id)
                                    .is_some_and(|x| x.book_learn.contains_key(&r.kind))
                            })
                }
                ItemWork::Dismantle if r.lesson == Some(Lesson::Learned) => true,
                _ => r.learned.is_empty(),
            };
            ensure!(
                r.item > 0
                    && self.world.map().catalog().has_item(&r.kind)
                    && u64::from(r.moves) <= self.world.elapsed_moves()
                    && r.learned.is_subset(learned)
                    && initial.map_or(true, |ids| r.learned.is_disjoint(ids))
                    && sourced
                    && self.world.furniture_report_fits(&r.consumption, None),
                "invalid item work report"
            );
        }
        let campaign = self.campaign.as_mut().expect("crafting campaign");
        campaign.work_report = report;
        campaign.learned.clone_from(learned);
        self.tell_known_recipes();
        Ok(())
    }

    pub fn craft_report(&self) -> Option<&CraftReport> {
        self.campaign.as_ref()?.craft_report.as_ref()
    }

    pub fn craft(&mut self, id: &str, batch: u16) -> Result<CraftReport> {
        let recipes = self.recipes().context("crafting is unavailable")?;
        // A book only has to start the work, not to continue it.
        let resuming = self
            .world
            .current_craft()
            .is_some_and(|job| job.recipe == id);
        ensure!(
            !self.phase.finished()
                && (self.knows_recipe(id)
                    || resuming
                    || self.world.recipe_guide(recipes, id).is_some()),
            "unknown recipe {id}"
        );
        let recipe = recipes.get(id).context("missing recipe")?;
        let mut report = self
            .world
            .craft_for(recipes, id, batch, 600 * MOVES_PER_TURN)?;
        if self.world.hp() == 0 {
            self.phase = Phase::Dead;
        } else if report.completed && !self.world.in_wave(2) {
            // From wave 2 the core gives practice while the work goes on.
            if let Some(skill) = &recipe.skill_used {
                let points = recipe.batch_time(batch)?.div_ceil(600).clamp(1, 300);
                self.world
                    .practice(skill, points, recipe.difficulty.saturating_add(1));
            }
        }
        // Asked again: the practice of this craft may have taught it.
        if self.world.hp() > 0 && report.completed && !self.knows_recipe(id) {
            report.recall = self.world.recall_recipe(recipes, id)?;
            if report.recall.as_ref().is_some_and(|r| r.learned) {
                let campaign = self.campaign.as_mut().expect("crafting campaign");
                campaign.learned.insert(id.to_owned());
                self.tell_known_recipes();
            }
        }
        self.last = None;
        self.clear_work_reports();
        self.campaign
            .as_mut()
            .expect("crafting campaign")
            .craft_report = Some(report.clone());
        Ok(report)
    }

    pub(crate) fn restore_craft(&mut self, report: Option<CraftReport>) -> Result<()> {
        if self.world.current_craft().is_none() && report.is_none() {
            return Ok(());
        }
        let recipes = self.recipes().context("unexpected crafting data")?;
        self.world.validate_craft(recipes)?;
        // The book of an unknown recipe may be gone by now.
        let startable = |id: &str| {
            self.may_continue(id)
                || recipes
                    .get(id)
                    .is_some_and(|r| self.world.startable_from_source(r))
        };
        if let Some(job) = self.world.current_craft() {
            ensure!(startable(&job.recipe), "unknown saved craft");
        }
        if let Some(r) = &report {
            let ruined = r.outcome.as_ref().is_some_and(|o| {
                o.stop == Some(CraftStop::Ruined) && self.world.current_craft().is_none()
            });
            if let Some(recall) = &r.recall {
                let recipe = recipes
                    .get(&r.recipe)
                    .filter(|x| r.completed && self.world.startable_from_source(x))
                    .context("invalid crafting report")?;
                let fits = recall
                    .guide
                    .as_ref()
                    .map_or(true, |guide| self.world.guide_fits(recipes, recipe, guide));
                ensure!(
                    fits && (!recall.learned
                        || !recipe.never_learn
                            && self
                                .learned_recipes()
                                .is_some_and(|ids| ids.contains(&r.recipe))),
                    "invalid recipe recall"
                );
            }
            ensure!(
                startable(&r.recipe)
                    && self.world.furniture_report_fits(
                        &r.consumption,
                        r.outcome.as_ref().and_then(|o| o.stop)
                    )
                    && u64::from(r.moves) <= self.world.elapsed_moves()
                    && r.moves <= 600 * MOVES_PER_TURN
                    && r.outcome.as_ref().map_or(true, |outcome| {
                        self.world.in_wave(2)
                            && recipes
                                .get(&r.recipe)
                                .is_some_and(|recipe| valid_outcome(r, outcome, recipe))
                    })
                    && (r.completed
                        || self.world.hp() == 0
                        || ruined
                        || self
                            .world
                            .current_craft()
                            .is_some_and(|job| job.recipe == r.recipe && r.moves <= job.worked)),
                "invalid crafting report"
            );
        }
        self.campaign
            .as_mut()
            .expect("crafting campaign")
            .craft_report = report;
        Ok(())
    }

    /// Only a firearm or a dusty loose mod is mended, and the method leaves its
    /// effects on it.
    fn valid_mending(&self, r: &WorkReport, fault: &str, data: &FaultMethod) -> bool {
        let world = &self.world;
        let Some(def) = world.map().catalog().item_definition(&r.kind) else {
            return false;
        };
        let also = data.also_mends.as_deref();
        let dry = def.flags.contains("NEEDS_NO_LUBE");
        let left = fault_left(data.turns_into.as_deref(), dry);
        let now = world.faults_of(r.item);
        let added = left.filter(|&next| Some(next) != also);
        let fouling = matches!(fault, "fault_gun_dirt" | "fault_gun_blackpowder");
        let gun = def.kind == "GUN" && !def.flags.contains("PRIMITIVE_RANGED_WEAPON");
        (gun || world.wipes_loose_mod(r.item, fault))
            && added.map_or(true, |next| now.contains(next))
            && also.map_or(true, |other| !now.contains(other))
            && (added == Some(fault) || !now.contains(fault))
            && !(fouling && world.gun_condition(r.item).is_some_and(|c| c.dirt > 0))
    }

    /// A kit repair is done at once, but monsters act while its time passes
    /// and can then wear or take the gun.
    fn valid_gun_repair(&self, r: &WorkReport, repair: &GunRepairResult) -> bool {
        let world = &self.world;
        let Some(recipes) = self.recipes() else {
            return false;
        };
        let def = world.map().catalog().item_definition(&r.kind);
        let cost = recipes.gun_kit_charges(&repair.kit);
        let now = world
            .instance(r.item)
            .filter(|it| world.item_id(it.kind) == r.kind)
            .map(|_| {
                let damage = world.gun_damage(r.item).unwrap_or(0);
                if world.gun_accurized(r.item) {
                    -1000
                } else {
                    i64::from(damage) * 1000
                }
            });
        let max = world
            .map()
            .catalog()
            .item_kind(&r.kind)
            .and_then(|kind| world.gun_damage_limit(kind))
            .map_or(0, |max| i64::from(max) * 1000);
        // A kit with charges of its own pays from itself, another one from a
        // cell that fits it.
        let own = world
            .map()
            .catalog()
            .item_definition(&repair.kit)
            .is_some_and(|d| d.tool_capacity > 0);
        // One power holder and one reusable kit, and nothing is used up.
        let paid = match r.consumption.tools.as_slice() {
            [t] => {
                let held = world.instance(t.id);
                Some(t.count) == cost
                    && t.id != 0
                    && t.holder.is_none()
                    && !t.recoverable
                    && if own {
                        t.kind == repair.kit && r.consumption.reusable.contains(&t.id)
                    } else {
                        recipes.gun_kit_takes(&repair.kit, &t.kind)
                    }
                    && held.map_or(true, |it| world.item_id(it.kind) == t.kind)
            }
            _ => false,
        };
        let kit = r.consumption.reusable.first().is_some_and(|&id| {
            let held = world.instance(id);
            id != 0 && held.map_or(true, |it| world.item_id(it.kind) == repair.kit)
        });
        world.gun_upkeep()
            && paid
            && kit
            && r.consumption.reusable.len() == 1
            && r.consumption.implant_j == 0
            && def.is_some_and(|d| {
                d.kind == "GUN"
                    && !d.flags.contains("PRIMITIVE_RANGED_WEAPON")
                    && !d.flags.contains("NO_REPAIR")
            })
            && (0..=max).contains(&i64::from(repair.before))
            && repair.before % 1000 == 0
            && repair.step == GunRepairStep::choose(repair.before)
            && repair.after == repair.step.after(repair.before)
            && now.map_or(true, |d| d >= i64::from(repair.after))
            && r.consumption.components.is_empty()
            && r.produced.is_empty()
            && r.learned.is_empty()
            && r.remaining.is_none()
            && r.skill.as_deref() == Some("mechanics")
            && r.moves > 0
    }
}
