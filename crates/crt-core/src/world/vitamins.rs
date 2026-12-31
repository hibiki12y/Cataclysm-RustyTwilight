//! The vitamins of the survivor. Food and drugs raise them, the body uses them
//! up, and a level that is far too low or too high is an effect.
//!
//! The effects are not stored: they follow from the levels, as BN sets them
//! again after every change of a level. BN keeps the levels of residents too,
//! but gives them no effect, so residents have none here.

use super::{
    bionics::recycled,
    consumption::Serving,
    gates,
    needs::TICK,
    suffer::{stream, Suffering},
    DormantEffect, DoseNote, World, MOVES_PER_TURN,
};
use crate::{Item, Side};
use anyhow::{ensure, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// More than any limit of BN. It bounds a damaged save.
const MOST: i32 = 10_000_000;
/// The level of toxin buildup at which the body starts to mutate.
const CASCADE: i32 = 4;

/// BN's message when an effect of a vitamin comes or goes.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum VitaminNote {
    BrittleBones,
    BonesRecovered,
    Tired,
    NotAnemic,
    Blurred,
    SightReturned,
    SlowHealing,
    Healing,
    Scurvy,
    ScurvyGone,
    Unstable,
    Stable,
    Weird,
}

impl VitaminNote {
    /// BN's `apply_message` of the effect, or its `remove_message`.
    fn of(effect: &str, gained: bool) -> Option<Self> {
        use VitaminNote::*;
        let (apply, remove) = match effect {
            "hypocalcemia" => (BrittleBones, Some(BonesRecovered)),
            "anemia" => (Tired, Some(NotAnemic)),
            "hypovitA" => (Blurred, Some(SightReturned)),
            "hypovitB" => (SlowHealing, Some(Healing)),
            "scurvy" => (Scurvy, Some(ScurvyGone)),
            "hypervitaminosis" => (Unstable, Some(Stable)),
            "toxin_buildup" => (Weird, None),
            _ => return None,
        };
        if gained {
            Some(apply)
        } else {
            remove
        }
    }

    /// The message in Korean and English.
    pub fn words(self) -> (&'static str, &'static str) {
        use VitaminNote::*;
        match self {
            BrittleBones => (
                "뼈가 점점 약해지고 있습니다.",
                "Your bones are becoming more brittle.",
            ),
            BonesRecovered => (
                "뼈가 정상 강도를 되찾았습니다.",
                "Your bones regain their usual strength.",
            ),
            Tired => (
                "점점 힘이 빠지고 피곤해집니다.",
                "You begin feeling increasingly tired and listless.",
            ),
            NotAnemic => (
                "더이상 빈혈기가 느껴지지 않습니다.",
                "You no longer feel anemic.",
            ),
            Blurred => (
                "눈이 침침해서 정교한 작업을 하기 힘듭니다.",
                "You start struggling to make out the finer details.",
            ),
            SightReturned => (
                "시력이 회복되었습니다.",
                "Your normal visual acuity returns.",
            ),
            SlowHealing => (
                "간단한 상처도 평소보다 더 위험해집니다.",
                "Simple wounds are starting to concern you more than usual.",
            ),
            Healing => (
                "이제 부상이 다시금 정상적인 속도로 회복됩니다.",
                "Your wounds now heal normally.",
            ),
            Scurvy => (
                "괴혈병 증상이 생겼습니다.",
                "You start to develop symptoms of scurvy.",
            ),
            ScurvyGone => ("괴혈병이 사라졌습니다.", "Your scurvy has resolved."),
            Unstable => (
                "신진대사가 불안정해졌다.",
                "Your metabolism becomes unstable.",
            ),
            Stable => (
                "신진대사의 균형이 바로 잡히고 있습니다.",
                "Your metabolism becomes more stable.",
            ),
            Weird => ("이상한 기분이 듭니다.", "You feel weird."),
        }
    }
}

/// BN `suffer` with `ROOTS3`, and `Character::rooted` for ROOTS2 and ROOTS3.
/// BN's water from the roots never comes: it asks for a thirst at or below
/// `turgid`, which is the least integer.
pub(super) const ROOTS: Suffering = Suffering {
    name: "roots3",
    wave: gates::SM_VITAMINS,
    applies: |w| {
        w.vitamins_enabled() && w.has_mutation("ROOTS3") && w.on_plowable_soil() && !w.wears_shoes()
    },
    act: |w, _, mut rolls| {
        if rolls.below(576) == 0 {
            w.root_minerals();
        }
    },
};

/// The levels that are not zero.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Vitamins {
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    levels: BTreeMap<String, i32>,
    /// Eaten and not yet digested.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    stomach: BTreeMap<String, i32>,
}

impl Vitamins {
    pub(super) fn is_empty(&self) -> bool {
        self.levels.is_empty() && self.stomach.is_empty()
    }

    pub(super) fn imported(
        mut levels: BTreeMap<String, i32>,
        mut stomach: BTreeMap<String, i32>,
    ) -> Result<Self> {
        levels.retain(|_, n| *n != 0);
        stomach.retain(|_, n| *n != 0);
        let state = Self { levels, stomach };
        state.check()?;
        Ok(state)
    }

    fn check(&self) -> Result<()> {
        ensure!(
            self.levels.len() <= 256
                && self.stomach.len() <= 256
                && self
                    .levels
                    .values()
                    .chain(self.stomach.values())
                    .all(|n| *n != 0 && (-MOST..=MOST).contains(n)),
            "invalid vitamin levels"
        );
        Ok(())
    }

    fn set(table: &mut BTreeMap<String, i32>, id: &str, level: i32) {
        if level == 0 {
            table.remove(id);
        } else {
            table.insert(id.to_owned(), level);
        }
    }
}

impl World<'_> {
    fn on_plowable_soil(&self) -> bool {
        self.map
            .at(self.player)
            .is_some_and(|c| c.terrain.flags.contains("PLOWABLE"))
    }

    /// Whether at least `feet` of the two feet are covered (BN
    /// `wearing_something_on`, used by `footwear_factor` / `Character::rooted`).
    fn wears_on_feet(&self, feet: usize) -> bool {
        [Side::Left, Side::Right]
            .into_iter()
            .filter(|&side| {
                self.worn_armor_ids().any(|id| {
                    self.instance(id)
                        .and_then(|item| self.armor_stats(item.kind))
                        .is_some_and(|stats| stats.covers_foot(side))
                })
            })
            .count()
            >= feet
    }

    /// BN `Character::is_wearing_shoes(side::LEFT) || is_wearing_shoes(side::RIGHT)`:
    /// ignores `BELTED`, `PERSONAL`, `AURA`, `SEMITANGIBLE`, and `SKINTIGHT` so
    /// socks do not block `ROOTS3` (`src/character.cpp:10703-10729`).
    fn wears_shoes(&self) -> bool {
        const IGNORED: [&str; 5] = ["BELTED", "PERSONAL", "AURA", "SEMITANGIBLE", "SKINTIGHT"];
        [Side::Left, Side::Right].into_iter().any(|side| {
            self.worn_armor_ids().any(|id| {
                let Some(kind) = self.instance(id).map(|item| item.kind) else {
                    return false;
                };
                self.armor_stats(kind)
                    .is_some_and(|stats| stats.covers_foot(side))
                    && self
                        .item_definition(kind)
                        .is_some_and(|def| !IGNORED.iter().any(|&f| def.flags.contains(f)))
            })
        })
    }

    /// Whether a rooted wait slice must tick second by second so `rooted()`
    /// interleaves identically with vitamin decay across split waits.
    pub(super) fn rooted_due(&self) -> bool {
        self.vitamins_enabled()
            && (self.has_mutation("ROOTS2") || self.has_mutation("ROOTS3"))
            && self.on_plowable_soil()
            && !self.wears_on_feet(2)
    }

    fn root_minerals(&mut self) {
        self.change_vitamin("iron", 1, true);
        self.change_vitamin("calcium", 1, true);
        self.raise_root_health();
    }

    fn raise_root_health(&mut self) {
        let symptoms = self.needs.as_mut().and_then(|n| n.effect_symptoms.as_mut());
        if let Some(symptoms) = symptoms {
            symptoms.raise_health_target(5, 50);
        }
    }

    /// BN `Character::rooted`, once for each second of a wait.
    pub(super) fn rooted(&mut self, start: u64) {
        if !self.vitamins_enabled() || !(self.has_mutation("ROOTS2") || self.has_mutation("ROOTS3"))
        {
            return;
        }
        let seed = self.environment.as_ref().map_or(0, |e| e.seed);
        let second = u64::from(MOVES_PER_TURN);
        for at in start / second + 1..=self.elapsed_moves / second {
            // BN: shoes on both feet keep the roots in.
            if self.hp == 0 || !self.on_plowable_soil() || self.wears_on_feet(2) {
                return;
            }
            if stream(seed, "rooted", at).below(96) == 0 {
                self.change_vitamin("iron", 1, true);
                self.change_vitamin("calcium", 1, true);
            }
            self.raise_root_health();
        }
    }

    /// BN `eff_fun_bleed`: a bleed that hurts also costs iron.
    pub(super) fn bleed_iron(&mut self, seconds: &[u64]) {
        if !self.vitamins_enabled() {
            return;
        }
        let seed = self.environment.as_ref().map_or(0, |e| e.seed);
        let mut last = (0, 0);
        for &at in seconds {
            last = (at, if last.0 == at { last.1 + 1 } else { 0 });
            let lost = 1 + stream(seed, "bleed_iron", at * 8 + last.1).below(4) as i32;
            self.change_vitamin("iron", -lost, false);
        }
    }

    /// BN `vomit` empties the stomach, its vitamins too.
    pub(super) fn vomit_vitamins(&mut self) {
        if self.vitamins_enabled() {
            self.vitamins.stomach.clear();
        }
    }

    pub(super) fn vitamins_enabled(&self) -> bool {
        self.in_wave(gates::SM_VITAMINS) && self.needs.is_some()
    }

    /// The level that the body acts on. BN `vitamin_get`: zero for a real
    /// vitamin under NO_VITAMINS.
    pub fn vitamin_level(&self, id: &str) -> i32 {
        let data = self.map.catalog();
        if data.no_vitamins() && data.vitamin_kind(id).is_some_and(|k| k.real) {
            return 0;
        }
        self.vitamins.levels.get(id).copied().unwrap_or(0)
    }

    /// Seconds in which the body uses one unit. A trait can change it, and a
    /// negative time makes the vitamin instead.
    fn vitamin_rate(&self, id: &str) -> i64 {
        let base = self.map.catalog().vitamin_kind(id).map_or(0, |k| k.rate);
        self.mutations()
            .filter_map(|m| m.traits.vitamin_rates.get(id))
            .fold(i64::from(base), |rate, &n| rate + i64::from(n))
    }

    /// BN `vitamin_mod`. A gain stops at the maximum, or at zero when
    /// `capped`. A loss stops at the minimum.
    pub(super) fn change_vitamin(&mut self, id: &str, amount: i32, capped: bool) {
        if !self.vitamins_enabled() || amount == 0 {
            return;
        }
        let Some(kind) = self.map.catalog().vitamin_kind(id) else {
            return;
        };
        let (min, max) = (kind.min, if capped { 0 } else { kind.max });
        let old = self.vitamins.levels.get(id).copied().unwrap_or(0);
        let next = old.saturating_add(amount);
        let next = if amount > 0 {
            next.min(max)
        } else {
            next.max(min)
        };
        let before = kind.severity(self.vitamin_level(id));
        let (deficiency, excess) = (kind.deficiency.clone(), kind.excess.clone());
        Vitamins::set(&mut self.vitamins.levels, id, next);
        let after = self
            .map
            .catalog()
            .vitamin_kind(id)
            .map_or(0, |k| k.severity(self.vitamin_level(id)));
        for (effect, was, is) in [
            (deficiency, before > 0, after > 0),
            (excess, before < 0, after < 0),
        ] {
            if was == is {
                continue;
            }
            if let Some(note) = effect.and_then(|effect| VitaminNote::of(&effect, is)) {
                self.push_dose_note(DoseNote::Vitamin(note));
            }
        }
    }

    /// BN `eff_fun_toxin_buildup`: the top stage uses up the toxin and starts
    /// to mutate the body.
    fn toxin_cascade(&mut self) {
        let cascade: Vec<String> = self
            .map
            .catalog()
            .vitamin_kinds()
            .filter(|(id, kind)| {
                kind.excess.as_deref() == Some("toxin_buildup")
                    && kind.severity(self.vitamin_level(id)) <= -CASCADE
            })
            .map(|(id, _)| id.to_owned())
            .collect();
        for id in cascade {
            self.vitamins.levels.remove(&id);
            // Half of the longest time of BN's effect, four days.
            self.dose_effect("mutating", 4 * 86_400, None);
        }
    }

    /// The vitamins of a drug, between the two numbers of its data.
    pub(super) fn drug_vitamins(&mut self, amounts: &BTreeMap<String, (i32, i32)>) {
        if !self.vitamins_enabled() {
            return;
        }
        for (id, &(low, high)) in amounts {
            let span = i64::from(high) - i64::from(low);
            let amount = match (&mut self.needs, u64::try_from(span)) {
                (Some(needs), Ok(span @ 1..)) => {
                    low.saturating_add(needs.rolls().below(span + 1) as i32)
                }
                _ => low,
            };
            // A vitamin that the body does not use cannot pile up.
            self.change_vitamin(id, amount, self.vitamin_rate(id) <= 0);
        }
        self.toxin_cascade();
    }

    /// Put the vitamins of one serving into the stomach, with the factors of
    /// the traits for its materials. When `dish_vitamins` is provided (from
    /// [`World::component_vitamins`] before the item was removed), use that
    /// component sum instead of the item's default vitamins.
    pub(super) fn ingest_vitamins(
        &mut self,
        kind: Item,
        dish_vitamins: Option<BTreeMap<String, i32>>,
    ) {
        if !self.vitamins_enabled() {
            return;
        }
        let food = dish_vitamins.unwrap_or_else(|| self.default_absorbed_vitamins(kind));
        if food.is_empty() {
            return;
        }
        // A tapeworm takes half, and BN rounds the half of a vitamin up.
        let tapeworm = self
            .needs()
            .is_some_and(|n| n.infestation.map_or(n.parasites, |i| i.tapeworm));
        for (id, amount) in food {
            let amount = if tapeworm {
                amount / 2 + (amount % 2).max(0)
            } else {
                amount
            };
            let held = self.vitamins.stomach.get(&id).copied().unwrap_or(0);
            let held = held.saturating_add(amount).clamp(-MOST, MOST);
            Vitamins::set(&mut self.vitamins.stomach, &id, held);
        }
    }

    /// Sum saved crafting component vitamins divided by `recipe_charges`
    /// rounding up (BN `compute_effective_nutrients`, `src/item.cpp:6310-6322`),
    /// unless the item carries `NUTRIENT_OVERRIDE`. Called while the item is
    /// still in the world.
    pub(super) fn component_vitamins(&self, serving: &Serving) -> Option<BTreeMap<String, i32>> {
        if !self.vitamins_enabled() || self.has_item_flag(serving.kind, "NUTRIENT_OVERRIDE") {
            return None;
        }
        let state = self
            .item_state(serving.item?)
            .filter(|state| !state.components.is_empty())?;
        let mut tally = BTreeMap::<String, i64>::new();
        for comp in &state.components {
            let Some(kind) = self.map.catalog().item_kind(&comp.id) else {
                continue;
            };
            let sign = if self.has_item_flag(kind, "BYPRODUCT") {
                -1_i64
            } else {
                1_i64
            };
            let count = i64::from(comp.count);
            for (id, amount) in self.default_absorbed_vitamins(kind) {
                let entry = tally.entry(id).or_insert(0);
                *entry = entry.saturating_add(i64::from(amount).saturating_mul(count) * sign);
            }
        }
        let den = i64::from(state.recipe_charges.max(1));
        Some(
            tally
                .into_iter()
                .filter_map(|(id, num)| {
                    let divided = num.saturating_add(den - 1) / den;
                    (divided != 0)
                        .then(|| (id, divided.clamp(i64::from(-MOST), i64::from(MOST)) as i32))
                })
                .collect(),
        )
    }

    fn default_absorbed_vitamins(&self, kind: Item) -> BTreeMap<String, i32> {
        let Some(mut food) = self
            .map
            .catalog()
            .food_details(kind)
            .map(|d| d.vitamins.clone())
        else {
            return BTreeMap::new();
        };
        let materials = self.item_definition(kind).map(|d| &d.materials);
        for mutation in self.mutations() {
            for (material, factors) in &mutation.traits.vitamins_absorb_multi {
                if material != "all" && !materials.is_some_and(|m| m.contains(material)) {
                    continue;
                }
                for (id, amount) in &mut food {
                    if let Some(factor) = factors.get(id) {
                        *amount = (f64::from(*amount) * factor) as i32;
                    }
                }
            }
        }
        food
    }

    /// One five-minute step of BN's `stomach_contents::digest`.
    fn digest_vitamins(&mut self, hunger: f32) {
        let least = (100. / 24. * f64::from(hunger)).round() as i32;
        let share = 0.05 * hunger;
        let taken: Vec<(String, i32)> = self
            .vitamins
            .stomach
            .iter()
            .map(|(id, &held)| {
                let part = (held as f32 * share).round() as i32;
                (id.clone(), least.min(held).max(part))
            })
            .collect();
        for (id, amount) in taken {
            let left = self.vitamins.stomach.get(&id).copied().unwrap_or(0) - amount;
            Vitamins::set(&mut self.vitamins.stomach, &id, left);
            self.change_vitamin(&id, amount, false);
        }
    }

    fn hunger_rate(&self) -> f32 {
        let mut rates = self.map.catalog().needs_rates();
        rates.hunger *= (1. + self.mutation_effects().metabolism_modifier).max(0.);
        self.hibernation_rates(&mut rates);
        if self.recycles() {
            rates.hunger = recycled(rates.hunger);
        }
        rates.hunger
    }

    /// Use up vitamins from calendar second `from` up to and with `to`.
    fn use_vitamins(&mut self, from: u64, to: u64) {
        if to <= from {
            return;
        }
        let amounts: Vec<(String, i32)> = self
            .map
            .catalog()
            .vitamin_kinds()
            .filter_map(|(id, kind)| {
                let rate = self
                    .mutations()
                    .filter_map(|m| m.traits.vitamin_rates.get(id))
                    .fold(i64::from(kind.rate), |r, &n| r + i64::from(n));
                let step = rate.unsigned_abs();
                if step == 0 {
                    return None;
                }
                let elapsed = to / step - from / step;
                if elapsed == 0 {
                    return None;
                }
                let times = i32::try_from(elapsed).unwrap_or(MOST);
                Some((id.to_owned(), -times * rate.signum() as i32))
            })
            .collect();
        for (id, amount) in amounts {
            self.change_vitamin(&id, amount, false);
        }
    }

    /// Digest and use vitamins for the time since `start`, in the order of
    /// BN's turns: a turn digests before it uses.
    pub(super) fn tick_vitamins(&mut self, start: u64) {
        if !self.vitamins_enabled() || self.hp == 0 {
            return;
        }
        let second = u64::from(MOVES_PER_TURN);
        let (from, to) = (start / second, self.elapsed_moves / second);
        if to <= from {
            return;
        }
        let epoch = self.effect_epoch();
        let tick = u64::from(TICK) / second;
        let mut used = epoch + from;
        for boundary in from / tick + 1..=to / tick {
            if self.vitamins.stomach.is_empty() {
                break;
            }
            let now = epoch + boundary * tick;
            self.use_vitamins(used, now - 1);
            used = now - 1;
            self.digest_vitamins(self.hunger_rate());
        }
        self.use_vitamins(used, epoch + to);
        self.toxin_cascade();
    }

    /// The effects of deficiency and excess, in the order of the vitamins.
    pub(super) fn vitamin_effects(&self) -> impl Iterator<Item = DormantEffect<'_>> {
        let data = self.map.catalog();
        let kinds = self.vitamins_enabled().then(|| data.vitamin_kinds());
        // Above the keys of the imported effects.
        (1u64 << 32..)
            .zip(kinds.into_iter().flatten())
            .filter_map(move |(key, (vitamin, kind))| {
                let severity = kind.severity(self.vitamin_level(vitamin));
                let id = match severity {
                    0 => return None,
                    1.. => kind.deficiency.as_deref()?,
                    _ => kind.excess.as_deref()?,
                };
                let intensity = severity.unsigned_abs().min(u32::from(u16::MAX)) as u16;
                let name = data.effect_type(id).and_then(|effect| {
                    let last = effect.names.len().checked_sub(1)?;
                    effect.names.get((usize::from(intensity) - 1).min(last))
                });
                let name = name.map(String::as_str).filter(|n| !n.is_empty());
                Some(DormantEffect {
                    key,
                    id,
                    part: "num_bp",
                    intensity,
                    remaining_seconds: None,
                    name,
                    // BN shows no effect whose level has no name.
                    hidden: name.is_none() && data.effect_type(id).is_some(),
                })
            })
    }

    /// Take the vitamins of an import. The levels give the effects, so the
    /// effects that BN saved for them go.
    pub(super) fn import_vitamins(&mut self, saved: &Vitamins) {
        if !self.vitamins_enabled() {
            return;
        }
        let data = self.map.catalog();
        let mut saved = saved.clone();
        saved.levels.retain(|id, _| data.vitamin_kind(id).is_some());
        saved
            .stomach
            .retain(|id, _| data.vitamin_kind(id).is_some());
        self.vitamins = saved;
        if let Some(schedule) = &mut self.native_modifiers {
            std::sync::Arc::make_mut(schedule).dormant.retain(|effect| {
                !data.vitamin_kinds().any(|(_, kind)| {
                    [&kind.deficiency, &kind.excess].contains(&&Some(effect.id.clone()))
                })
            });
        }
    }

    pub(super) fn restore_vitamins(&mut self, saved: &Vitamins) -> Result<()> {
        saved.check()?;
        let data = self.map.catalog();
        ensure!(
            saved.is_empty() || self.vitamins_enabled(),
            "vitamins need the rules of a later wave"
        );
        ensure!(
            saved
                .levels
                .keys()
                .chain(saved.stomach.keys())
                .all(|id| data.vitamin_kind(id).is_some()),
            "unknown vitamin"
        );
        self.vitamins = saved.clone();
        Ok(())
    }
}
