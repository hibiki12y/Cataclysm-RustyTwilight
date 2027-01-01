//! Resolve one physical dose at a time. A checkpoint keeps the item ids and
//! timestamps so the same selection and threshold rolls can be replayed.
use super::{gates, Catalog, Mutagen, Mutation, Mutations, World, WorldNews};
use crate::{Injection, Item, LiquidStack, MutationCategory};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, VecDeque};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct DoseEvent {
    pub(super) at: u64,
    pub(super) item: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) target: Option<String>,
}

#[derive(Default)]
struct SideEffects {
    hunger: i32,
    thirst: i32,
    fatigue: i32,
    pain: i64,
    sound: Option<u8>,
    morale: i16,
}

impl Mutations {
    /// Each active root has a separate shortest-distance traversal. Branches
    /// four edges away contribute zero and an innate trait stops the path.
    fn scores<'a>(&self, data: &'a Catalog) -> BTreeMap<&'a str, u64> {
        let mut scores = BTreeMap::new();
        for root in &self.active {
            let mut seen = BTreeSet::new();
            let mut queue = VecDeque::from([(root, 8_u64)]);
            while let Some((id, weight)) = queue.pop_front() {
                if self.base.contains(id) || self.born.contains(id) || !seen.insert(id) {
                    continue;
                }
                let Some(m) = data.mutation(id) else { continue };
                if !m.non_thresh {
                    for cat in &m.category {
                        if data.mutation_category(cat).is_some() {
                            *scores.entry(cat.as_str()).or_default() += weight;
                        }
                    }
                }
                if weight > 1 {
                    queue.extend(
                        m.prereqs
                            .iter()
                            .chain(&m.prereqs2)
                            .chain(&m.changes_to)
                            .map(|id| (id, weight / 2)),
                    );
                }
            }
        }
        scores
    }

    fn threshold<'a>(&self, data: &'a Catalog) -> Option<(&'a str, usize)> {
        data.mutation_categories()
            .filter_map(|def| {
                let tier = def
                    .threshold_muts
                    .iter()
                    .take_while(|id| self.active.contains(*id))
                    .count();
                (tier != 0).then_some((def.id.as_str(), tier))
            })
            .next()
    }

    /// BN `mutation_category_level`.
    pub(in crate::world) fn category_level(&self, data: &Catalog, category: &str) -> u32 {
        let score = self.scores(data).get(category).copied().unwrap_or(0);
        u32::try_from(score).unwrap_or(u32::MAX)
    }

    /// BN `get_highest_category()` paired with its dream strength band:
    /// `4` after crossing a threshold, `1` for 20..35, `2` for 35..50,
    /// `3` for 50+, or `None` when too weak to dream.
    pub(in crate::world) fn dream_category<'a>(&self, data: &'a Catalog) -> Option<(&'a str, u8)> {
        let scores = self.scores(data);
        let top = scores
            .iter()
            .fold(None::<(&'a str, u64)>, |best, (&cat, &score)| match best {
                Some((_, best_score)) if score <= best_score => best,
                _ => Some((cat, score)),
            });
        if self.threshold(data).is_some() {
            let category = top
                .map(|(cat, _)| cat)
                .or_else(|| self.threshold(data).map(|(cat, _)| cat))?;
            return Some((category, 4));
        }
        let (category, score) = top?;
        let strength = if (20..35).contains(&score) {
            1
        } else if (35..50).contains(&score) {
            2
        } else if score >= 50 {
            3
        } else {
            return None;
        };
        Some((category, strength))
    }

    #[cfg(test)]
    pub(in crate::world) fn acquire_for_test(&mut self, id: &str) {
        self.active.insert(id.to_owned());
        self.acquired.push(id.to_owned());
    }

    #[cfg(test)]
    pub(in crate::world) fn scores_for_test<'a>(
        &self,
        data: &'a Catalog,
    ) -> BTreeMap<&'a str, u64> {
        self.scores(data)
    }

    pub(super) fn has_tier(&self, data: &Catalog, m: &Mutation) -> bool {
        m.threshold_tier == 0
            || m.category.iter().any(|category| {
                data.mutation_category(category)
                    .and_then(|cat| cat.threshold_muts.get(usize::from(m.threshold_tier) - 1))
                    .is_some_and(|id| self.active.contains(id))
            })
    }

    fn try_cross(&mut self, data: &Catalog, category: &MutationCategory, tier: u8) {
        let (current, passed) = self.threshold(data).unwrap_or((&category.id, 0));
        if current != category.id || passed >= usize::from(tier) {
            return;
        }
        let Some(m) = category
            .threshold_muts
            .get(passed)
            .and_then(|id| data.mutation(id))
            .filter(|m| m.threshold && !self.active.contains(&m.id))
        else {
            return;
        };
        let scores = self.scores(data);
        let power = scores.get(category.id.as_str()).copied().unwrap_or(0);
        if power <= 50
            || scores
                .iter()
                .any(|(id, &n)| *id != category.id && n >= power)
        {
            return;
        }
        let boost = if matches!(category.id.as_str(), "ALPHA" | "URSINE") {
            50
        } else {
            0
        };
        if self.rolls.below(scores.values().sum()) < power + boost {
            self.acquire(data, m, None);
        }
    }

    /// If a selected branch lacks an ancestor, the ancestor can itself be
    /// gained even when it belongs to a different category (e.g. NAILS).
    fn mutate(
        &mut self,
        data: &Catalog,
        category: &str,
        unbalanced: bool,
        news: Option<&mut Vec<WorldNews>>,
    ) {
        let mut stack: Vec<_> = data
            .mutations()
            .filter(|m| {
                (m.progression_supported()
                    || (self.powered.is_some() && m.power.is_some())
                    || (self.smart && !m.limits.restricts_gear.is_empty()))
                    && !m.category.is_empty()
                    && (if category == "ANY" {
                        m.valid
                    } else {
                        m.category.contains(category)
                    })
            })
            .collect();
        let mut seen = BTreeSet::new();
        let mut candidates = Vec::new();
        while let Some(m) = stack.pop() {
            if !seen.insert(&m.id)
                || m.threshold
                || m.profession
                || m.debug
                || self.active.contains(&m.id)
                || self.acquired.contains(&m.id)
                || self.imported.contains(&m.id)
                || !self.has_tier(data, m)
                || (!m.threshreq.is_empty() && self.active.is_disjoint(&m.threshreq))
            {
                continue;
            }
            if self.eligible(data, m) || (self.smart && self.replace_conflicts(data, m).is_some()) {
                candidates.push(m);
            } else {
                for group in [&m.prereqs, &m.prereqs2] {
                    if self.active.is_disjoint(group) {
                        stack.extend(group.iter().filter_map(|id| data.mutation(id)));
                    }
                }
            }
        }
        if !candidates.is_empty() {
            candidates.sort_unstable_by_key(|m| &m.id);
            if unbalanced && self.rolls.below(3) == 0 {
                let bad: Vec<_> = candidates
                    .iter()
                    .copied()
                    .filter(|m| m.points < 0)
                    .collect();
                if !bad.is_empty() {
                    candidates = bad;
                }
            }
            let index = self.rolls.below(candidates.len() as u64) as usize;
            let selected = candidates[index];
            if self.smart && !self.eligible(data, selected) {
                *self = self
                    .replace_conflicts(data, selected)
                    .expect("checked replacement");
            }
            self.acquire(data, selected, news);
        }
    }

    pub(super) fn removable(&self, data: &Catalog, m: &Mutation) -> bool {
        self.active.contains(&m.id)
            && !m.threshold
            && m.purifiable
            && !self.threshold(data).is_some_and(|(id, level)| {
                m.category.contains(id) && level > usize::from(m.threshold_tier)
            })
    }

    fn purify(&mut self, data: &Catalog, iv: bool) -> SideEffects {
        let mut candidates: Vec<_> = self
            .acquired
            .iter()
            .chain(&self.imported)
            .filter_map(|id| data.mutation(id))
            .filter(|m| self.removable(data, m))
            .collect();
        let count = if iv && candidates.len() > 4 {
            (4 + self.rolls.below(candidates.len() as u64 - 3) as usize).min(8)
        } else if iv {
            candidates.len()
        } else {
            1
        };
        let mut cured = 0;
        while cured < count && !candidates.is_empty() {
            let index = if iv {
                self.rolls.below(candidates.len() as u64) as usize
            } else {
                candidates.len() - 1
            };
            let m = candidates.swap_remove(index);
            if !self.may_remove_leaf(&m.id, true, data) {
                continue;
            }
            let mut next = self.clone();
            next.acquired.retain(|id| id != &m.id);
            next.imported.remove(&m.id);
            if next.rebuild(data).is_ok() && next.preserves_links(self, data) {
                *self = next;
                cured += 1;
            }
        }
        let penalty = if iv { (2 * cured * count) as i32 } else { 0 };
        SideEffects {
            pain: if self.active.contains("NOPAIN") {
                0
            } else {
                i64::from(penalty)
            },
            thirst: penalty,
            fatigue: penalty,
            hunger: penalty * 10,
            ..Default::default()
        }
    }

    fn apply_iv(
        &mut self,
        data: &Catalog,
        dose: &Injection,
        unbalanced: bool,
        mut news: Option<&mut Vec<WorldNews>>,
    ) -> Result<SideEffects> {
        let Injection::Mutagen { category, tier } = dose else {
            return Ok(self.purify(data, true));
        };
        let cat = data
            .mutation_category(category)
            .context("unknown serum category")?;
        self.try_cross(data, cat, *tier);
        let mut count = i32::from(cat.iv_min_mutations);
        for _ in 0..cat.iv_additional_mutations {
            if self
                .rolls
                .below(u64::from(cat.iv_additional_mutations_chance))
                != 0
            {
                count += 1
            }
        }
        let shout = cat.iv_sound && !self.active.contains("NOPAIN");
        let mut pain = if shout { i64::from(cat.iv_pain) } else { 0 };
        for _ in 0..count {
            self.mutate(data, category, unbalanced, news.as_deref_mut());
            if !self.active.contains("NOPAIN") {
                pain += i64::from(cat.iv_pain) * (1 + self.rolls.below(5) as i64);
            }
        }
        self.try_cross(data, cat, *tier);
        self.update(data);
        Ok(SideEffects {
            hunger: cat.iv_hunger.saturating_mul(10 * count),
            thirst: cat.iv_thirst.saturating_mul(count),
            fatigue: cat.iv_fatigue.saturating_mul(count),
            pain,
            sound: shout.then_some(cat.iv_noise),
            morale: cat.iv_morale,
        })
    }

    pub(super) fn oral(
        &mut self,
        data: &Catalog,
        dose: &Mutagen,
        unbalanced: bool,
        news: Option<&mut Vec<WorldNews>>,
    ) {
        match dose {
            Mutagen::Oral(category) => {
                self.mutate(data, category.as_deref().unwrap_or("ANY"), unbalanced, news)
            }
            Mutagen::Purifier => {
                self.purify(data, false);
            }
        }
        self.update(data);
    }

    pub(super) fn validate_history(
        &self,
        data: &Catalog,
        saved: &Self,
        elapsed: u64,
        unbalanced: bool,
    ) -> Result<()> {
        ensure!(
            saved.smart == self.smart && saved.progression.is_some() == self.progression.is_some(),
            "changed mutation mode"
        );
        let Some(events) = &saved.progression else {
            return Ok(());
        };
        let mut check = self.clone();
        let mut previous = None;
        let mut changes = saved.body_powers.changes().iter().copied().peekable();
        let mut marloss = saved.marloss.iter().peekable();
        for event in events {
            while let Some(step) = marloss.next_if(|step| step.at < event.at) {
                check.marloss_step(data, step.clone(), unbalanced);
            }
            ensure!(
                event.at < elapsed && previous.map_or(true, |at| event.at > at),
                "invalid mutation history time"
            );
            previous = Some(event.at);
            // A dose acts on the form that the armor had then.
            while let Some(at) = changes.next_if(|&at| at < event.at) {
                check.change_shell(data, at)?;
            }
            let def = data.item_definition(&event.item).context("unknown dose")?;
            ensure!(check.accepts_mutagen(), "mutagen rejected by survivor");
            if let Some(target) = &event.target {
                ensure!(def.smart_shot.is_some(), "target on ordinary dose");
                check = check
                    .without_target(data, target)
                    .context("invalid purifier target")?;
            } else if let Some(iv) = &def.injection {
                check.apply_iv(data, iv, unbalanced, None)?;
            } else {
                check.oral(
                    data,
                    def.mutagen.as_ref().context("not a mutagen")?,
                    unbalanced,
                    None,
                );
            }
        }
        for at in changes {
            check.change_shell(data, at)?;
        }
        for step in marloss {
            check.marloss_step(data, step.clone(), unbalanced);
        }
        ensure!(
            check.body_powers.same_shell(&saved.body_powers)
                && check.rolls == saved.rolls
                && check.acquired == saved.acquired
                && check.imported == saved.imported,
            "inconsistent mutation history"
        );
        Ok(())
    }
}

/// The traits that a marloss meal gives or takes. BN sets them directly.
const MARLOSS_TRAITS: [&str; 6] = [
    "MARLOSS",
    "MARLOSS_BLUE",
    "MARLOSS_YELLOW",
    "MARLOSS_AVOID",
    "THRESH_MARLOSS",
    "THRESH_MYCUS",
];

/// Non-dose changes, including marloss food, scripts and spell effects.
/// Several changes from one action can have the same time.
#[derive(Clone, Debug, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::world) struct MarlossStep {
    at: u64,
    op: MarlossOp,
}

#[derive(Clone, Debug, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub(in crate::world) enum MarlossOp {
    /// BN `set_mutation`.
    Grant(String),
    /// BN `unset_mutation`.
    Revoke(String),
    /// BN `mutate` with `ANY`, and `mutate_category` with `MYCUS`.
    Mutate(String),
    /// A successful mutation roll. Replay the catalogued spell's category
    /// and threshold checks, never a category supplied by the save.
    Spell(String),
    /// BN `iuse::purifier` from inside a marloss meal.
    Purify,
}

impl Mutations {
    fn apply_spell_mutation(
        &mut self,
        data: &Catalog,
        category: Option<&str>,
        trait_id: Option<&str>,
        threshold: bool,
        unbalanced: bool,
    ) {
        if let Some(id) = trait_id {
            if let Some(m) = data.mutation(id) {
                self.acquire(data, m, None);
            }
        } else if let Some(cat_id) = category {
            if threshold {
                if let Some(cat) = data.mutation_category(cat_id) {
                    self.try_cross(data, cat, 1);
                }
            }
            self.mutate(data, cat_id, unbalanced, None);
            if threshold {
                if let Some(cat) = data.mutation_category(cat_id) {
                    self.try_cross(data, cat, 1);
                }
            }
        }
    }
    fn marloss_step(&mut self, data: &Catalog, step: MarlossStep, unbalanced: bool) {
        match &step.op {
            MarlossOp::Grant(id) => {
                self.active.insert(id.clone());
            }
            MarlossOp::Revoke(id) => {
                self.active.remove(id);
            }
            MarlossOp::Mutate(category) => self.mutate(data, category, unbalanced, None),
            MarlossOp::Spell(id) => {
                use crate::catalog::{Rite, RiteMutation};
                let Some(Rite::Mutate(mode)) =
                    data.later_spell(id, |_| true).and_then(|s| s.rite.as_ref())
                else {
                    return;
                };
                let (category, trait_id, threshold) = match mode {
                    RiteMutation::Random => (Some("ANY"), None, false),
                    RiteMutation::Trait(id) => (None, Some(id.as_str()), false),
                    RiteMutation::Category { id, threshold } => {
                        (Some(id.as_str()), None, *threshold)
                    }
                };
                self.apply_spell_mutation(data, category, trait_id, threshold, unbalanced);
            }
            MarlossOp::Purify => {
                if self.accepts_mutagen() {
                    self.purify(data, false);
                }
            }
        }
        self.marloss.push(step);
        self.update(data);
    }

    /// What the last grant or revoke of each trait left. The grants enter
    /// before the acquired chain, because a trait can need a threshold, and
    /// the revokes act after it.
    pub(super) fn marloss_traits(&mut self, grants: bool) {
        let mut held = std::collections::BTreeMap::new();
        for step in &self.marloss {
            match &step.op {
                MarlossOp::Grant(id) => held.insert(id, true),
                MarlossOp::Revoke(id) => held.insert(id, false),
                _ => None,
            };
        }
        for (id, keeps) in held {
            if keeps && grants {
                self.active.insert(id.clone());
            } else if !keeps && !grants {
                self.active.remove(id);
            }
        }
    }

    pub(super) fn valid_marloss(
        &self,
        elapsed: u64,
        open: bool,
        lua_live: bool,
        data: &Catalog,
        spell: impl Fn(&str) -> bool,
    ) -> bool {
        self.marloss.is_empty()
            || (open || lua_live)
                && self.marloss.windows(2).all(|w| w[0].at <= w[1].at)
                && self.marloss.iter().all(|step| {
                    step.at <= elapsed
                        && match &step.op {
                            MarlossOp::Grant(id) | MarlossOp::Revoke(id) => {
                                (open && MARLOSS_TRAITS.contains(&id.as_str()))
                                    || (lua_live && data.mutation(id).is_some())
                            }
                            MarlossOp::Mutate(category) => {
                                open && matches!(category.as_str(), "ANY" | "MYCUS")
                            }
                            MarlossOp::Spell(id) => {
                                step.at < elapsed && self.progression.is_some() && spell(id)
                            }
                            MarlossOp::Purify => open,
                        }
                })
    }
}

impl<'a> World<'a> {
    pub fn enable_mutation_progression(&mut self) -> Result<()> {
        ensure!(
            self.elapsed_moves == 0
                && self.hp > 0
                && self.injuries.is_some()
                && self.needs.is_some(),
            "progression requires a new survivor with injuries and needs"
        );
        let data = self.map.catalog();
        let state = self.mutations.as_mut().context("mutations disabled")?;
        ensure!(
            state.progression.is_none() && state.acquired.is_empty(),
            "progression already enabled"
        );
        state.rules = data.progression_hash()?;
        state.progression = Some(Vec::new());
        state.update(data);
        self.resize_mutation_health();
        self.resize_reserve();
        Ok(())
    }
    pub fn mutation_progression(&self) -> bool {
        self.mutations
            .as_ref()
            .is_some_and(|s| s.progression.is_some())
    }
    pub fn mutation_scores(&self) -> BTreeMap<&'a str, u64> {
        self.mutations
            .as_ref()
            .map(|s| s.scores(self.map.catalog()))
            .unwrap_or_default()
    }
    pub fn mutation_threshold(&self) -> Option<(&'a str, usize)> {
        self.mutations.as_ref()?.threshold(self.map.catalog())
    }
    pub fn injection(&self, id: u64) -> Option<LiquidStack> {
        if !self.mutation_progression() || self.instance(id)?.position.is_some() {
            return None;
        }
        let stack = self.contents(id)?;
        self.item_definition(stack.kind)?.injection.as_ref()?;
        Some(stack)
    }
    pub fn has_syringe(&self) -> bool {
        self.has_bionic("bio_syringe")
            || self
                .instances()
                .any(|it| it.position.is_none() && self.item_id(it.kind) == "syringe")
    }
    pub fn give_starting_injection(&mut self, kind: Item) -> Result<u64> {
        ensure!(
            self.mutation_progression()
                && self
                    .item_definition(kind)
                    .is_some_and(|d| d.injection.is_some()),
            "invalid starting serum"
        );
        let tube = self
            .map
            .catalog()
            .item_kind("test_tube")
            .context("missing test tube")?;
        let mut next = self.clone();
        let id = next.give_starting_item(tube)?;
        next.fill_empty_vessel(id, kind, 1)?;
        *self = next;
        Ok(id)
    }
    /// One dose consumes one charge. Keep the tool and the empty vessel.
    pub fn inject_mutagen(&mut self, id: u64) -> Result<()> {
        ensure!(self.hp > 0 && self.has_syringe(), "need a syringe");
        ensure!(self.accepts_mutagen(), "mutagen rejected by survivor");
        let stack = self.injection(id).context("select a carried serum")?;
        let data = self.map.catalog();
        let def = data.definition_for_item(stack.kind).expect("known serum");
        let mut next = self.clone();
        let time = next.elapsed_cost(250);
        let strength = next.spell_survivor().context("no survivor")?.strength;
        let tiers = next.mutation_threshold().map_or(0, |(_, tier)| tier);
        let unbalanced = next.unbalanced_mutations_enabled();
        let mut lines = Vec::new();
        let news = next.in_wave(gates::SM_MUTATION_NEWS).then_some(&mut lines);
        let state = next.mutations.as_mut().expect("enabled");
        let change = state.apply_iv(
            data,
            def.injection.as_ref().expect("serum"),
            unbalanced,
            news,
        )?;
        state
            .progression
            .as_mut()
            .expect("enabled")
            .push(DoseEvent {
                at: next.elapsed_moves,
                item: def.id.clone(),
                target: None,
            });
        for line in lines {
            next.tell_news(line);
        }
        if let Some((category, tier)) = next.mutation_threshold() {
            for _ in tiers..tier {
                let category = category.to_owned();
                next.happened(crate::Happening::Threshold { category });
            }
        }
        next.remove_liquid_portions(id, 1);
        next.resize_mutation_health();
        next.resize_reserve();
        next.displace_mutation_gear();
        next.spell_pain(-change.pain);
        next.adjust_morale(change.morale);
        if let Some(noise) = change.sound {
            next.noise(
                next.player,
                noise.saturating_add(strength),
                next.elapsed_moves,
            );
        }
        next.invalidate_visibility();
        next.reset_aim();
        next.advance_time(time)?;
        if next.hp > 0 {
            let needs = next.needs.as_mut().expect("enabled");
            needs.charge_needs(change.hunger, change.thirst, change.fatigue);
            if needs.death.is_some() {
                next.die_from_needs()
            }
        }
        next.observe();
        *self = next;
        Ok(())
    }

    /// Once restore has loaded the spellbook, check that an item or known
    /// spell could actually have caused each saved mutation.
    pub(in crate::world) fn check_mutation_spells(&self) -> Result<()> {
        for step in self.mutations.iter().flat_map(|m| &m.marloss) {
            if let MarlossOp::Spell(id) = &step.op {
                ensure!(
                    self.knows_effect_source(id, 0),
                    "unknown mutation spell source"
                );
            }
        }
        Ok(())
    }

    /// A non-dose change. A campaign without mutations keeps none.
    pub(in crate::world) fn marloss_mutation(&mut self, op: MarlossOp) {
        let data = self.map.catalog();
        let unbalanced = self.unbalanced_mutations_enabled();
        let at = self.elapsed_moves;
        let Some(state) = self.mutations.as_mut() else {
            return;
        };
        state.marloss_step(data, MarlossStep { at, op }, unbalanced);
        self.resize_mutation_health();
        self.resize_reserve();
        self.displace_mutation_gear();
        self.invalidate_visibility();
    }

    /// Apply a mutation triggered by `spell_effect::mutate` (`sm-spell-body`),
    /// reusing the existing mutation progression graph and rules.
    pub(in crate::world) fn mutate_by_spell(
        &mut self,
        category: Option<&str>,
        trait_id: Option<&str>,
        threshold: bool,
    ) {
        let data = self.map.catalog();
        let Some(mut state) = self.mutations.take() else {
            return;
        };
        state.apply_spell_mutation(
            data,
            category,
            trait_id,
            threshold,
            self.unbalanced_mutations_enabled(),
        );
        state.update(data);
        self.mutations = Some(state);
        self.recalc_health();
        self.displace_mutation_gear();
        self.invalidate_visibility();
    }
}
