//! Resolve one paid BN repair or disassembly. The workshop has its own
//! reproducible roll sequence, independent of combat, previews and retries.
mod furniture;
mod learning;
mod maintenance;
#[cfg(test)]
mod tests;
mod weapons;
use super::{history::Part, Reach, World};
use crate::{
    crafting::{
        Adjustment, Chapter, Consumption, ItemWork, Lesson, RecipeCatalog, Recovery, RepairChance,
        RepairChoice, RepairOutcome, RepairResult, TailoringPreview, Usage, WorkReport,
    },
    random::Random,
    Direction, Point,
};
use anyhow::{bail, ensure, Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
pub use weapons::{Breakage, BrokenPart, PartFate};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::world::items) struct Workshop {
    seed: u64,
    rules: u64,
    attempts: u64,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    tailoring: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    ingredient_age: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    sizing: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    job: Option<Job>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    maintenance: Option<u64>,
    /// Recipes of no paper book that were memorized at a finished craft. Only
    /// a digital reader can have started such work.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub(in crate::world::items) recalled: BTreeSet<String>,
    /// The recipes that the survivor knows, for a repair at furniture. The
    /// campaign owns them and tells them again after each load.
    #[serde(skip)]
    known: BTreeSet<String>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Job {
    item: u64,
    kind: String,
    action: ItemWork,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    adjustment: Option<Adjustment>,
    tool: Option<String>,
    zone: String,
    origin: Point,
    started: u64,
    worked: u32,
    /// Moves of `worked` that were done in BN before this game began.
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    brought: Option<u32>,
    total: u32,
}

/// Progress of an imported BN item activity, decoupled from `bn_save`.
pub(in crate::world) struct ItemProgress {
    pub action: ItemWork,
    pub total: u32,
    pub left: u32,
    pub count: u32,
}

impl Workshop {
    pub(in crate::world::items) fn forget(&mut self, id: u64) {
        if self.job.as_ref().is_some_and(|j| j.item == id) {
            self.job = None;
        }
    }
    fn begin_attempt(&mut self) -> Result<Random> {
        let stream = Random(
            self.seed ^ 0x7265_7061_6972_5f31 ^ self.attempts.wrapping_mul(0xd134_2543_de82_ef95),
        );
        self.attempts = self
            .attempts
            .checked_add(1)
            .context("too many workshop attempts")?;
        Ok(stream)
    }
}

struct Plan {
    total: u32,
    skill: Option<String>,
    use_items: Consumption,
    task: Task,
}
enum Task {
    Mend(Mend),
    /// The condition after a released method. None looks the result up when
    /// the work ends, because it also changes fitted parts.
    Maintain(Option<crate::GunCondition>),
    Recover {
        parts: Vec<Part>,
        difficulty: u8,
        location: Point,
        from_craft: bool,
    },
    Study(Chapter),
}
struct Mend {
    chance: RepairChance,
    success: f32,
    damage: f32,
    before: u32,
    limit: u32,
    amount: f32,
    practice: u8,
    trains_to: u8,
}

impl Plan {
    fn adjustment(&self) -> Option<Adjustment> {
        match &self.task {
            Task::Mend(m) => m.chance.tailoring.map(|t| t.action),
            Task::Recover { .. } | Task::Maintain(_) | Task::Study(_) => None,
        }
    }
    fn tool(&self) -> Option<&str> {
        match &self.task {
            Task::Mend(m) => Some(&m.chance.tool),
            Task::Recover { .. } | Task::Maintain(_) | Task::Study(_) => None,
        }
    }
}

impl World<'_> {
    pub fn enable_repair_outcomes(&mut self, seed: u64) -> Result<()> {
        ensure!(
            self.elapsed_moves == 0 && self.items.workshop.is_none(),
            "workshop rules require a fresh world"
        );
        let learning = self.in_wave(crate::world::gates::ITEMS_RECIPE_LEARNING);
        let recipes = self.map().catalog().recipe_catalog()?;
        let rules = recipes.of_wave(self.wave).rules(learning);
        self.items.workshop = Some(Workshop {
            seed,
            rules,
            attempts: 0,
            tailoring: false,
            sizing: None,
            ingredient_age: false,
            job: None,
            maintenance: None,
            recalled: BTreeSet::new(),
            known: BTreeSet::new(),
        });
        Ok(())
    }

    pub fn enable_tailoring_adjustments(&mut self) -> Result<()> {
        let bench = self
            .items
            .workshop
            .as_mut()
            .context("tailoring requires workshop rules")?;
        ensure!(
            self.elapsed_moves == 0 && !bench.tailoring,
            "tailoring requires a fresh workshop"
        );
        bench.tailoring = true;
        Ok(())
    }
    pub fn tailoring_enabled(&self) -> bool {
        self.items.workshop.as_ref().is_some_and(|w| w.tailoring)
    }

    /// Resolve body size from active mutations at each use. A later
    /// mutation or purification can change the fit of every worn copy.
    pub fn enable_garment_sizing(&mut self) -> Result<()> {
        ensure!(
            self.elapsed_moves == 0 && self.tailoring_enabled() && !self.garment_sizing_enabled(),
            "garment sizing requires a fresh tailoring workshop"
        );
        let mut hash = crate::fingerprint::Fingerprint::new();
        for m in self.map().catalog().mutations() {
            if let Some(size) = &m.body_size {
                hash.record(&(&m.id, size))?;
            }
        }
        self.items.workshop.as_mut().expect("tailoring").sizing = Some(hash.finish());
        Ok(())
    }

    pub fn garment_sizing_enabled(&self) -> bool {
        self.items
            .workshop
            .as_ref()
            .is_some_and(|w| w.sizing.is_some())
    }

    /// Retain the rot of edible inputs in freshly made goods and in their
    /// recoverable parts. Keep the earlier workshop rules for old campaigns.
    pub fn enable_ingredient_age(&mut self) -> Result<()> {
        let bench = self
            .items
            .workshop
            .as_mut()
            .context("ingredient age requires workshop rules")?;
        ensure!(
            self.elapsed_moves == 0 && self.needs.is_some() && !bench.ingredient_age,
            "ingredient age requires a new survivor with needs"
        );
        bench.ingredient_age = true;
        Ok(())
    }

    pub fn ingredient_age_enabled(&self) -> bool {
        self.items
            .workshop
            .as_ref()
            .is_some_and(|w| w.ingredient_age)
    }

    pub fn repair_outcomes(&self) -> bool {
        self.items.workshop.is_some()
    }

    pub fn work_remaining(&self, id: u64, action: ItemWork) -> Option<u32> {
        self.items
            .workshop
            .as_ref()?
            .job
            .as_ref()
            .filter(|j| j.item == id && j.action == action)
            .map(|j| j.total - j.worked)
    }

    /// The item, action and remaining moves of the paused workshop job.
    pub fn pending_item_work(&self) -> Option<(u64, ItemWork, u32)> {
        let j = self.items.workshop.as_ref()?.job.as_ref()?;
        Some((j.item, j.action.clone(), j.total - j.worked))
    }

    /// Store progress that BN had already completed on `id`. Nothing is paid
    /// or produced here.
    pub(in crate::world) fn bind_item_work(&mut self, id: u64, task: ItemProgress) -> Result<()> {
        ensure!(
            self.in_wave(crate::world::gates::B_ACTIVITY_WORK),
            "BN item work is not enabled"
        );
        ensure!(
            self.items
                .workshop
                .as_ref()
                .is_some_and(|w| w.job.is_none()),
            "workshop already has a paused job"
        );
        let it = self.instance(id).context("missing work item")?;
        ensure!(
            it.position.map_or(true, |p| self.can_access_items(p)),
            "work item is out of reach"
        );
        ensure!(
            !self.holds_animal(id),
            "release the cat before working on its cage"
        );
        let kind = self.item_id(it.kind).to_owned();
        let recipes = self.map().catalog().recipe_catalog()?;
        let plan = self.work_plan(recipes, id, &task.action, &BTreeSet::new())?;
        ensure!(plan.total > 0 && task.total > 0, "invalid work duration");
        let done = if task.action == ItemWork::Dismantle {
            ensure!(
                u64::from(task.count) * u64::from(plan.total) == u64::from(task.total),
                "mismatched disassembly time"
            );
            (task.total - task.left).min(plan.total.saturating_sub(1))
        } else {
            let rest =
                (u64::from(plan.total) * u64::from(task.left)).div_ceil(u64::from(task.total));
            plan.total.saturating_sub(u32::try_from(rest)?)
        };
        self.items.isolate(id);
        let job = Job {
            item: id,
            kind,
            action: task.action,
            adjustment: plan.adjustment(),
            tool: plan.tool().map(str::to_owned),
            zone: self.active_zone().into(),
            origin: self.player,
            started: self.elapsed_moves,
            worked: done,
            brought: Some(done),
            total: plan.total,
        };
        self.items.workshop.as_mut().expect("workshop").job = Some(job);
        Ok(())
    }

    pub(in crate::world::items) fn validate_workshop(
        &self,
        saved: Option<&Workshop>,
        last: u64,
    ) -> Result<()> {
        let Some(w) = saved else {
            ensure!(self.items.workshop.is_none(), "missing workshop");
            return Ok(());
        };
        let initial = self
            .items
            .workshop
            .as_ref()
            .context("unexpected workshop")?;
        ensure!(
            w.rules == initial.rules
                && w.seed == initial.seed
                && w.tailoring == initial.tailoring
                && w.sizing == initial.sizing
                && w.maintenance == initial.maintenance
                && w.ingredient_age == initial.ingredient_age
                && w.attempts <= self.elapsed_moves,
            "changed workshop rules or seed"
        );
        ensure!(
            w.recalled.is_empty()
                || (self.recipe_learning() && self.in_wave(crate::world::gates::B_ITEM_LABELS)),
            "recipes of a reader without its rules"
        );
        if let Some(j) = &w.job {
            let brought = j.brought.unwrap_or(0);
            ensure!(
                j.item > 0
                    && j.item <= last
                    && (j.worked > 0 || j.brought.is_some())
                    && j.worked < j.total
                    && brought <= j.worked
                    && (j.brought.is_none() || self.in_wave(crate::world::gates::B_ACTIVITY_WORK))
                    && j.started
                        .checked_add(u64::from(j.worked - brought))
                        .is_some_and(|t| t <= self.elapsed_moves),
                "invalid item work progress"
            );
            let catalog = self.map().catalog();
            let def = catalog
                .item_definition(&j.kind)
                .context("invalid work item")?;
            let recipes = catalog.recipe_catalog()?;
            let valid = match &j.action {
                // From the wave of the kit repair no firearm has a mend job.
                ItemWork::Repair
                    if self.gun_upkeep()
                        && def.kind == "GUN"
                        && !def.flags.contains("PRIMITIVE_RANGED_WEAPON") =>
                {
                    false
                }
                ItemWork::Repair => recipes
                    .repairs(def, true)
                    .iter()
                    .any(|c| Some(c.tool) == j.tool.as_deref() && c.actor.moves == j.total),
                ItemWork::Dismantle => {
                    j.tool.is_none()
                        && recipes
                            .disassembly(&j.kind)
                            .map(|r| r.time_moves)
                            .or_else(|| recipes.paper_pages(def)?.checked_mul(10))
                            == Some(j.total)
                }
                ItemWork::Maintain(method) => {
                    let service = if self.gun_upkeep() {
                        recipes.fault_method(method).map(|m| &m.service)
                    } else {
                        recipes.gun_service(method)
                    };
                    // From this wave only a firearm or a dusty mod is mended.
                    let firearm =
                        def.kind == "GUN" && !def.flags.contains("PRIMITIVE_RANGED_WEAPON");
                    let loose = catalog
                        .item_kind(&j.kind)
                        .is_some_and(|k| self.wipes_mod_type(k, method.fault()));
                    w.maintenance.is_some()
                        && (firearm || loose || !self.gun_upkeep())
                        && j.tool.is_none()
                        && service.is_some_and(|m| m.moves == j.total)
                }
                ItemWork::Study => {
                    self.in_wave(crate::world::gates::B_ACTIVITY_WORK)
                        && j.tool.is_none()
                        && j.adjustment.is_none()
                        && recipes.chapter(&j.kind).is_some_and(|b| {
                            b.moves.div_ceil(60) <= j.total && j.total <= b.moves.saturating_mul(40)
                        })
                }
            };
            ensure!(
                valid
                    && (j.adjustment.is_none()
                        || (w.tailoring
                            && j.action == ItemWork::Repair
                            && match j.adjustment {
                                Some(Adjustment::Refit) =>
                                    def.flags.contains("VARSIZE") && !def.flags.contains("FIT"),
                                Some(Adjustment::Downsize | Adjustment::Upsize) =>
                                    w.sizing.is_some()
                                        && def.flags.contains("VARSIZE")
                                        && !def.flags.contains("OVERSIZE"),
                                Some(Adjustment::Reinforce) => self.can_reinforce_saved(&j.kind),
                                None => false,
                            })),
                "invalid saved workshop task"
            );
        }
        Ok(())
    }

    pub(in crate::world) fn validate_work_site(&self) -> Result<()> {
        if let Some(j) = self.items.workshop.as_ref().and_then(|s| s.job.as_ref()) {
            let kind = self.kind_anywhere(j.item).or_else(|| {
                self.items
                    .ammo
                    .installed
                    .values()
                    .find(|mag| mag.id == j.item)
                    .map(|mag| mag.batch.kind)
            });
            if let ItemWork::Maintain(method) = &j.action {
                let found = if self.gun_upkeep() {
                    self.faults_of(j.item).contains(method.fault())
                } else {
                    let state = self.items.ammo.condition.get(&j.item);
                    state.is_some_and(|c| method.applies(*c))
                };
                ensure!(found, "missing gun fault for saved maintenance");
            }
            ensure!(
                self.zone_map(&j.zone)
                    .and_then(|m| m.at(j.origin))
                    .is_some()
                    && kind.is_some_and(|k| self.item_id(k) == j.kind),
                "invalid item work site or item"
            );
        }
        Ok(())
    }

    pub fn repair_preview(
        &self,
        recipes: &RecipeCatalog,
        id: u64,
        known: &BTreeSet<String>,
    ) -> Result<RepairChance> {
        ensure!(self.repair_outcomes(), "legacy repair");
        let Task::Mend(m) = self.repair_plan(recipes, id, known)?.task else {
            unreachable!()
        };
        Ok(m.chance)
    }

    /// The actual carried tool that the workshop would use on this item.
    /// A fixture, an implant or a plan drawing from multiple kits cannot
    /// represent the single tool selected in BN's item action menu.
    pub fn carried_repair_tool(&self, recipes: &RecipeCatalog, id: u64) -> Option<u64> {
        let workshop = self.items.workshop.as_ref()?;
        if self.oxygen().is_some()
            || self.is_riding()
            || self.fine_vision() > 4.
            || self.holds_animal(id)
            || (self.gun_upkeep() && self.firearm(id))
        {
            return None;
        }
        let plan = self.repair_plan(recipes, id, &workshop.known).ok()?;
        let kind = plan.tool()?;
        let mut tools = plan.use_items.reusable.iter().filter_map(|&tool| {
            let it = self.instance(tool)?;
            (self.item_id(it.kind) == kind).then_some(it)
        });
        let tool = tools.next()?;
        (tool.position.is_none() && tools.next().is_none()).then_some(tool.id)
    }

    pub(in crate::world::items) fn repair_difficulty(
        &self,
        recipes: &RecipeCatalog,
        name: &str,
        known: &BTreeSet<String>,
    ) -> (u16, u8) {
        let base = recipes.repair_base(name);
        if let Some(d) = recipes.repair_level(base) {
            return (u16::from(d), d);
        }
        let mut found = false;
        let (mut level, mut practice) = (5, 5);
        for recipe in recipes.for_result(base) {
            found = true;
            let mastered = known.contains(&recipe.id)
                || (!recipe.never_learn
                    && recipe
                        .autolearn
                        .as_ref()
                        .is_some_and(|a| a.iter().all(|(id, &n)| self.skill(id) >= n)));
            let qualified = recipe
                .skill_used
                .as_ref()
                .map_or(true, |s| self.skill(s) >= recipe.difficulty)
                && recipe
                    .required_skills
                    .iter()
                    .all(|(id, &n)| self.skill(id) >= n);
            level = level
                .min(u16::from(recipe.difficulty) + u16::from(!mastered) + u16::from(!qualified));
            practice = practice.min(recipe.difficulty);
        }
        if found {
            (level, practice)
        } else {
            (10, 10)
        }
    }

    // BN unloads tools and cells before dismantling. Until a suitable
    // destination exists, leave the charged object and its contents intact.
    fn unloaded_for_work(&self, id: u64) -> bool {
        !self.holds_items(id)
            && self.carried_creature(id).is_none()
            && !self.items.ammo.loads.contains_key(&id)
            && !self.items.ammo.has_attachments(id)
            && !self.tool_running(id)
            && self.tool_charges(id).unwrap_or(0) == 0
            && !self.battery(id).is_some_and(|b| b.charges > 0)
    }

    fn repair_plan(
        &self,
        recipes: &RecipeCatalog,
        id: u64,
        known: &BTreeSet<String>,
    ) -> Result<Plan> {
        self.repair_plan_reaching(recipes, id, known, &Reach::Repair)
    }

    fn repair_plan_reaching(
        &self,
        recipes: &RecipeCatalog,
        id: u64,
        known: &BTreeSet<String>,
        reach: &Reach<'_>,
    ) -> Result<Plan> {
        let (_, batch) = self.items.batch(id).context("missing repair target")?;
        let def = self
            .map()
            .catalog()
            .definition_for_item(batch.kind)
            .context("unknown repair target")?;
        let limit = self.repair_limit(batch.kind);
        let change = self.next_adjustment(id);
        // A firearm takes a gun repair kit instead. A bow or a sling takes
        // the ordinary tools, loaded or not, but not in the dark.
        let primitive =
            self.gun_upkeep() && def.kind == "GUN" && def.flags.contains("PRIMITIVE_RANGED_WEAPON");
        if primitive {
            ensure!(
                self.oxygen().is_none() && !self.is_riding() && self.fine_vision() <= 4.,
                "cannot repair this here"
            );
        }
        let sturdy = self.can_reinforce_weapon(batch.kind);
        let reinforcing = sturdy && matches!(change, Some((Adjustment::Reinforce, ..)));
        if reinforcing {
            self.check_reinforcement_site()?;
        }
        ensure!(
            (batch.damage > 0 || change.is_some())
                && batch.damage <= limit
                && (!def.count_by_charges || (sturdy && def.stackable))
                && self.pack_charges(id).map_or(true, |n| n <= 1 || !sturdy)
                && !def.flags.contains("NO_REPAIR")
                && (def.kind != "GUN" || primitive)
                && batch.position.map_or(true, |p| self.can_access_items(p))
                && !self.holds_animal(id)
                && self.conjured_seconds(id).is_none(),
            "select a damaged item or an adjustable garment"
        );
        let (base, practice) = self.repair_difficulty(recipes, &def.id, known);
        for RepairChoice {
            tool,
            actor,
            needs,
            amount,
        } in recipes.repairs(def, true)
        {
            if matches!(reach, Reach::Furniture { tool: own, .. } if *own != tool) {
                continue;
            }
            let Ok(usage) = self.plan_reaching(recipes, &needs, 1, reach) else {
                continue;
            };
            if usage.reusable.contains(&id)
                || usage.components.iter().any(|c| c.id == id)
                || usage.tools.iter().any(|c| c.id == id)
            {
                continue;
            }
            // The ordinary repair actor mends damage first. A pristine
            // variable-size garment must be fitted before reinforcement.
            let difficulty = f32::from(base)
                + match change {
                    Some((Adjustment::Refit, ..)) => limit as f32,
                    // BN adds no action difficulty for changing size.
                    Some((Adjustment::Downsize | Adjustment::Upsize, ..)) => 0.,
                    Some((Adjustment::Reinforce, ..)) => limit as f32 + 2.,
                    None => f32::from(crate::catalog::damage_level(batch.damage, limit)),
                };
            let skill = f32::from(self.skill(&actor.skill)) * (1. + f32::from(actor.quality) / 10.);
            let dex = f32::from(self.spell_survivor().map_or(8, |s| s.dexterity));
            let damage = ((difficulty - skill - dex / 5.) / 100.).clamp(0., 1.);
            let success = ((10. + 2. * skill - 2. * difficulty) / 100.).clamp(0., 1. - damage);
            let chance = RepairChance {
                tool: tool.to_owned(),
                material: usage.components[0].kind.clone(),
                needed: usage.components.iter().map(|c| c.count).sum(),
                success: (success * 10000.).round() as u16,
                damage: (damage * 10000.).round() as u16,
                tailoring: change.map(|(action, encumbrance, after)| TailoringPreview {
                    action,
                    moves: actor.moves,
                    charges: usage.charges(),
                    encumbrance,
                    after,
                }),
            };
            return Ok(Plan {
                total: actor.moves,
                skill: Some(actor.skill.clone()),
                use_items: usage,
                task: Task::Mend(Mend {
                    chance,
                    success,
                    damage,
                    before: batch.damage,
                    limit,
                    amount,
                    practice,
                    trains_to: actor.trains_to,
                }),
            });
        }
        bail!("no compatible repair tool, charges or spare material")
    }

    fn recovery_plan(&self, recipes: &RecipeCatalog, id: u64) -> Result<Plan> {
        let it = self.instance(id).context("missing work item")?;
        let data = self.map().catalog();
        let def = data
            .definition_for_item(it.kind)
            .context("unknown work item")?;
        ensure!(
            (it.position.is_some() || self.in_bag_or_hand(&it))
                && !def.liquid
                && self.unloaded_for_work(id)
                && self.conjured_seconds(id).is_none()
                && !["NO_DROP", "NO_UNLOAD", "NO_DISASSEMBLE"]
                    .iter()
                    .any(|&key| def.flags.contains(key)),
            "stow, empty and unload the item before taking it apart"
        );
        let location = std::iter::once(self.player)
            .chain(
                Direction::ALL
                    .into_iter()
                    .filter_map(|d| self.player.neighbor(d)),
            )
            .find(|&p| self.can_drop_at(p))
            .context("no space for parts")?;
        ensure!(
            !self.ingredient_age_enabled()
                || !self
                    .food(id)
                    .is_some_and(|f| f.freshness == crate::Freshness::Rotten),
            "cannot disassemble rotten food"
        );
        let history = self.items.provenance.get(&id);
        let mut parts = Vec::new();
        let (total, count, skill, difficulty, needs) =
            if let Some(recipe) = recipes.disassembly(&def.id) {
                if let Some(entry) = history {
                    parts = entry.recoverable(self);
                } else {
                    for group in &recipe.requirements.components {
                        if let Some(c) = group.iter().find(|c| {
                            c.recoverable
                                && data
                                    .item_definition(&c.id)
                                    .is_some_and(|d| !d.flags.contains("UNRECOVERABLE"))
                        }) {
                            let qty = u32::try_from(c.count)?;
                            if data
                                .item_definition(&c.id)
                                .is_some_and(|d| d.count_by_charges || d.liquid)
                            {
                                parts.push(Part::plain(c.id.clone(), qty));
                            } else {
                                ensure!(qty <= u32::from(u16::MAX), "too many parts");
                                parts.extend((0..qty).map(|_| Part::plain(c.id.clone(), 1)));
                            }
                        }
                    }
                }
                (
                    recipe.time_moves,
                    recipe.disassembly_batch_size(def),
                    recipe.skill_used.clone(),
                    recipe.difficulty,
                    recipe.requirements.reverse_tools(),
                )
            } else if let Some(pages) = recipes.paper_pages(def) {
                parts.push(Part::plain("paper".into(), pages));
                (
                    pages.checked_mul(10).context("book duration overflow")?,
                    1,
                    None,
                    0,
                    Default::default(),
                )
            } else {
                bail!("item has no disassembly recipe");
            };
        ensure!(
            !parts.is_empty()
                && count > 0
                && count <= u32::from(self.pack_charges(id).unwrap_or(1)),
            "insufficient material to dismantle"
        );
        let mut check = self.clone();
        check.consume_material(id, count as u16);
        let mut use_items = check.check_requirements(recipes, &needs, 1)?;
        use_items.components.push(Usage {
            id,
            kind: def.id.clone(),
            count,
            holder: None,
            recoverable: false,
        });
        Ok(Plan {
            total,
            skill,
            use_items,
            task: Task::Recover {
                parts,
                difficulty,
                location,
                from_craft: history.is_some(),
            },
        })
    }

    /// Whether the item can be taken apart here and now.
    pub(in crate::world::items) fn can_dismantle(&self, id: u64) -> bool {
        let recipes = self.map().catalog().recipe_catalog();
        self.repair_outcomes() && recipes.is_ok_and(|r| self.recovery_plan(r, id).is_ok())
    }

    fn study_plan(&self, recipes: &RecipeCatalog, id: u64) -> Result<Plan> {
        let it = self.instance(id).context("missing work item")?;
        let kind = self.item_id(it.kind);
        let book = recipes.chapter(kind).context("select a readable book")?;
        let student = self.training().context("reading requires a character")?;
        ensure!(!student.has_trait("ILLITERATE"), "cannot read this book");
        self.ensure_focus()?;
        if let Some(skill) = &book.skill {
            ensure!(
                student.level(skill) >= book.required,
                "this book requires more experience"
            );
        }
        Ok(Plan {
            total: self.reading_time(book)?,
            skill: None,
            use_items: Consumption::default(),
            task: Task::Study(book.clone()),
        })
    }

    fn work_plan(
        &self,
        recipes: &RecipeCatalog,
        id: u64,
        action: &ItemWork,
        known: &BTreeSet<String>,
    ) -> Result<Plan> {
        match action {
            ItemWork::Repair => self.repair_plan(recipes, id, known),
            ItemWork::Dismantle => self.recovery_plan(recipes, id),
            ItemWork::Maintain(method) => self.maintenance_plan(recipes, id, method),
            ItemWork::Study => self.study_plan(recipes, id),
        }
    }

    pub(super) fn work_interval(
        &mut self,
        recipes: &RecipeCatalog,
        report: &mut WorkReport,
        budget: u32,
        known: &BTreeSet<String>,
    ) -> Result<()> {
        let learning = self.in_wave(crate::world::gates::ITEMS_RECIPE_LEARNING);
        ensure!(
            recipes.rules(learning) == self.items.workshop.as_ref().unwrap().rules,
            "workshop catalog changed"
        );
        let id = report.item;
        let action = report.action.clone();
        let plan = self.work_plan(recipes, id, &action, known)?;
        // Only a book that is still closed needs the light.
        ensure!(
            action != ItemWork::Study
                || !self.too_dark_to_read()
                || self.work_remaining(id, action.clone()).is_some(),
            "too dark to read"
        );
        let started = self.elapsed_moves;
        let mut job = Job {
            item: id,
            kind: report.kind.clone(),
            action: action.clone(),
            adjustment: plan.adjustment(),
            tool: plan.tool().map(str::to_owned),
            zone: self.active_zone().into(),
            origin: self.player,
            started,
            worked: 0,
            brought: None,
            total: plan.total,
        };
        if let Some(old) = self
            .items
            .workshop
            .as_ref()
            .unwrap()
            .job
            .as_ref()
            .filter(|j| j.item == id && j.action == action)
        {
            if matches!(action, ItemWork::Study) {
                job.started = old.started;
                job.worked = old.worked;
                job.brought = old.brought;
                job.total = old.total;
            } else {
                ensure!(
                    old.zone == job.zone && old.origin == job.origin,
                    "return to the item work site"
                );
                if old.tool == job.tool
                    && old.total == job.total
                    && old.adjustment == job.adjustment
                {
                    job = old.clone();
                }
            }
        }
        if job.worked == 0 && self.gun_upkeep() && matches!(action, ItemWork::Maintain(_)) {
            self.copy_part_faults(id)?;
        }
        if job.worked == 0 && matches!(action, ItemWork::Study) {
            self.enjoy_book(recipes, id, &job.kind, Some(job.total))?;
        }
        self.advance_tending_activity(budget.min(job.total - job.worked))?;
        job.worked += u32::try_from(self.elapsed_moves - started)?;
        let workshop = self.items.workshop.as_mut().unwrap();
        workshop.job = None;
        let Some(current) = self.instance(id) else {
            return Ok(());
        };
        if self.hp == 0 {
            return Ok(());
        }
        if job.worked < job.total {
            let current_kind = self.item_id(current.kind);
            if current_kind != job.kind {
                // Running tools can revert mid-work (e.g. thermal_suit_on -> thermal_suit);
                // keep the paused job only if the new kind still matches the plan.
                let Ok(confirmed) = self.work_plan(recipes, id, &action, known) else {
                    return Ok(());
                };
                if confirmed.tool() != plan.tool()
                    || confirmed.total != job.total
                    || confirmed.adjustment() != plan.adjustment()
                {
                    return Ok(());
                }
                job.kind = current_kind.to_owned();
            }
            // A later use of an identical spare must not retire this id.
            self.items.isolate(id);
            report.remaining = Some(job.total - job.worked);
            self.items.workshop.as_mut().unwrap().job = Some(job);
            return Ok(());
        }
        // An attack while working may have destroyed a tool or a garment.
        let Ok(mut confirmed) = self.work_plan(recipes, id, &action, known) else {
            return Ok(());
        };
        if confirmed.tool() != plan.tool()
            || confirmed.use_items != plan.use_items
            || confirmed.adjustment() != plan.adjustment()
        {
            return Ok(());
        }
        report.skill = confirmed.skill;
        match confirmed.task {
            Task::Study(book) => {
                self.enjoy_book(recipes, id, &job.kind, None)?;
                self.learn(&book, recipes, report, known);
                report.completed = true;
                return Ok(());
            }
            Task::Maintain(after) => {
                self.apply_consumption(&confirmed.use_items);
                if let Some(after) = after {
                    self.set_gun_condition(id, after);
                } else if let ItemWork::Maintain(method) = &action {
                    self.finish_mending(recipes, id, method)?;
                }
            }
            Task::Mend(m) => {
                let mut rng = self.items.workshop.as_mut().unwrap().begin_attempt()?;
                self.finish_repair(report, m, &mut confirmed.use_items, &mut rng)?;
            }
            Task::Recover {
                parts,
                difficulty,
                location,
                from_craft,
            } => {
                let mut rng = self.items.workshop.as_mut().unwrap().begin_attempt()?;
                let (_, source) = self.items.batch(id).context("missing source")?;
                let level =
                    crate::catalog::damage_level(source.damage, self.repair_limit(source.kind));
                let chance = 0.8f64.powi(i32::from(level)) as f32;
                let fitted = self.garment_adjustments(id).is_some_and(|a| a.fitted);
                let skill = report.skill.as_ref().map_or(0, |s| self.skill(s));
                let int = self
                    .effective_intelligence(self.training().map_or(8, |t| t.stats.intelligence));
                self.release_toolmods(id, false, location)?;
                self.apply_consumption(&confirmed.use_items);
                let mut recovery = Recovery {
                    from_craft,
                    ..Default::default()
                };
                for part in parts {
                    let dice = |r: &mut Random, n: u32, sides: u64| -> u64 {
                        (0..n).map(|_| 1 + r.below(sides)).sum()
                    };
                    let trained = dice(&mut rng, 2 + 4 * u32::from(skill), 16 + u64::from(int));
                    let challenge = dice(&mut rng, u32::from(difficulty), 24);
                    if difficulty > 0 && trained <= challenge {
                        recovery.lost_to_skill += 1;
                    } else if (rng.uniform() as f32) >= chance {
                        recovery.lost_to_damage += 1;
                    } else {
                        part.drop_part(self, location, &mut report.produced)?;
                    }
                }
                if fitted {
                    self.fit_products(&report.produced);
                }
                report.recovery = Some(recovery);
                if let Some(skill) = &report.skill {
                    report.practice = self.practice(skill, u32::from(difficulty) * 2, difficulty);
                }
                // BN asks for the lesson last, so practice counts first.
                if let Some((id, lesson)) =
                    self.parts_lesson(recipes, &report.kind, known, &mut rng)
                {
                    report.lesson = Some(lesson);
                    if lesson == Lesson::Learned {
                        report.learned.insert(id);
                    }
                }
            }
        }
        report.consumption = confirmed.use_items;
        report.completed = true;
        Ok(())
    }

    fn finish_repair(
        &mut self,
        report: &mut WorkReport,
        m: Mend,
        usage: &mut Consumption,
        rng: &mut Random,
    ) -> Result<()> {
        let id = report.item;
        let kind = self.instance(id).context("missing repair target")?.kind;
        let step = self.wear_step(kind);
        let roll = rng.uniform() as f32;
        let (outcome, after) = if roll > 1. - m.damage {
            if self.garment_reinforced(id) {
                self.absorb_reinforcement(id, 1);
                (RepairOutcome::Damaged, Some(0))
            } else if m.before == m.limit {
                (RepairOutcome::Destroyed, None)
            } else {
                (
                    RepairOutcome::Damaged,
                    Some(m.before.saturating_add(step).min(m.limit)),
                )
            }
        } else if roll < m.success {
            match m.chance.tailoring.map(|t| t.action) {
                Some(Adjustment::Refit) => (RepairOutcome::Refitted, Some(0)),
                Some(Adjustment::Downsize) => (RepairOutcome::Downsized, Some(0)),
                Some(Adjustment::Upsize) => (RepairOutcome::Upsized, Some(0)),
                Some(Adjustment::Reinforce) => (RepairOutcome::Reinforced, Some(0)),
                None => (RepairOutcome::Repaired, Some(m.before.saturating_sub(step))),
            }
        } else {
            (RepairOutcome::Unchanged, Some(m.before))
        };
        let mut needed = if matches!(
            outcome,
            RepairOutcome::Repaired
                | RepairOutcome::Refitted
                | RepairOutcome::Downsized
                | RepairOutcome::Upsized
                | RepairOutcome::Reinforced
        ) {
            (m.amount.floor() as u32 + u32::from((rng.uniform() as f32) < m.amount.fract()))
                .max(1)
                .min(m.chance.needed)
        } else {
            0
        };
        usage.components.retain_mut(|c| {
            c.count = c.count.min(needed);
            needed -= c.count;
            c.count > 0
        });
        self.apply_consumption(usage);
        if let Some(n) = after {
            self.set_wear_units(id, n);
            match outcome {
                RepairOutcome::Refitted => {
                    self.items.alterations.entry(id).or_default().fitted = true
                }
                RepairOutcome::Downsized | RepairOutcome::Upsized => {
                    let a = self.items.alterations.entry(id).or_default();
                    a.size = (outcome == RepairOutcome::Downsized)
                        .then_some(crate::crafting::GarmentSize::Undersize);
                    if *a == Default::default() {
                        self.items.alterations.remove(&id);
                    }
                }
                RepairOutcome::Reinforced => {
                    self.items.alterations.entry(id).or_default().reinforced = true
                }
                _ => {}
            }
            #[cfg(feature = "lua")]
            if n != m.before {
                self.lua_durability(id, kind, m.before, n);
            }
            #[cfg(not(feature = "lua"))]
            let _ = kind;
        } else {
            if self.items.weapon == Some(id) {
                self.items.equip_weapon(None);
            }
            self.items.worn.remove(id);
            self.items.isolate(id);
            let at = self
                .instance(id)
                .and_then(|it| it.position)
                .unwrap_or(self.player);
            self.spill_drink(id, at);
            self.eject_tool_cell(id);
            self.spill_at_item(id);
            if self.gun_upkeep() {
                self.spill_gun(id)?;
            }
            self.release_toolmods(id, true, self.player)?;
            self.forget_package(id);
            self.items.consume_one(id);
        }
        let skill = report.skill.as_deref().expect("repair skill");
        if self.skill(skill) < m.trains_to {
            report.practice = self.practice(skill, u32::from(m.practice.max(1)), m.trains_to - 1);
        }
        report.repair = Some(RepairResult {
            chance: m.chance,
            outcome,
            before: m.before,
            after,
        });
        Ok(())
    }
}
