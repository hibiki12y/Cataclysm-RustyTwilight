//! The meal of the survivor: it collects what the rules of `diet` ask about
//! the eater and the food, and applies what follows. Medicine, fungicide and
//! antifungal powder keep their own paths.

use std::collections::BTreeSet;

use super::{
    diet::{self, Cold, Dish, Eater, MealRefusal, MealWarning, Room, Taste},
    gates, Serving, World,
};
use crate::{character::MoraleGain, FoodStats, Freshness, Item, Needs};

/// What one serving would do. A client shows it, and asks before it eats if
/// there are warnings.
#[derive(Clone, Debug, Eq, PartialEq, serde::Serialize)]
pub struct MealPreview {
    pub refusal: Option<MealRefusal>,
    pub warnings: Vec<MealWarning>,
    pub taste: Taste,
    /// Meals of this type in the last two days, which make it boring.
    pub eaten: usize,
    /// Recent meals took away all of a taste that was good.
    pub boring: bool,
    /// The energy that the eater gets.
    pub kcal: i32,
    /// What rot takes from the health target, 0 or less.
    pub health: i32,
    /// Shortest and longest food poisoning in seconds.
    pub poison_seconds: Option<[u32; 2]>,
    /// What the taste blocker would pay.
    pub power_spent_j: u64,
    /// The mood after the meal.
    pub morale: Option<i16>,
}

/// BN `mod_healthy_mod`: the loss lowers the value that health follows. A
/// game without that value takes it from health itself.
fn lose_health(needs: &mut Needs, change: i32) {
    if let Some(state) = &mut needs.effect_symptoms {
        state.health_target = i32::from(state.health_target)
            .saturating_add(change)
            .clamp(-200, 200) as i16;
    } else {
        needs.medication(change, 0);
    }
}

/// What a meal does to the mood, decided while the food is still there.
pub(in crate::world) struct Plan {
    item: String,
    gains: Vec<MoraleGain<'static>>,
    power_j: u64,
}

impl World<'_> {
    /// The clock of the meal record, in seconds.
    pub(super) fn diet_clock(&self) -> i64 {
        i64::try_from(self.elapsed_moves / 100).unwrap_or(i64::MAX)
    }

    /// Whether the diet rules cover this item: food and drink, not medicine.
    pub(in crate::world) fn diet_applies(&self, kind: Item) -> bool {
        self.in_wave(gates::SM_DIET)
            && !self.fungicide(kind)
            && !self.antifungal(kind)
            && (self.map.catalog().food_stats(kind).is_some() || self.wild_food(kind).is_some())
    }

    /// BN refuses an INEDIBLE item only if it is for animals that the eater
    /// is not. The others can be eaten.
    pub(super) fn wild_food(&self, kind: Item) -> Option<FoodStats> {
        let def = self.item_definition(kind)?;
        let details = self.map.catalog().food_details(kind)?;
        let animals = [
            ("CATTLE", "THRESH_CATTLE"),
            ("FELINE", "THRESH_FELINE"),
            ("LUPINE", "THRESH_LUPINE"),
            ("BIRD", "THRESH_BIRD"),
        ];
        (def.flags.contains("INEDIBLE")
            && !def.flags.contains("NO_INGEST")
            && matches!(details.category.as_str(), "FOOD" | "DRINK")
            && animals.iter().all(|&(flag, threshold)| {
                !def.flags.contains(flag) || self.has_mutation(threshold)
            }))
        .then_some(details.serving)
    }

    fn food_poison_immune(&self) -> bool {
        self.mutations().any(|m| m.food_poison_immune)
            || self.installed_bionics().any(|(b, _)| b.food_poison_immune)
    }

    fn with_eater<R>(&self, ask: impl FnOnce(&Eater<'_>) -> R) -> R {
        let has = |id: &str| self.has_mutation(id);
        let diets = self
            .mutations()
            .map(|m| m.diet)
            .chain(self.installed_bionics().map(|(b, _)| b.diet));
        let diet = diets.fold(Default::default(), crate::catalog::DietTraits::join);
        ask(&Eater {
            has: &has,
            limits: self
                .mutations()
                .map(|m| &m.traits.can_only_eat)
                .filter(|limit: &&BTreeSet<String>| !limit.is_empty())
                .collect(),
            eat_rotten: diet.eat_rotten,
            rotten_tastes_good: diet.rotten_tastes_good,
            only_eat_rotten: diet.only_rotten,
            poison_immune: self.food_poison_immune(),
            cannibal: self
                .mutations()
                .any(|m| m.traits.flags.contains("CANNIBAL")),
            food_fun: (diet.fun_add as f32, diet.fun_mul as f32),
            bionic_digestion: self.has_bionic("bio_digestion"),
            under_water: self.oxygen().is_some(),
            lactaid: self.in_wave(gates::SM_DRUGS) && self.native_modifier_active("lactaid"),
            bear: self.mutation_scores().get("URSINE").copied().unwrap_or(0),
            threshold: self.mutations().any(|m| m.threshold),
        })
    }

    /// BN looks at the place that the food lies in. Carried or heated food is warm.
    fn meal_cold(&self, item: Option<u64>) -> Cold {
        let Some(position) = item
            .and_then(|id| self.instance(self.nested_root(id)))
            .and_then(|it| it.position)
        else {
            return Cold::No;
        };
        // Not food_temperature_at: it asks the weather, and BN does not.
        let Some(cell) = self.map.at(position) else {
            return Cold::No;
        };
        let furniture = |flag| cell.furniture.is_some_and(|f| f.flags.contains(flag));
        if cell.terrain.id == "t_rootcellar" {
            Cold::Chilled
        } else if furniture("FREEZER") {
            Cold::Frozen
        } else if furniture("FRIDGE") {
            Cold::Chilled
        } else {
            Cold::No
        }
    }

    /// None for what the diet rules do not cover.
    fn judge<R>(
        &self,
        serving: &Serving,
        ask: impl FnOnce(&Dish<'_>, &Eater<'_>) -> R,
    ) -> Option<R> {
        if !self.diet_applies(serving.kind) {
            return None;
        }
        let data = self.map.catalog();
        let def = self.item_definition(serving.kind)?;
        let shelf = serving.stats.spoils_seconds;
        let dish = Dish {
            item: self.item_id(serving.kind),
            flags: &def.flags,
            details: data.food_details(serving.kind)?,
            cooked_fun: serving.item.and_then(|id| self.cooked_food_fun(id)),
            stats: serving.stats,
            rot: if shelf == 0 {
                0.0
            } else {
                serving.age_seconds as f64 / shelf as f64
            },
            rotten: serving.freshness == Freshness::Rotten,
            cold: self.meal_cold(serving.item),
        };
        Some(self.with_eater(|eater| ask(&dish, eater)))
    }

    pub(super) fn diet_refusal(&self, serving: &Serving) -> Option<MealRefusal> {
        self.judge(serving, diet::refusal).flatten()
    }

    pub(in crate::world) fn diet_warnings(&self, serving: &Serving) -> Vec<MealWarning> {
        let Some(needs) = self.needs() else {
            return Vec::new();
        };
        let room = Room {
            kcal: needs.healthy_kcal - needs.stored_kcal - needs.stomach_kcal,
            thirst: needs.thirst,
        };
        self.judge(serving, |dish, eater| {
            let mut warnings = diet::warnings(dish, eater, room);
            warnings.extend(self.food_action_warning(serving.kind));
            warnings
        })
        .unwrap_or_default()
    }

    /// The numbers that the body takes from the serving.
    pub(in crate::world) fn diet_serving(&self, mut serving: Serving) -> Serving {
        if let Some(kcal) = self.judge(&serving, diet::calories) {
            serving.stats.kcal = kcal;
            serving.stats.raw = false;
            if self.has_mutation("PROJUNK2") {
                serving.stats.healthy = serving.stats.healthy.max(0);
            }
        }
        serving
    }

    /// BN never makes a gourmand bloated, and drink alone does not bloat
    /// with NO_THIRST.
    pub(super) fn diet_no_bloat(&self, serving: &Serving, needs: &Needs) -> bool {
        if !self.diet_applies(serving.kind) {
            return false;
        }
        let tapeworm = needs.infestation.map_or(needs.parasites, |i| i.tapeworm);
        let kcal = serving.stats.kcal / if tapeworm { 2 } else { 1 };
        let overfull =
            needs.stomach_kcal.saturating_add(kcal) > needs.healthy_kcal - needs.stored_kcal;
        self.has_mutation("GOURMAND") || self.has_mutation("NO_THIRST") && !overfull
    }

    /// Food that turned takes health from one who cannot eat it, and tells
    /// whether it poisons and how long at most.
    fn rot_harm(&self, serving: &Serving) -> (i32, Option<(u32, u32)>) {
        // The serving holds the eaten energy. BN takes health by the type's.
        let Some(template) = self
            .map
            .catalog()
            .food_details(serving.kind)
            .map(|d| d.serving.kcal)
        else {
            return (0, None);
        };
        self.judge(serving, |dish, eater| {
            if !dish.rotten || eater.eat_rotten {
                return (0, None);
            }
            let poison = (!eater.poison_immune).then(|| {
                let range = diet::poison_seconds(serving.stats.kcal);
                (*range.start(), *range.end())
            });
            (diet::health_loss(template, dish.rot), poison)
        })
        .unwrap_or((0, None))
    }

    pub(super) fn apply_rot(&mut self, serving: &Serving) {
        let (health, poison) = self.rot_harm(serving);
        if let Some(needs) = &mut self.needs {
            if let Some((short, long)) = poison {
                needs.poison_by_food(short, long);
            }
            lose_health(needs, health);
        }
    }

    pub(super) fn preview_rot(&self, serving: &Serving, needs: &mut Needs) {
        lose_health(needs, self.rot_harm(serving).0);
    }

    pub(super) fn diet_moves(&self, kind: Item, moves: u32) -> u32 {
        if !self.diet_applies(kind) {
            return moves;
        }
        let drink = self.serving_stats(kind, true).is_some_and(|s| s.drink);
        diet::meal_moves(&|id| self.has_mutation(id), drink, moves)
    }

    /// Warm `EATEN_HOT` food if a heater is in reach.
    fn warm_meal(&mut self) -> bool {
        if !self.in_wave(gates::ITEMS_FOOD_HEATING) {
            return false;
        }
        let Some(heater) = self.find_food_heater(true) else {
            return false;
        };
        self.consume_food_heater(heater);
        true
    }

    fn eaten_lately(&self, kind: Item) -> usize {
        let item = self.item_id(kind);
        let now = self.diet_clock();
        self.features
            .diet
            .as_ref()
            .map_or(0, |record| record.count(item, now))
    }

    /// The mood of a meal, and the power that the taste blocker pays instead
    /// of the bad taste. BN asks for more power than it takes.
    fn plan(&self, serving: &Serving, warm: bool) -> Option<(Taste, Plan)> {
        let eaten = self.eaten_lately(serving.kind);
        self.judge(serving, |dish, eater| {
            let mut taste = diet::taste(dish, eater, eaten);
            let shown = taste;
            let cost = u64::from(taste.fun.min(0).unsigned_abs()) * 1000;
            let pays =
                cost > 0 && self.bionic_active("bio_taste_blocker") && self.bionic_power_j() > cost;
            if pays {
                taste.fun = 0;
            }
            let plan = Plan {
                item: dish.item.to_owned(),
                gains: diet::moods(dish, eater, taste, warm),
                power_j: if pays { cost } else { 0 },
            };
            (shown, plan)
        })
    }

    pub(in crate::world) fn meal_plan(&mut self, serving: &Serving) -> Option<Plan> {
        if !self.diet_applies(serving.kind) {
            return None;
        }
        let warm = self
            .item_definition(serving.kind)
            .is_some_and(|d| d.flags.contains("EATEN_HOT"))
            && self.warm_meal();
        self.plan(serving, warm).map(|(_, plan)| plan)
    }

    /// Mood, power and the record. The body took the meal already.
    pub(in crate::world) fn finish_meal(&mut self, plan: Option<Plan>) {
        let Some(plan) = plan else {
            return;
        };
        if plan.power_j > 0 {
            self.change_implant_power(-(plan.power_j as i64));
        }
        if let Some(training) = &mut self.training {
            let data = self.map.catalog();
            for gain in &plan.gains {
                if data.morale_type(gain.kind).is_some() {
                    training.add_morale(gain);
                }
            }
        }
        let now = self.diet_clock();
        self.features
            .diet
            .get_or_insert_with(Default::default)
            .push(&plan.item, now);
    }

    /// Milk and the water of a tap or a pond are not asked about here. The
    /// row or the menu of the water already says that it is not clean, so only
    /// that and a full body allow the drink in spite of a warning.
    pub(in crate::world) fn diet_drinks_unasked(&self, serving: &Serving) -> bool {
        self.diet_warnings(serving)
            .iter()
            .all(|&w| matches!(w, MealWarning::Full | MealWarning::Unclean))
    }

    /// The taste of the serving if it was not eaten lately.
    fn fresh_taste(&self, serving: &Serving) -> Option<i32> {
        self.judge(serving, |dish, eater| diet::taste(dish, eater, 0).fun)
    }

    /// What eating the food or drink `id` would do. None for medicine, for
    /// other items and in a game without the diet rules.
    pub fn meal_preview(&self, id: u64) -> Option<MealPreview> {
        let food = self.food(id)?;
        let serving = Serving {
            item: Some(self.food_target_id(id, &food)),
            kind: food.kind,
            stats: food.stats,
            freshness: food.freshness,
            age_seconds: food.age_seconds,
            poison: 0,
            marks: Default::default(),
        };
        let (taste, plan) = self.plan(&serving, false)?;
        let eaten_serving = self.diet_serving(serving);
        let (health, poison) = self.rot_harm(&eaten_serving);
        let morale = self.training().map(|training| {
            let mut next = training.clone();
            for gain in &plan.gains {
                if self.map.catalog().morale_type(gain.kind).is_some() {
                    next.add_morale(gain);
                }
            }
            next.effective_morale()
        });
        Some(MealPreview {
            refusal: self.diet_refusal(&serving),
            warnings: self.diet_warnings(&serving),
            taste,
            eaten: self.eaten_lately(food.kind),
            boring: taste.fun == 0 && self.fresh_taste(&serving).is_some_and(|fun| fun > 0),
            kcal: eaten_serving.stats.kcal,
            health,
            poison_seconds: poison.map(|(short, long)| [short, long]),
            power_spent_j: plan.power_j,
            morale,
        })
    }
}

impl World<'_> {
    /// BN `will_eat` for a resident: whether one refuses this serving. `has`
    /// and `traits` are the mutations of the resident. `room` is the energy
    /// and thirst that the body still takes.
    pub(in crate::world) fn diet_refuses(
        &self,
        serving: &Serving,
        traits: &[&crate::Mutation],
        room: (i32, i32),
    ) -> bool {
        let data = self.map.catalog();
        let (Some(def), Some(details)) = (
            self.item_definition(serving.kind),
            data.food_details(serving.kind),
        ) else {
            return true;
        };
        let shelf = serving.stats.spoils_seconds;
        let dish = Dish {
            item: self.item_id(serving.kind),
            flags: &def.flags,
            details,
            cooked_fun: None,
            stats: serving.stats,
            rot: if shelf == 0 {
                0.0
            } else {
                serving.age_seconds as f64 / shelf as f64
            },
            rotten: serving.freshness == Freshness::Rotten,
            cold: Cold::No,
        };
        let has = |id: &str| traits.iter().any(|m| m.id == id);
        let diet = traits
            .iter()
            .map(|m| m.diet)
            .fold(Default::default(), crate::catalog::DietTraits::join);
        let eater = Eater {
            has: &has,
            limits: traits
                .iter()
                .map(|m| &m.traits.can_only_eat)
                .filter(|limit: &&BTreeSet<String>| !limit.is_empty())
                .collect(),
            eat_rotten: diet.eat_rotten,
            rotten_tastes_good: diet.rotten_tastes_good,
            only_eat_rotten: diet.only_rotten,
            poison_immune: false,
            cannibal: traits.iter().any(|m| m.traits.flags.contains("CANNIBAL")),
            food_fun: (diet.fun_add as f32, diet.fun_mul as f32),
            bionic_digestion: false,
            under_water: false,
            lactaid: false,
            bear: 0,
            threshold: false,
        };
        let room = Room {
            kcal: room.0,
            thirst: room.1,
        };
        diet::refusal(&dish, &eater).is_some() || !diet::warnings(&dish, &eater, room).is_empty()
    }
}
