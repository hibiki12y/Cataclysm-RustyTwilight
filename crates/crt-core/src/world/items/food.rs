//! A meal consumes one charge of one physical pack. Water inside a
//! container has a separate identity, and the empty vessel remains.

use super::{Item, Outcome, World};
use crate::{FoodStats, Medicine};
use serde::Serialize;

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
        let left = self.stats.spoils_seconds.saturating_sub(self.age_seconds);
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

    fn fungicide(&self, item: Item) -> bool {
        self.fungal_infections_enabled()
            && self
                .item_definition(item)
                .is_some_and(|d| d.fungicide.is_some())
    }

    fn antifungal(&self, item: Item) -> bool {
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
        let mut stats = self.map.catalog().food_stats(kind).copied().or_else(|| {
            if !for_survivor || !self.disease_progression_enabled() {
                return None;
            }
            self.item_definition(kind)?.medicine.map(|(_, stats)| stats)
        })?;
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
        let age_seconds = batch.food_age(clock);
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
            temperature,
            freshness,
            preserved: paused,
            stats,
        })
    }

    pub fn consume_preview(&self, id: u64) -> Outcome {
        let Some(needs) = self.needs() else {
            return Outcome::Blocked;
        };
        let Some(item) = self.instance(id) else {
            return Outcome::Blocked;
        };
        if self.hp == 0
            || item.position.is_some_and(|p| !self.can_access_items(p))
            || !self.water_sources_enabled() && self.contents(id).is_some_and(|s| s.poison > 0)
        {
            return Outcome::Blocked;
        }
        let Some(food) = self.food(id) else {
            return Outcome::NotFood;
        };
        self.serving_preview(food.kind, food.stats, food.freshness, needs)
    }

    fn serving_preview(
        &self,
        kind: Item,
        stats: FoodStats,
        freshness: Freshness,
        needs: &crate::Needs,
    ) -> Outcome {
        let medicine = self.medicine(kind);
        if self.oxygen().is_some()
            && (self.antifungal(kind)
                || self.fungicide(kind)
                || medicine == Some(Medicine::Antiparasitic)
                || (medicine.is_some() && !self.has_mutation("WATERSLEEP")))
        {
            return Outcome::Blocked;
        }
        if !self.accepts_mutagen()
            && self
                .item_definition(kind)
                .is_some_and(|def| def.mutagen.is_some())
        {
            return Outcome::Blocked;
        }
        if freshness == Freshness::Rotten {
            return Outcome::Spoiled;
        }
        if needs.bloated_seconds > 0
            && (stats.kcal > 0 || stats.quench > 0)
            && !self
                .item_definition(kind)
                .is_some_and(|d| d.flags.contains("NO_BLOAT"))
        {
            return Outcome::TooFull;
        }
        Outcome::Consumed(kind)
    }

    /// Immediate, deterministic effects of one serving. The action then rolls
    /// for infection and spends its time, which may cross a digestion tick.
    pub fn after_consuming(&self, id: u64) -> Option<crate::Needs> {
        let Outcome::Consumed(kind) = self.consume_preview(id) else {
            return None;
        };
        let mut needs = self.needs()?.clone();
        let no_bloat = self.item_definition(kind)?.flags.contains("NO_BLOAT");
        if let Some(medicine) = self.medicine(kind) {
            needs.take_medicine(medicine);
        }
        let stats = self.food(id)?.stats;
        if self.fungicide(kind) {
            self.absorb_fungicide(&mut needs, stats);
        } else {
            needs.absorb(stats, no_bloat);
        }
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
        matches!(self.consume_preview(id), Outcome::Consumed(_)).then(|| self.elapsed_cost(250))
    }

    pub(in crate::world) fn consume_food(&mut self, id: u64) -> Result<Item, Outcome> {
        let result = self.consume_preview(id);
        let Outcome::Consumed(kind) = result else {
            return Err(result);
        };
        let food = self.food(id).expect("checked serving");
        let poison = self.contents(id).map_or(0, |s| s.poison);
        self.remove_portion(id, food);
        self.ingest_serving(kind, food.stats, poison);
        Ok(kind)
    }

    /// Unbottled milk is a new serving with no inventory id. Apply the
    /// same fullness, illness and nutrition rules as a bottled drink.
    pub(in crate::world) fn fresh_drink(&self, kind: Item) -> Option<FoodStats> {
        let stats = *self.map.catalog().food_stats(kind)?;
        (self.hp > 0
            && stats.drink
            && self.item_definition(kind)?.liquid
            && self.serving_preview(kind, stats, Freshness::Fresh, self.needs()?)
                == Outcome::Consumed(kind))
        .then_some(stats)
    }

    pub(in crate::world) fn ingest_serving(&mut self, kind: Item, stats: FoodStats, poison: u8) {
        let no_bloat = self
            .item_definition(kind)
            .expect("edible item")
            .flags
            .contains("NO_BLOAT");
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
            self.cure_fungus();
            return;
        }
        if let Some(medicine) = self.medicine(kind) {
            let treated = self
                .needs
                .as_mut()
                .expect("needs enabled")
                .take_medicine(medicine);
            if !self.has_mutation("NOPAIN") {
                for _ in 0..treated {
                    let pain = 8 + self.injury_rolls.below(17);
                    self.spell_pain(-(pain as i64));
                }
            }
        }
        self.needs.as_mut().expect("needs enabled").ingest(
            stats,
            no_bloat,
            self.map.catalog().needs_rates(),
        );
        if poison > 0 {
            self.consume_water_poison(poison);
        }
        self.consume_mutagen(kind);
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
