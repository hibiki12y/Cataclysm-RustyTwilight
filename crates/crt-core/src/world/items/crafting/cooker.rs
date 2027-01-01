//! The portable multi cooker, BN `multicooker_iuse`. The job lives in the
//! variables of the item, with the names of BN where it has them.
//!
//! BN takes the charge of each minute as it passes and gives up without one.
//! Here the same charges are due when the survivor stops the job or takes the
//! dish; without them the components come back, as in BN.

use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};

use super::{Item, World};
use crate::{
    crafting::{Consumption, Recipe},
    world::{chase::gait::Retreat, gates, items::inherited, suffer::stream, Marks},
    MOVES_PER_TURN,
};

pub(in crate::world) const ACTION: &str = "multicooker";
const MINUTE: u64 = 60 * MOVES_PER_TURN as u64;
/// BN's batch menu runs from 1 to 50.
const MOST_BATCHES: u16 = 50;
/// Things that BN adds to the inventory while it looks for a dish.
const BUILT_IN: &[&str] = &["tongs", "toolset", "pot"];
const FOOD: &[&str] = &["CSC_FOOD_MEAT", "CSC_FOOD_VEGGI", "CSC_FOOD_PASTA"];

const RECIPE: &str = "RECIPE";
const RESULT: &str = "RESULT";
const COUNT: &str = "BATCHCOUNT";
/// Moves of the whole job.
const TIME: &str = "COOKTIME";
/// The clock at the start. BN counts the time down instead.
const START: &str = "COOK_START";
/// The age of the dish when it is ready, in seconds.
const AGE: &str = "COOK_AGE";
/// BN keeps the components inside the item.
const PARTS: &str = "COOK_PARTS";
const VARS: [&str; 7] = [RECIPE, RESULT, COUNT, TIME, START, AGE, PARTS];

/// The `use_action` of one cooker.
struct Model {
    item: &'static str,
    recipes: &'static [&'static str],
    to_start: u64,
    per_minute: u64,
    time_percent: u64,
}

const MODELS: &[Model] = &[
    Model {
        item: "multi_cooker",
        recipes: &[],
        to_start: 50,
        per_minute: 1,
        time_percent: 100,
    },
    Model {
        item: "multi_cooker_improved",
        recipes: &["water_clean"],
        to_start: 25,
        per_minute: 1,
        time_percent: 75,
    },
];

impl Model {
    fn takes(&self, recipe: &Recipe) -> bool {
        FOOD.contains(&recipe.subcategory.as_str()) || self.recipes.contains(&recipe.id.as_str())
    }

    fn moves(&self, recipe: &Recipe, batch: u16) -> Result<u64> {
        Ok(u64::from(recipe.batch_time(batch)?) * self.time_percent / 100)
    }

    fn charges(&self, moves: u64) -> u32 {
        let all = moves / MINUTE * self.per_minute + self.to_start;
        u32::try_from(all).unwrap_or(u32::MAX)
    }
}

/// What a cooker does now.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum CookerState {
    /// Whether it has the charge to start at all.
    Idle {
        ready: bool,
    },
    /// The dish and the seconds that are left.
    Cooking {
        result: Item,
        seconds: u64,
    },
    Done {
        result: Item,
    },
}

/// A row of the list of dishes or of batches.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CookerChoice {
    pub recipe: String,
    pub result: Item,
    pub charges: u32,
    /// Whether the components and tools are there.
    pub possible: bool,
}

/// What the survivor sees on the portable cooker's screen. Even a clear
/// screen costs the two seconds spent looking at it during a hallucination.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CookerVision {
    Gaze,
    Boiled,
    Joke,
    Poison,
    Argument,
    RunsAway,
    Surrounded,
    Clear,
}

/// How a request to the cooker ends.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CookerNote {
    Hums,
    NeedsCharges(u32),
    Stopped,
    /// The battery ran out while it was cooking.
    RanOut,
    Took(Item),
    NoVessel(Item),
}

/// A component inside the cooker.
#[derive(Serialize, Deserialize)]
struct Held {
    kind: String,
    count: u32,
    age: u64,
    /// BN keeps the poison and the flags of each component. A job of an older
    /// save has none.
    #[serde(default, skip_serializing_if = "clean")]
    poison: i32,
    #[serde(default, skip_serializing_if = "Marks::is_none")]
    marks: Marks,
}

fn clean(poison: &i32) -> bool {
    *poison == 0
}

struct CookerJob {
    result: Item,
    name: String,
    count: u32,
    moves: u64,
    started: u64,
    age: u64,
}

impl CookerJob {
    fn left(&self, now: u64) -> u64 {
        (self.started + self.moves).saturating_sub(now)
    }

    /// Whole minutes that have to be paid.
    fn minutes(&self, now: u64) -> u64 {
        now.saturating_sub(self.started).min(self.moves) / MINUTE
    }
}

impl<'a> World<'a> {
    fn cooker_model(&self, item: u64) -> Result<&'static Model> {
        let used = self.tool_use(item, ACTION).context("no such cooker")?;
        let id = self.item_id(used.kind);
        let model = MODELS.iter().find(|m| m.item == id);
        model.context("an unknown cooker")
    }

    /// The tool list may check availability without paying time or rolling.
    pub fn sees_cooker_visions(&self, item: u64) -> bool {
        self.in_wave(gates::ITEMS_COOKER_VISIONS)
            && self.oxygen().is_none()
            && (self.native_modifier_active("hallu") || self.visuals_active())
            && self
                .instance(item)
                .and_then(|it| self.uses_of(it.kind))
                .is_some_and(|uses| {
                    uses.values()
                        .any(|a| matches!(a.rule, crate::UseRule::Multicooker { do_hallu: true }))
                })
    }

    /// BN multicooker_hallu precedes the battery check, including when
    /// returning to a running job. Only opening the tool rolls the effect.
    pub fn look_at_cooker(&mut self, item: u64) -> Result<Option<CookerVision>> {
        self.cooker_model(item)?;
        if !self.sees_cooker_visions(item) {
            return Ok(None);
        }
        let seed = self.environment.as_ref().map_or(0, |e| e.seed);
        let mut rolls = stream(
            seed ^ item.rotate_left(32),
            "multicooker",
            self.elapsed_moves,
        );
        let vision = match rolls.below(7) {
            0 => CookerVision::Gaze,
            1 => CookerVision::Boiled,
            2 => CookerVision::Joke,
            3 => CookerVision::Poison,
            4 => CookerVision::Argument,
            5 if rolls.below(5) == 0 => CookerVision::Surrounded,
            5 => CookerVision::RunsAway,
            _ => CookerVision::Clear,
        };
        let mut next = self.clone();
        if matches!(vision, CookerVision::Surrounded | CookerVision::RunsAway) {
            let mut sides = crate::Direction::ALL;
            let fleeing = vision == CookerVision::RunsAway;
            if fleeing {
                for i in (1..sides.len()).rev() {
                    sides.swap(i, rolls.below(i as u64 + 1) as usize);
                }
            }
            for side in sides {
                let Some(at) = next.player.neighbor(side) else {
                    continue;
                };
                let Ok(index) = next.spawn_hallucination("mon_hallu_multicooker", at) else {
                    continue;
                };
                if fleeing {
                    // As in ImportedGait, the run effect lasts through turn zero.
                    let turn = u64::from(MOVES_PER_TURN);
                    let until = (next.elapsed_moves / turn + 101) * turn;
                    next.zombies[index].timers.state.retreat = Some(Box::new(Retreat { until }));
                    break;
                }
            }
        }
        next.work(2 * MOVES_PER_TURN)?;
        *self = next;
        Ok(Some(vision))
    }

    fn cooker_work(&self, item: u64) -> Option<CookerJob> {
        let vars = &self.item_state(item)?.vars;
        let number = |key: &str| vars.get(key)?.parse::<u64>().ok();
        let name = vars.get(RESULT)?;
        Some(CookerJob {
            result: self.map().catalog().item_kind(name)?,
            name: name.clone(),
            count: u32::try_from(number(COUNT)?).ok().filter(|&n| n > 0)?,
            moves: number(TIME)?,
            started: number(START).unwrap_or(0),
            age: number(AGE).unwrap_or(0),
        })
    }

    pub fn cooker_state(&self, item: u64) -> Option<CookerState> {
        let model = self.cooker_model(item).ok()?;
        let Some(job) = self.cooker_work(item) else {
            let level = self.power(item).map_or(0, |(_, level)| level);
            let ready = u64::from(level) >= model.to_start;
            return Some(CookerState::Idle { ready });
        };
        let result = job.result;
        Some(match job.left(self.elapsed_moves) {
            0 => CookerState::Done { result },
            left => CookerState::Cooking {
                result,
                seconds: left.div_ceil(u64::from(MOVES_PER_TURN)),
            },
        })
    }

    /// The survivor with the pot and the tools of the cooker at hand.
    fn with_cooker_tools(&self) -> Result<World<'a>> {
        let mut next = self.clone();
        for id in BUILT_IN {
            let kind = self.map().catalog().item_kind(id);
            next.insert_items(kind.context("missing cooker tool")?, 1, None)?;
        }
        Ok(next)
    }

    fn cooker_usage(&self, cook: &World<'_>, recipe: &Recipe, batch: u16) -> Result<Consumption> {
        let recipes = self.map().catalog().recipe_catalog()?;
        let usage = cook.check_requirements(recipes, &recipe.requirements, batch)?;
        let own = |id: u64| id <= self.items.last_id;
        ensure!(
            usage.components.iter().all(|used| own(used.id)),
            "a part of the cooker is no component"
        );
        Ok(Consumption {
            components: usage.components,
            ..Consumption::default()
        })
    }

    /// The dishes that the survivor knows by heart and the cooker can make.
    pub fn cooker_dishes(&self, item: u64) -> Result<Vec<CookerChoice>> {
        let model = self.cooker_model(item)?;
        let data = self.map().catalog();
        let cook = self.with_cooker_tools()?;
        let known = self.recipes_by_heart()?;
        let known = known.into_iter().filter(|recipe| model.takes(recipe));
        let choice = |recipe: &Recipe| {
            Some(CookerChoice {
                recipe: recipe.id.clone(),
                result: data.item_kind(&recipe.result)?,
                charges: model.charges(model.moves(recipe, 1).ok()?),
                possible: self.cooker_usage(&cook, recipe, 1).is_ok(),
            })
        };
        Ok(known.filter_map(choice).collect())
    }

    /// The same dish from 1 to 50 times.
    pub fn cooker_batches(&self, item: u64, recipe: &str) -> Result<Vec<CookerChoice>> {
        let model = self.cooker_model(item)?;
        let data = self.map().catalog();
        let recipe = data.recipe_catalog()?.get(recipe).context("no recipe")?;
        let result = data.item_kind(&recipe.result).context("no such dish")?;
        let cook = self.with_cooker_tools()?;
        let mut possible = true;
        (1..=MOST_BATCHES)
            .map(|batch| {
                possible = possible && self.cooker_usage(&cook, recipe, batch).is_ok();
                Ok(CookerChoice {
                    recipe: recipe.id.clone(),
                    result,
                    charges: model.charges(model.moves(recipe, batch)?),
                    possible,
                })
            })
            .collect()
    }

    pub fn start_cooker(&mut self, item: u64, recipe: &str, batch: u16) -> Result<CookerNote> {
        let model = self.cooker_model(item)?;
        ensure!(self.cooker_work(item).is_none(), "the cooker is in use");
        ensure!((1..=MOST_BATCHES).contains(&batch), "invalid batch");
        let data = self.map().catalog();
        let known = self.recipes_by_heart()?;
        let recipe = known.into_iter().find(|r| r.id == recipe);
        let recipe = recipe.filter(|r| model.takes(r)).context("no such dish")?;
        let moves = model.moves(recipe, batch)?;
        let charges = model.charges(moves);
        let usage = self.cooker_usage(&self.with_cooker_tools()?, recipe, batch)?;
        let (holder, level) = self.power(item).context("no power")?;
        if level < charges {
            return Ok(CookerNote::NeedsCharges(charges));
        }
        let count = recipe.makes_amount(data)?.checked_mul(u32::from(batch));
        let count = count.context("too much food")?;
        let age = self.oldest_ingredient(&usage).age_for(data, &recipe.result);
        let hold = |used: &crate::crafting::Usage| {
            let id = used.holder.unwrap_or(used.id);
            let (poison, marks) = self.taint_of(id);
            Held {
                kind: used.kind.clone(),
                count: used.count,
                age: self.food(id).map_or(0, |food| food.age_seconds),
                poison,
                marks,
            }
        };
        let held: Vec<_> = usage.components.iter().map(hold).collect();
        let vars = [
            (RECIPE, recipe.id.clone()),
            (RESULT, recipe.result.clone()),
            (COUNT, count.to_string()),
            (TIME, moves.to_string()),
            (START, self.elapsed_moves.to_string()),
            (AGE, age.to_string()),
            (PARTS, serde_json::to_string(&held)?),
        ];
        let mut next = self.clone();
        ensure!(
            next.drain(holder, u32::try_from(model.to_start)?),
            "no power"
        );
        next.apply_consumption(&usage);
        let vars = vars.map(|(key, value)| (key.to_owned(), value));
        next.update_item_state(item, |state| state.vars.extend(vars))?;
        *self = next;
        Ok(CookerNote::Hums)
    }

    /// The components of the job.
    fn cooker_parts(&self, item: u64) -> Result<Vec<Held>> {
        let state = self.item_state(item);
        let held = state.and_then(|state| state.vars.get(PARTS));
        Ok(held.map_or(Ok(Vec::new()), |text| serde_json::from_str(text))?)
    }

    fn clear_cooker(&mut self, item: u64) -> Result<()> {
        self.update_item_state(item, |state| {
            state.vars.retain(|key, _| !VARS.contains(&key.as_str()));
        })
    }

    /// Pay for the minutes since the start. False without the charge.
    fn pay_cooker(&mut self, item: u64, job: &CookerJob) -> Result<bool> {
        let due = job.minutes(self.elapsed_moves) * self.cooker_model(item)?.per_minute;
        let due = u32::try_from(due)?;
        let holder = self.power(item).map(|(holder, _)| holder);
        Ok(due == 0 || holder.is_some_and(|holder| self.drain(holder, due)))
    }

    /// The components go to the ground. A liquid first fills the vessels in
    /// reach; the ground takes it when they have no room, as in BN.
    fn empty_cooker(&mut self, item: u64) -> Result<()> {
        let held = self.cooker_parts(item)?;
        self.clear_cooker(item)?;
        let here = self.player;
        for part in held {
            let kind = self.map().catalog().item_kind(&part.kind);
            let kind = kind.context("an unknown component")?;
            let (mut next, mut out) = (self.clone(), Vec::new());
            let laid =
                next.make_aged_product(&part.kind, part.count, here, None, part.age, &mut out);
            if laid.is_ok() {
                *self = next;
            } else if self.item_definition(kind).is_some_and(|def| def.liquid) {
                let age = i128::from(part.age) * i128::from(MOVES_PER_TURN);
                let born = i128::from(self.elapsed_moves) - age;
                out = self
                    .place_loose_liquid(here, kind, u16::try_from(part.count)?, Some(born))?
                    .collect();
            } else {
                laid?;
            }
            for id in out {
                self.set_taint(id, part.poison, part.marks)?;
            }
        }
        Ok(())
    }

    /// Stop the job before its end.
    pub fn stop_cooker(&mut self, item: u64) -> Result<CookerNote> {
        let job = self.cooker_work(item).context("nothing is cooking")?;
        ensure!(job.left(self.elapsed_moves) > 0, "the dish is ready");
        let mut next = self.clone();
        let paid = next.pay_cooker(item, &job)?;
        next.empty_cooker(item)?;
        *self = next;
        Ok(if paid {
            CookerNote::Stopped
        } else {
            CookerNote::RanOut
        })
    }

    /// Take the finished dish. A liquid needs a vessel in reach.
    pub fn take_from_cooker(&mut self, item: u64) -> Result<CookerNote> {
        let job = self.cooker_work(item).context("nothing is cooking")?;
        let now = self.elapsed_moves;
        ensure!(job.left(now) == 0, "the dish is not ready");
        let mut next = self.clone();
        if !next.pay_cooker(item, &job)? {
            next.empty_cooker(item)?;
            *self = next;
            return Ok(CookerNote::RanOut);
        }
        let stood = (now - job.started - job.moves) / u64::from(MOVES_PER_TURN);
        let (here, mut out) = (self.player, Vec::new());
        let age = job.age + stood;
        if next
            .make_aged_product(&job.name, job.count, here, None, age, &mut out)
            .is_err()
        {
            return Ok(CookerNote::NoVessel(job.result));
        }
        // BN's loop over the components at the end of the job.
        let data = self.map().catalog();
        let taint = |part: &Held| (part.poison, part.marks.with_type(data, &part.kind));
        let (poison, marks) = inherited(self.cooker_parts(item)?.iter().map(taint));
        for &id in &out {
            next.taint_food(id, poison, marks)?;
        }
        next.clear_cooker(item)?;
        if !self
            .item_definition(job.result)
            .is_some_and(|def| def.liquid)
        {
            for id in out {
                // What cannot be carried stays at the feet.
                next.pickup(id);
            }
        }
        *self = next;
        Ok(CookerNote::Took(job.result))
    }
}

#[cfg(test)]
mod tests;
