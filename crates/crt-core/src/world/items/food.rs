//! A meal consumes one charge of one physical pack. Water inside a
//! container has a separate identity, and the empty vessel remains.

use super::{Item, Outcome, World};
use crate::{world::consumption::Serving, FoodStats};
use serde::Serialize;
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Freshness {
    Stable,
    Fresh,
    Ordinary,
    GoingBad,
    Rotten,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct FoodState {
    pub id: u64,
    #[serde(skip)]
    pub kind: Item,
    pub portions: u16,
    pub age_seconds: u64,
    /// Time until a negative BN rot reaches zero at room temperature.
    #[serde(skip)]
    pub(super) freshness_bonus: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub temperature: Option<super::FoodTemperature>,
    pub freshness: Freshness,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub preserved: bool,
    pub stats: FoodStats,
}

/// Immediate cost of a dose, before the action advances the clock.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FungicideTaste {
    pub power_spent_j: u64,
    pub morale: i16,
}

enum TasteCost {
    Power(u64),
    Morale { penalty: u16, cap: u16 },
}

impl FoodState {
    pub fn remaining_seconds(&self) -> Option<u64> {
        if self.stats.spoils_seconds == 0 {
            return None;
        }
        let left = self
            .stats
            .spoils_seconds
            .saturating_sub(self.age_seconds)
            .saturating_add(self.freshness_bonus);
        match self.temperature {
            None => Some(left),
            Some(_) if left == 0 => Some(0),
            Some(t) if t.rot_per_hour == 0 => None,
            Some(t) => Some(
                (u128::from(left) * 3600 / u128::from(t.rot_per_hour)).min(u128::from(u64::MAX))
                    as u64,
            ),
        }
    }
}

impl World<'_> {
    /// Inspect a food pack, or the liquid in the selected vessel. At the
    /// reference temperature the elapsed seconds equal BN's accumulated rot.
    pub fn food(&self, id: u64) -> Option<FoodState> {
        self.needs()?;
        let item = self.instance(id)?;
        if self.antifungal(item.kind) || self.fungicide(item.kind) {
            let def = self.item_definition(item.kind)?;
            let portions = def.default_charges.max(1);
            return Some(FoodState {
                id,
                kind: item.kind,
                portions: self.items.portions.get(&id).copied().unwrap_or(portions),
                age_seconds: 0,
                freshness_bonus: 0,
                temperature: None,
                freshness: Freshness::Stable,
                preserved: false,
                stats: def.fungicide.map(|(stats, _)| stats).unwrap_or(FoodStats {
                    kcal: 0,
                    quench: 0,
                    portions,
                    spoils_seconds: 0,
                    healthy: 0,
                    stimulant: 0,
                    fatigue_mod: 0,
                    drink: false,
                    raw: false,
                    unsafe_to_eat: false,
                    parasites: 0,
                    contamination: 0,
                }),
            });
        }
        let (_, batch) = self.items.batch(id)?;
        self.food_in_batch(
            id,
            batch,
            |paused| self.food_temperature_at(self.active_zone(), batch.position, paused),
            true,
        )
    }

    pub(in crate::world) fn fungicide(&self, item: Item) -> bool {
        self.fungal_infections_enabled()
            && self
                .item_definition(item)
                .is_some_and(|d| d.fungicide.is_some())
    }

    pub(in crate::world) fn antifungal(&self, item: Item) -> bool {
        self.hazard_fields_enabled()
            && self
                .item_definition(item)
                .is_some_and(|d| d.use_actions.contains("ANTIFUNGAL"))
    }

    pub(in crate::world) fn food_for_npc(&self, id: u64) -> Option<FoodState> {
        let (_, batch) = self.items.batch(id)?;
        self.food_in_batch(
            id,
            batch,
            |paused| self.food_temperature_at(self.active_zone(), batch.position, paused),
            false,
        )
    }

    /// Evaluate liquid food state for a ground vessel in `zone` (active or
    /// parked), incorporating any deferred parked-zone rot delta.
    pub(in crate::world) fn ground_vessel_food(
        &self,
        zone: &str,
        id: u64,
        mut batch: super::Batch,
    ) -> Option<FoodState> {
        if zone != self.active_zone() {
            if let Some(clock) = &self.items.food_clock {
                batch.rot_delta += clock.pending(id);
            }
        }
        self.food_in_batch(
            id,
            batch,
            |paused| {
                if self.weather().is_some() {
                    self.food_temperature_at(zone, batch.position, paused)
                } else {
                    super::FoodStorage::Ambient.at(20., paused)
                }
            },
            false,
        )
    }

    pub(in crate::world) fn cargo_food(
        &self,
        id: u64,
        mut temperature: super::FoodTemperature,
    ) -> Option<FoodState> {
        let batch = *self.items.cargo.get(&id)?;
        self.food_in_batch(
            id,
            batch,
            |paused| {
                if paused {
                    temperature.rot_per_hour = 0;
                }
                temperature
            },
            false,
        )
    }

    fn food_in_batch(
        &self,
        id: u64,
        batch: super::Batch,
        temperature_at: impl FnOnce(bool) -> super::FoodTemperature,
        for_survivor: bool,
    ) -> Option<FoodState> {
        let (kind, child) = batch
            .contents
            .map_or((batch.kind, None), |l| (l.kind, Some(l)));
        let mut stats = self.serving_stats(kind, for_survivor)?;
        if for_survivor && stats.parasites > 0 && self.immune_to_food_parasites() {
            stats.parasites = 0;
        }
        let portions = child.map_or_else(
            || {
                self.items
                    .portions
                    .get(&id)
                    .copied()
                    .unwrap_or(stats.portions)
            },
            |l| l.charges,
        );
        let paused = batch.preserved(self);
        let clock = if paused { 0 } else { self.elapsed_moves };
        let rot = batch.food_rot(clock);
        let age_seconds = rot.max(0) as u64;
        let temperature = (self.food_temperature_enabled() && stats.spoils_seconds > 0)
            .then(|| temperature_at(paused));
        let shelf = stats.spoils_seconds;
        let freshness = if shelf == 0 {
            Freshness::Stable
        } else if age_seconds > shelf {
            Freshness::Rotten
        } else if u128::from(age_seconds) * 10 > u128::from(shelf) * 9 {
            Freshness::GoingBad
        } else if u128::from(age_seconds) * 10 < u128::from(shelf) {
            Freshness::Fresh
        } else {
            Freshness::Ordinary
        };
        Some(FoodState {
            id: child.map_or(id, |l| l.id),
            kind,
            portions,
            age_seconds,
            freshness_bonus: (-rot).max(0) as u64,
            temperature,
            freshness,
            preserved: paused,
            stats,
        })
    }

    pub fn consume_preview(&self, id: u64) -> Outcome {
        if self.needs().is_none() {
            return Outcome::Blocked;
        }
        let Some(item) = self.instance(id) else {
            return Outcome::Blocked;
        };
        if self.hp == 0
            || item.position.is_some_and(|p| !self.can_access_items(p))
            || !self.water_sources_enabled() && self.taint_of(id).0 > 0
        {
            return Outcome::Blocked;
        }
        let Some(food) = self.food(id) else {
            return Outcome::NotFood;
        };
        self.serving_preview(self.serving_of(id, food.kind, &food))
    }

    fn serving_of(&self, id: u64, kind: Item, food: &FoodState) -> Serving {
        Serving {
            item: Some(id),
            kind,
            stats: food.stats,
            freshness: food.freshness,
            age_seconds: food.age_seconds,
            poison: super::serving_poison(self.taint_of(id).0),
            marks: self.marks_of(id, kind),
        }
    }

    fn serving_preview(&self, serving: Serving) -> Outcome {
        self.refusal(&serving)
            .unwrap_or(Outcome::Consumed(serving.kind))
    }

    /// Immediate, deterministic effects of one serving. The action then rolls
    /// for infection and spends its time, which may cross a digestion tick.
    pub fn after_consuming(&self, id: u64) -> Option<crate::Needs> {
        let Outcome::Consumed(kind) = self.consume_preview(id) else {
            return None;
        };
        let mut needs = self.needs()?.clone();
        let food = self.food(id)?;
        let serving = self.diet_serving(self.serving_of(id, kind, &food));
        self.preview_before(&serving, &mut needs);
        if self.fungicide(kind) {
            self.absorb_fungicide(&mut needs, food.stats);
        } else {
            self.preview_digestion(&serving, &mut needs);
        }
        self.preview_after(&serving, &mut needs);
        Some(needs)
    }

    // Character::consume_med applies the chemical's health modifier and
    // stimulant even if the agricultural powder fails to cure infection.
    fn absorb_fungicide(&self, needs: &mut crate::Needs, stats: FoodStats) {
        let health = if self.has_mutation("PROJUNK2") {
            0
        } else {
            stats.healthy
        };
        if let Some(state) = &mut needs.effect_symptoms {
            state.health_target = i32::from(state.health_target)
                .saturating_add(health)
                .clamp(-200, 200) as i16;
            needs.medication(0, stats.stimulant);
        } else {
            needs.medication(health, stats.stimulant);
        }
    }

    fn fungicide_taste(&self, kind: Item) -> Option<TasteCost> {
        let (_, fun) = self.item_definition(kind)?.fungicide?;
        let fun = fun.saturating_add(self.implant_food_fun());
        if fun >= 0 || !self.fungal_infections_enabled() {
            return None;
        }
        let base = fun.unsigned_abs().min(90) as u16;
        let (penalty, cap) = if base > 1 && self.has_mutation("GOURMAND") {
            (base / 2, base)
        } else {
            (base, (base * 6).min(90))
        };
        let cost = u64::from(penalty) * 1000;
        if self.bionic_active("bio_taste_blocker") && self.bionic_power_j() > cost {
            Some(TasteCost::Power(cost))
        } else {
            Some(TasteCost::Morale { penalty, cap })
        }
    }

    /// Preview the same choice as consumption. Existing bad taste combines
    /// with the new dose, so subtracting the raw penalty would be misleading.
    pub fn fungicide_taste_preview(&self, id: u64) -> Option<FungicideTaste> {
        let item = self.instance(id)?;
        let cost = self.fungicide_taste(item.kind)?;
        if !matches!(self.consume_preview(id), Outcome::Consumed(_)) {
            return None;
        }
        let training = self.training()?;
        Some(match cost {
            TasteCost::Power(power_spent_j) => FungicideTaste {
                power_spent_j,
                morale: training.effective_morale(),
            },
            TasteCost::Morale { penalty, cap } => {
                let mut next = training.clone();
                next.taste_fungicide(penalty, cap);
                FungicideTaste {
                    power_spent_j: 0,
                    morale: next.effective_morale(),
                }
            }
        })
    }

    pub fn consume_cost(&self, id: u64) -> Option<u32> {
        let Outcome::Consumed(kind) = self.consume_preview(id) else {
            return None;
        };
        Some(self.elapsed_cost(self.consume_moves(kind)))
    }

    /// `consent` accepts the warnings of the meal.
    pub(in crate::world) fn consume_food(
        &mut self,
        id: u64,
        consent: bool,
    ) -> Result<Item, Outcome> {
        let result = self.consume_preview(id);
        let Outcome::Consumed(kind) = result else {
            return Err(result);
        };
        let food = self.food(id).expect("checked serving");
        #[cfg_attr(not(feature = "lua"), allow(unused_mut))]
        let mut serving = self.serving_of(id, kind, &food);
        #[cfg(feature = "lua")]
        let applied_values = {
            let Some(overrides) = self.lua_try_consume(
                kind,
                serving.stats.effective_kcal(),
                serving.stats.quench,
                0,
                0,
            ) else {
                return Err(Outcome::Blocked);
            };
            if let Some(kcal) = overrides.nutrition {
                serving.stats.kcal = kcal;
                serving.stats.raw = false;
            }
            if let Some(thirst) = overrides.thirst {
                serving.stats.quench = thirst;
            }
            (
                serving.stats.effective_kcal(),
                serving.stats.quench,
                overrides.fun.unwrap_or(0),
                overrides.fun_max.unwrap_or(0),
                overrides.skip_cannibalism.unwrap_or(false),
                overrides.fun,
            )
        };
        #[cfg(feature = "lua")]
        let warnings_blocked = !consent
            && self.diet_warnings(&serving).into_iter().any(|w| {
                !(applied_values.4 && w == crate::world::consumption::MealWarning::HumanFlesh)
            });
        #[cfg(not(feature = "lua"))]
        let warnings_blocked = !consent && !self.diet_warnings(&serving).is_empty();
        if warnings_blocked {
            return Err(Outcome::MealNeedsConsent);
        }
        self.use_before_eating(&serving)?;
        let meal = self.meal_plan(&serving);
        // Read saved crafting components before `remove_portion` drops the item.
        let dish_vitamins = self.component_vitamins(&serving);
        self.remove_portion(id, food);
        self.swallow(&serving, dish_vitamins);
        self.finish_meal(meal);
        #[cfg(feature = "lua")]
        {
            if let Some(fun) = applied_values.5 {
                let capped = applied_values.3;
                let delta = if capped > 0 { fun.min(capped) } else { fun };
                if let Ok(points) = i16::try_from(delta) {
                    self.adjust_morale(points);
                }
            }
            self.lua_on_consume(
                kind,
                applied_values.0,
                applied_values.1,
                applied_values.2,
                applied_values.3,
            );
        }
        Ok(kind)
    }

    /// Unbottled milk is a new serving with no inventory id. Apply the
    /// same fullness, illness and nutrition rules as a bottled drink.
    pub(in crate::world) fn fresh_drink(&self, kind: Item) -> Option<FoodStats> {
        let stats = *self.map.catalog().food_stats(kind)?;
        (self.hp > 0
            && stats.drink
            && self.item_definition(kind)?.liquid
            && self.needs().is_some()
            && self.serving_preview(Serving::fresh(kind, stats, 0)) == Outcome::Consumed(kind)
            && self.diet_drinks_unasked(&Serving::fresh(kind, stats, 0)))
        .then_some(stats)
    }

    /// A serving without an instance, such as milk straight from the animal.
    pub(in crate::world) fn ingest_serving(&mut self, kind: Item, stats: FoodStats, poison: u8) {
        let serving = Serving::fresh(kind, stats, poison);
        let meal = self.meal_plan(&serving);
        self.swallow(&serving, None);
        self.finish_meal(meal);
    }

    fn swallow(&mut self, serving: &Serving, dish_vitamins: Option<BTreeMap<String, i32>>) {
        let (kind, stats) = (serving.kind, serving.stats);
        if self.fungicide(kind) {
            let mut needs = self.needs().expect("survival").clone();
            self.absorb_fungicide(&mut needs, stats);
            self.needs = Some(needs);
            match self.fungicide_taste(kind) {
                Some(TasteCost::Power(cost)) => self.change_implant_power(-(cost as i64)),
                Some(TasteCost::Morale { penalty, cap }) => {
                    if let Some(training) = &mut self.training {
                        training.taste_fungicide(penalty, cap);
                    }
                }
                None => {}
            }
            self.apply_fungicide();
            return;
        }
        if self.antifungal(kind) {
            let sick = self.fungal_infection().is_some();
            self.cure_fungus();
            self.note_fungus(sick, self.native_modifier_active("spores"));
            return;
        }
        let serving = &self.diet_serving(*serving);
        self.effects_before(serving);
        self.digest(serving, dish_vitamins);
        self.effects_after(serving);
    }

    /// Cattle fodder is INEDIBLE for humans. Edible pet food can instead
    /// be a partially consumed pack and must lose only one remaining use.
    pub(in crate::world) fn consume_pet_food(&mut self, id: u64) {
        if let Some(food) = self.food(id) {
            self.remove_portion(id, food);
        } else {
            self.items.isolate(id);
            self.items.consume_one(id);
        }
    }

    pub(in crate::world) fn remove_portion(&mut self, id: u64, food: FoodState) {
        self.open_vessel(id);
        let batch = self.items.isolate(id);
        if let Some(mut stack) = batch.contents {
            stack.charges -= 1;
            batch.contents = (stack.charges > 0).then_some(stack);
            if stack.charges == 0 {
                batch.born_at = 0;
                batch.rot_delta = 0;
            }
        } else if food.portions > 1 {
            self.items.portions.insert(id, food.portions - 1);
        } else {
            self.items.consume_one(id);
        }
    }
}
