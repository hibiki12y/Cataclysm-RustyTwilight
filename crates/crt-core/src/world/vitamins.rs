//! The vitamins of the survivor. Food and drugs raise them, the body uses them
//! up, and a level that is far too low or too high is an effect.
//!
//! The effects are not stored: they follow from the levels, as BN sets them
//! again after every change of a level. BN keeps the levels of residents too,
//! but gives them no effect, so residents have none here.

use super::{bionics::recycled, gates, needs::TICK, DormantEffect, World, MOVES_PER_TURN};
use crate::Item;
use anyhow::{ensure, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// More than any limit of BN. It bounds a damaged save.
const MOST: i32 = 10_000_000;
/// The level of toxin buildup at which the body starts to mutate.
const CASCADE: i32 = 4;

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
    fn vitamins_enabled(&self) -> bool {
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
        Vitamins::set(&mut self.vitamins.levels, id, next);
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
    /// the traits for its materials.
    pub(super) fn ingest_vitamins(&mut self, kind: Item) {
        if !self.vitamins_enabled() {
            return;
        }
        let Some(mut food) = self
            .map
            .catalog()
            .food_details(kind)
            .map(|d| d.vitamins.clone())
        else {
            return;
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
            .filter_map(|(id, _)| {
                let rate = self.vitamin_rate(id);
                let step = rate.unsigned_abs();
                if step == 0 {
                    return None;
                }
                let times = i32::try_from(to / step - from / step).unwrap_or(MOST);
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
