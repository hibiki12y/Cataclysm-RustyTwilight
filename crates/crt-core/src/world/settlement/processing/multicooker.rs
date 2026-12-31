//! Furniture multicookers (package `items-furnaces-cooker`), from BN
//! `src/iexamine.cpp` (`iexamine::multicooker`) and
//! `src/craft/multicooker_job.cpp`.
//!
//! A job takes its energy from the grid and its components at the start. It is
//! finished at a fixed clock, which zone trips and saves keep. Removing or
//! replacing the furniture loses the job, as BN loses the furniture variables.

use std::collections::BTreeSet;

use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};

use crate::crafting::{Consumption, Recipe, RecipeCatalog};
use crate::work::{Answer, Ask, Choice, Finish, Interruption, Job, Order, Plan, Target, Words};
use crate::world::{features::subsystem::Subsystem, gates, World};
use crate::{Point, MOVES_PER_TURN};

const SECOND: u64 = MOVES_PER_TURN as u64;
/// BN's batch menu runs from 1 to 50.
const MOST_BATCHES: u64 = 50;

/// The `default_vars` of one cooker furniture.
#[derive(Debug)]
struct Model {
    furniture: &'static str,
    categories: &'static [&'static str],
    recipes: &'static [&'static str],
    charge_start: u64,
    charge_per_min: u32,
    /// `CRAFTSPEEDMULT` in percent of the recipe time.
    time_percent: u64,
}

const FOOD: &[&str] = &["CSC_FOOD_MEAT", "CSC_FOOD_VEGGI", "CSC_FOOD_PASTA"];

const MODELS: &[Model] = &[
    Model {
        furniture: "f_multicooker",
        categories: FOOD,
        recipes: &[],
        charge_start: 10,
        charge_per_min: 10,
        time_percent: 100,
    },
    Model {
        furniture: "f_multicooker_improved",
        categories: FOOD,
        recipes: &["water_clean"],
        charge_start: 5,
        charge_per_min: 5,
        time_percent: 75,
    },
];

impl Model {
    fn takes(&self, recipe: &Recipe) -> bool {
        self.categories.contains(&recipe.subcategory.as_str())
            || self.recipes.contains(&recipe.id.as_str())
    }

    /// `multicooker::calculate_job_cost`: seconds of work and grid energy.
    fn cost(&self, recipe: &Recipe, batch: u16) -> Result<(u64, u64)> {
        let moves = u64::from(recipe.batch_time(batch)?);
        let seconds = moves * self.time_percent / 100 / SECOND;
        let running = (seconds * u64::from(self.charge_per_min)).div_ceil(60);
        Ok((seconds, self.charge_start + running))
    }
}

/// One running or finished job of a cooker.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CookerJob {
    pub zone: String,
    pub at: Point,
    /// The furniture that holds the job.
    pub furniture: String,
    pub recipe: String,
    pub result: String,
    /// BN `BATCHCOUNT`: units or charges of the result.
    pub count: u16,
    pub started_at: u64,
    pub finishes_at: u64,
    /// BN `PAID_PER_MIN`, for the refund of a stop.
    pub paid_per_min: u32,
}

impl CookerJob {
    /// The energy that a stop at the clock `now` pays back.
    fn refund(&self, now: u64) -> u64 {
        // BN counts whole turns.
        let left = (self.finishes_at / SECOND).saturating_sub(now / SECOND);
        left.saturating_mul(u64::from(self.paid_per_min)) / 60
    }
}

/// The jobs of all cookers, sorted by `(zone, at.y, at.x)`.
#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::world) struct Cookers {
    jobs: Vec<CookerJob>,
}

fn order_key(job: &CookerJob) -> (&str, u16, u16) {
    (&job.zone, job.at.y, job.at.x)
}

impl Subsystem for Cookers {
    fn wave() -> u16 {
        gates::ITEMS_FURNACES_COOKER
    }

    fn pass(world: &mut World<'_>, _start: u64) {
        let zone = world.active_zone();
        let lost = |job: &CookerJob| job.zone == zone && !stands(world, job);
        if !world
            .features
            .cookers
            .as_deref()
            .is_some_and(|state| state.jobs.iter().any(lost))
        {
            return;
        }
        let zone = zone.to_owned();
        let mut state = world.features.cookers.take().expect("checked above");
        state
            .jobs
            .retain(|job| job.zone != zone || stands(world, job));
        world.features.cookers = (!state.jobs.is_empty()).then_some(state);
    }

    fn validate(&self, world: &World<'_>, _: &World<'_>) -> Result<()> {
        ensure!(!self.jobs.is_empty(), "empty cooker state");
        for job in &self.jobs {
            ensure!(
                !job.zone.is_empty()
                    && (job.zone != world.active_zone() || world.map().at(job.at).is_some())
                    && MODELS.iter().any(|m| m.furniture == job.furniture)
                    && !job.recipe.is_empty()
                    && world.map().catalog().item_kind(&job.result).is_some()
                    && job.count > 0
                    && job.started_at <= world.elapsed_moves
                    && job.started_at <= job.finishes_at,
                "invalid cooker job"
            );
        }
        ensure!(
            self.jobs
                .windows(2)
                .all(|w| order_key(&w[0]) < order_key(&w[1])),
            "unsorted or duplicate cooker jobs"
        );
        Ok(())
    }
}

impl World<'_> {
    /// BN moves the variables of furniture with it, so a dragged cooker keeps
    /// its job.
    pub(in crate::world) fn carry_cooker(&mut self, from: Point, to: Point) {
        let zone = self.active_zone().to_owned();
        self.carry_cooker_across((&zone, from), (&zone, to));
    }

    /// The same between two visited areas.
    pub(in crate::world) fn carry_cooker_across(
        &mut self,
        (zone, from): (&str, Point),
        (next, to): (&str, Point),
    ) {
        let Some(state) = self.features.cookers.as_deref_mut() else {
            return;
        };
        for job in &mut state.jobs {
            if job.zone == zone && job.at == from {
                job.zone = next.to_owned();
                job.at = to;
            }
        }
        state.jobs.sort_by(|a, b| order_key(a).cmp(&order_key(b)));
    }
}

impl World<'_> {
    /// Go on with what BN was cooking, from the variables of the furniture.
    /// `turn` is BN's clock at the import.
    pub(in crate::world) fn install_native_cooking<'v>(
        &mut self,
        turn: u32,
        vars: impl Fn([i32; 3]) -> Option<&'v std::collections::BTreeMap<String, String>>,
    ) {
        if self.settlement.is_none() || !self.in_wave(gates::ITEMS_FURNACES_COOKER) {
            return;
        }
        let mut jobs = Vec::new();
        for zone in self.visited_zones() {
            let Some(map) = self.zone_map(zone) else {
                continue;
            };
            for y in 0..map.height() {
                for x in 0..map.width() {
                    let at = Point { x, y };
                    let Some(furniture) = map.at(at).and_then(|c| c.furniture) else {
                        continue;
                    };
                    let Some(vars) = MODELS
                        .iter()
                        .any(|m| m.furniture == furniture.id)
                        .then(|| map.absolute_position(at).and_then(&vars))
                        .flatten()
                        .filter(|v| v.get("ACTIVE").is_some_and(|a| a == "true"))
                    else {
                        continue;
                    };
                    let number =
                        |key: &str| vars.get(key)?.parse::<f64>().ok().filter(|v| v.is_finite());
                    let (Some(recipe), Some(result), Some(start), Some(cook), Some(count)) = (
                        vars.get("RECIPE"),
                        vars.get("RESULT"),
                        number("STARTTIME"),
                        number("COOKTIME"),
                        number("BATCHCOUNT"),
                    ) else {
                        continue;
                    };
                    if recipe.is_empty() || map.catalog().item_kind(result).is_none() || count < 1.0
                    {
                        continue;
                    }
                    let left = (start + cook - f64::from(turn))
                        .clamp(0.0, (u64::MAX / SECOND) as f64)
                        as u64;
                    jobs.push(CookerJob {
                        zone: zone.to_owned(),
                        at,
                        furniture: furniture.id.clone(),
                        recipe: recipe.clone(),
                        result: result.clone(),
                        count: count.min(f64::from(u16::MAX)) as u16,
                        started_at: 0,
                        finishes_at: left.saturating_mul(SECOND),
                        paid_per_min: number("PAID_PER_MIN")
                            .unwrap_or(0.0)
                            .clamp(0.0, f64::from(u32::MAX))
                            as u32,
                    });
                }
            }
        }
        if jobs.is_empty() {
            return;
        }
        jobs.sort_by(|a, b| order_key(a).cmp(&order_key(b)));
        self.features
            .cookers
            .get_or_insert_with(Default::default)
            .jobs = jobs;
    }
}

fn furniture_at<'a>(world: &World<'a>, at: Point) -> Option<&'a str> {
    Some(world.map().at(at)?.furniture?.id.as_str())
}

/// Whether the furniture of a job of the active zone is still there.
fn stands(world: &World<'_>, job: &CookerJob) -> bool {
    furniture_at(world, job.at) == Some(job.furniture.as_str())
}

/// The cooker on a square next to the survivor, in a game that has its rules.
fn model_near(world: &World<'_>, at: Point) -> Option<&'static Model> {
    let player = world.player();
    if !world.in_wave(gates::ITEMS_FURNACES_COOKER)
        || player.x.abs_diff(at.x).max(player.y.abs_diff(at.y)) > 1
    {
        return None;
    }
    let id = furniture_at(world, at)?;
    MODELS.iter().find(|m| m.furniture == id)
}

fn name_of(world: &World<'_>, item: &str) -> String {
    world
        .map()
        .catalog()
        .item_definition(item)
        .map_or_else(|| item.to_owned(), |def| def.name.clone())
}

fn no_cooker() -> Words {
    Words::new("멀티쿠커가 없습니다.", "No multi cooker there.")
}

fn low_battery() -> Words {
    Words::new("배터리가 부족합니다.", "Batteries are low.")
}

fn no_recipe() -> Words {
    Words::new(
        "여기서 만들 수 없는 요리입니다.",
        "This cannot be cooked here.",
    )
}

/// What a start takes: the job and the components that pay for it.
struct Start {
    job: CookerJob,
    charges: u32,
    usage: Consumption,
}

impl World<'_> {
    /// The job of the cooker on this square of the active zone, if any.
    pub fn cooker_job(&self, at: Point) -> Option<&CookerJob> {
        let zone = self.active_zone();
        self.features
            .cookers
            .as_deref()?
            .jobs
            .iter()
            .find(|job| job.zone == zone && job.at == at && stands(self, job))
    }

    /// BN `get_learned_recipes`: recipes that the survivor knows by heart.
    fn memorized(&self, recipe: &Recipe, told: &BTreeSet<String>) -> bool {
        told.contains(&recipe.id)
            || self.learned_from_npcs(&recipe.id)
            || recipe.grown_into(|skill| self.skill(skill))
    }

    /// All recipes that the survivor knows by heart.
    pub(in crate::world) fn recipes_by_heart(&self) -> Result<Vec<&Recipe>> {
        let told = self.told_recipes();
        let recipes = self.map().catalog().recipe_catalog()?;
        let all = recipes.recipes.values();
        Ok(all.filter(|r| self.memorized(r, &told)).collect())
    }

    fn cooker_menu<'r>(&self, recipes: &'r RecipeCatalog, model: &Model) -> Vec<&'r Recipe> {
        let told = self.told_recipes();
        recipes
            .recipes
            .values()
            .filter(|r| model.takes(r) && self.memorized(r, &told))
            .collect()
    }

    fn cooker_start(&self, at: Point, id: &str, batch: u64) -> Result<Start, Words> {
        let model = model_near(self, at).ok_or_else(no_cooker)?;
        if self.cooker_job(at).is_some() {
            return Err(Words::new("이미 작동 중입니다.", "Already cooking."));
        }
        let stored = self.grid_store(at).map_or(0, |(_, kj)| kj);
        if stored < model.charge_start {
            return Err(low_battery());
        }
        let data = self.map().catalog();
        let recipes = data.recipe_catalog().map_err(|_| no_recipe())?;
        let recipe = recipes
            .get(id)
            .filter(|r| model.takes(r) && self.memorized(r, &self.told_recipes()))
            .ok_or_else(no_recipe)?;
        let batch = u16::try_from(batch)
            .ok()
            .filter(|&n| n > 0 && u64::from(n) <= MOST_BATCHES)
            .ok_or_else(no_recipe)?;
        let (seconds, charges) = model.cost(recipe, batch).map_err(|_| no_recipe())?;
        if stored < charges {
            return Err(Words::new(
                format!("전력이 {charges} 필요합니다. 지금은 {stored}입니다."),
                format!("It needs {charges} charges. There are {stored}."),
            ));
        }
        let count = recipe
            .makes_amount(data)
            .ok()
            .and_then(|n| n.checked_mul(u32::from(batch)))
            .and_then(|n| u16::try_from(n).ok())
            .ok_or_else(no_recipe)?;
        let usage = self
            .check_requirements(recipes, &recipe.requirements, batch)
            .map_err(|_| Words::new("재료나 도구가 부족합니다.", "Missing components or tools."))?;
        Ok(Start {
            job: CookerJob {
                zone: self.active_zone().to_owned(),
                at,
                furniture: model.furniture.to_owned(),
                recipe: recipe.id.clone(),
                result: recipe.result.clone(),
                count,
                started_at: self.elapsed_moves,
                finishes_at: self.elapsed_moves.saturating_add(seconds * SECOND),
                paid_per_min: model.charge_per_min,
            },
            charges: u32::try_from(charges).map_err(|_| low_battery())?,
            usage: Consumption {
                components: usage.components,
                ..Consumption::default()
            },
        })
    }

    fn run_cooker(&mut self, start: Start) {
        let Start {
            job,
            charges,
            usage,
        } = start;
        self.apply_consumption(&usage);
        self.draw_at(job.at, charges);
        let state = self.features.cookers.get_or_insert_with(Default::default);
        state
            .jobs
            .retain(|old| old.zone != job.zone || old.at != job.at);
        state.jobs.push(job);
        state.jobs.sort_by(|a, b| order_key(a).cmp(&order_key(b)));
    }

    fn end_cooker(&mut self, at: Point) {
        let zone = self.active_zone().to_owned();
        let Some(mut state) = self.features.cookers.take() else {
            return;
        };
        state.jobs.retain(|job| job.zone != zone || job.at != at);
        self.features.cookers = (!state.jobs.is_empty()).then_some(state);
    }

    /// The running job of this square, if `done` matches its state.
    fn cooker_in(&self, at: Point, done: bool) -> Result<&CookerJob, Words> {
        model_near(self, at).ok_or_else(no_cooker)?;
        self.cooker_job(at)
            .filter(|job| (self.elapsed_moves >= job.finishes_at) == done)
            .ok_or_else(|| {
                if done {
                    Words::new("아직 조리 중입니다.", "It is still cooking.")
                } else {
                    Words::new("조리 중이 아닙니다.", "It is not cooking.")
                }
            })
    }

    /// Put the product in the pack, or a liquid into vessels in reach. A
    /// refusal keeps the job.
    fn take_cooked(&mut self, at: Point) -> Result<Words> {
        let job = self.cooker_job(at).context("no cooker job")?.clone();
        let name = name_of(self, &job.result);
        let mut next = self.clone();
        let player = next.player();
        let mut made = Vec::new();
        if next
            .make_product(&job.result, u32::from(job.count), player, None, &mut made)
            .is_err()
        {
            return Ok(Words::new(
                format!("{name}을(를) 담을 용기가 없습니다."),
                format!("You have no suitable container for the {name}."),
            ));
        }
        let liquid = next
            .map()
            .catalog()
            .item_definition(&job.result)
            .is_some_and(|def| def.liquid);
        if !liquid {
            for id in made {
                // What cannot be carried stays at the feet.
                next.pickup(id);
            }
        }
        next.end_cooker(at);
        *self = next;
        Ok(Words::new(
            format!("멀티쿠커에서 {name}을(를) 꺼냈습니다."),
            format!("You got the {name} from the multi cooker."),
        ))
    }
}

fn square(order: &Order) -> Result<Point, Words> {
    match order.target {
        Target::Square(at) => Ok(at),
        _ => Err(no_cooker()),
    }
}

fn batches(order: &Order) -> u64 {
    match order.answer {
        Answer::Amount(n) => n,
        _ => 1,
    }
}

fn said(words: Words) -> Finish {
    Finish {
        said: vec![words],
        next: None,
    }
}

fn check_order(order: &Order) -> bool {
    matches!(order.target, Target::Square(_))
}

/// Choose a dish and a number of batches. The cooker then runs by itself.
pub(in crate::world) const START: Job = Job {
    id: "multicooker_start",
    wave: gates::ITEMS_FURNACES_COOKER,
    name: ("조리 시작", "Start cooking"),
    interruption: Interruption::Restart,
    choices: |world, _, target| {
        let &Target::Square(at) = target else {
            return Vec::new();
        };
        let Some(model) = model_near(world, at).filter(|_| world.cooker_job(at).is_none()) else {
            return Vec::new();
        };
        let Ok(recipes) = world.map().catalog().recipe_catalog() else {
            return Vec::new();
        };
        world
            .cooker_menu(recipes, model)
            .into_iter()
            .filter_map(|recipe| {
                let (_, charges) = model.cost(recipe, 1).ok()?;
                let name = name_of(world, &recipe.result);
                Some(Choice {
                    pick: recipe.id.clone(),
                    label: Some(Words::new(
                        format!("{name} (전력 {charges})"),
                        format!("{name} ({charges} charges)"),
                    )),
                    ask: Ask::Amount { most: MOST_BATCHES },
                })
            })
            .collect()
    },
    plan: |world, order| {
        let at = square(order)?;
        let start = world.cooker_start(at, &order.pick, batches(order))?;
        let minutes = (start.job.finishes_at - start.job.started_at).div_ceil(60 * SECOND);
        Ok(Plan {
            moves: 0,
            note: Some(Words::new(
                format!("전력 {}, 약 {minutes}분", start.charges),
                format!("{} charges, about {minutes} min", start.charges),
            )),
        })
    },
    check: |_, work| {
        ensure!(
            check_order(&work.order)
                && !work.order.pick.is_empty()
                && matches!(
                    work.order.answer,
                    Answer::None | Answer::Amount(1..=MOST_BATCHES)
                ),
            "invalid multicooker_start work"
        );
        Ok(())
    },
    finish: |world, work| {
        let order = &work.order;
        let start =
            square(order).and_then(|at| world.cooker_start(at, &order.pick, batches(order)));
        Ok(said(match start {
            Ok(start) => {
                world.run_cooker(start);
                Words::new(
                    "멀티쿠커가 돌기 시작합니다.",
                    "The multi cooker begins to hum.",
                )
            }
            Err(words) => words,
        }))
    },
    ..Job::PLAIN
};

/// Stop a running job. The energy for the time left goes back to the grid.
pub(in crate::world) const STOP: Job = Job {
    id: "multicooker_stop",
    wave: gates::ITEMS_FURNACES_COOKER,
    name: ("조리 중지", "Stop cooking"),
    interruption: Interruption::Restart,
    choices: |world, _, target| match *target {
        Target::Square(at) if world.cooker_in(at, false).is_ok() => vec![Choice::default()],
        _ => Vec::new(),
    },
    plan: |world, order| {
        let job = world.cooker_in(square(order)?, false)?;
        let back = job.refund(world.elapsed_moves);
        Ok(Plan {
            moves: 0,
            note: Some(Words::new(
                format!("재료는 버려집니다. 전력 {back} 반환"),
                format!("Components are lost. {back} charges back"),
            )),
        })
    },
    check: |_, work| {
        ensure!(
            check_order(&work.order) && work.order.answer == Answer::None,
            "invalid multicooker_stop work"
        );
        Ok(())
    },
    finish: |world, work| {
        let at = square(&work.order);
        let job =
            at.and_then(|at| Ok((at, world.cooker_in(at, false)?.refund(world.elapsed_moves))));
        Ok(said(match job {
            Ok((at, back)) => {
                world.charge_at(at, back);
                world.end_cooker(at);
                Words::new("조리를 멈췄습니다.", "You stop the multi cooker.")
            }
            Err(words) => words,
        }))
    },
    ..Job::PLAIN
};

/// Take the product of a finished job.
pub(in crate::world) const TAKE: Job = Job {
    id: "multicooker_take",
    wave: gates::ITEMS_FURNACES_COOKER,
    name: ("요리 꺼내기", "Remove product"),
    interruption: Interruption::Restart,
    choices: |world, _, target| {
        let &Target::Square(at) = target else {
            return Vec::new();
        };
        world
            .cooker_in(at, true)
            .map(|job| Choice {
                label: Some(Words::new(
                    name_of(world, &job.result),
                    name_of(world, &job.result),
                )),
                ..Choice::default()
            })
            .into_iter()
            .collect()
    },
    plan: |world, order| {
        world.cooker_in(square(order)?, true)?;
        Ok(Plan {
            moves: 0,
            note: None,
        })
    },
    check: |_, work| {
        ensure!(
            check_order(&work.order) && work.order.answer == Answer::None,
            "invalid multicooker_take work"
        );
        Ok(())
    },
    finish: |world, work| {
        let at = square(&work.order);
        let ready = at.and_then(|at| {
            world.cooker_in(at, true)?;
            Ok(at)
        });
        Ok(said(match ready {
            Ok(at) => world.take_cooked(at)?,
            Err(words) => words,
        }))
    },
    ..Job::PLAIN
};

#[cfg(test)]
mod tests;
