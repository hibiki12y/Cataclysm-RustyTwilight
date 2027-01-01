//! An acquired mutation may replace its direct predecessor. Preserve the
//! original traits and the ordered upgrades so purification can undo them.

mod abilities;
mod allergies;
mod armor;
pub(in crate::world) mod attacks;
mod effects;
mod newcomer;
mod perks;
mod phobias;
pub(in crate::world) mod powers;
mod progression;
mod purification;
use super::{gates, World, WorldNews};
use crate::{random::Random, Catalog, Item, Mutagen, Mutation, MutationEffects};
use anyhow::{ensure, Context, Result};
pub use newcomer::Newcomer;
use powers::BodyState;
pub use powers::{BodyPower, Meal, NectarReport, ShellForm, SLIMESPRING_HEMMED_IN};
use progression::DoseEvent;
pub(in crate::world) use progression::MarlossOp;
pub use purification::PurificationPreview;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Mutations {
    rules: u64,
    /// The data of natural armor, attacks and burden. Games without those
    /// rules have none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    body: Option<u64>,
    base: BTreeSet<String>,
    // BN stores the currently active branches without the order in which
    // their prerequisites were replaced. Keep them apart from CRT rolls.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    imported: BTreeSet<String>,
    /// The starting traits among `imported`, in worlds where these can change.
    #[serde(skip)]
    born: BTreeSet<String>,
    // A standalone spell class has no branch to roll, replace or purify.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    spell_classes: BTreeSet<String>,
    acquired: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    marloss: Vec<progression::MarlossStep>,
    #[cfg(feature = "lua")]
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    appearance: std::collections::BTreeMap<String, String>,
    rolls: Random,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    progression: Option<Vec<DoseEvent>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    powered: Option<std::collections::BTreeMap<String, u64>>,
    /// Powers that a BN save left on, with the turn of their next payment.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    resumed: std::collections::BTreeMap<String, u64>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    smart: bool,
    #[serde(default, skip_serializing_if = "BodyState::is_empty")]
    body_powers: BodyState,
    #[serde(default, skip_serializing_if = "phobias::PhobiaState::is_empty")]
    phobias: phobias::PhobiaState,
    #[serde(skip)]
    modifiers: crate::MutationModifiers,
    #[serde(skip)]
    active: BTreeSet<String>,
    #[serde(skip)]
    is_tiny: bool,
    #[serde(skip)]
    effects: MutationEffects,
}

impl Mutations {
    pub(in crate::world) fn is_tiny(&self) -> bool {
        self.is_tiny
    }

    fn eligible(&self, data: &Catalog, m: &Mutation) -> bool {
        let has =
            |options: &BTreeSet<String>| options.is_empty() || !self.active.is_disjoint(options);
        (m.valid || self.progression.is_some())
            && !m.threshold
            && !m.profession
            && !m.debug
            && (self.progression.is_some() || (m.supported() && !m.category.is_empty()))
            && !self.base.contains(&m.id)
            && !self.imported.contains(&m.id)
            && !self.acquired.contains(&m.id)
            && has(&m.prereqs)
            && has(&m.prereqs2)
            && has(&m.threshreq)
            && (self.progression.is_none() || self.has_tier(data, m))
            && self.active.iter().all(|id| {
                let other = data.mutation(id).expect("validated trait");
                if self.smart {
                    !other.limits.prevents.contains(&m.id)
                        && (!Self::conflicts(m, other) || self.base.contains(id))
                } else {
                    !m.cancels.contains(id)
                        && !other.cancels.contains(&m.id)
                        && (other.types.is_disjoint(&m.types) || other.changes_to.contains(&m.id))
                }
            })
    }

    /// Only a live dose asks for news. Rebuilding the chain on load or
    /// after purification must not announce earlier acquisitions again.
    fn acquire(&mut self, data: &Catalog, m: &Mutation, mut news: Option<&mut Vec<WorldNews>>) {
        let mut replaced = false;
        self.active.retain(|id| {
            let other = data.mutation(id).expect("known");
            let upgrade = other.changes_to.contains(&m.id);
            let cancels = self.smart && self.base.contains(id) && Self::conflicts(m, other);
            if !(upgrade || cancels) {
                return true;
            }
            if let Some(lines) = &mut news {
                lines.push(WorldNews::Mutation {
                    id: m.id.clone(),
                    previous: Some((id.clone(), !upgrade)),
                });
            }
            replaced = true;
            false
        });
        if let Some(lines) = news.filter(|_| !replaced) {
            lines.push(WorldNews::Mutation {
                id: m.id.clone(),
                previous: None,
            });
        }
        self.active.insert(m.id.clone());
        self.acquired.push(m.id.clone());
    }

    /// The record of another body with only these traits, in the same game.
    pub(in crate::world) fn for_body(
        &self,
        data: &Catalog,
        base: BTreeSet<String>,
    ) -> Result<Self> {
        let mut next = self.clone();
        next.base = base;
        next.imported.clear();
        next.born.clear();
        next.spell_classes.clear();
        next.acquired.clear();
        next.marloss.clear();
        #[cfg(feature = "lua")]
        next.appearance.clear();
        next.progression = next.progression.map(|_| Vec::new());
        next.powered = next.powered.map(|_| Default::default());
        next.resumed.clear();
        next.body_powers = Default::default();
        next.phobias = Default::default();
        next.rebuild(data)?;
        Ok(next)
    }

    /// The traits that the body shows now, and whether it was born with each.
    pub(in crate::world) fn held(&self) -> impl Iterator<Item = (&str, bool)> {
        self.active.iter().map(|id| {
            (
                id.as_str(),
                self.base.contains(id) || self.born.contains(id),
            )
        })
    }

    /// Restore what a save leaves out.
    pub(in crate::world) fn refresh(&mut self, data: &Catalog) -> Result<()> {
        self.rebuild(data)
    }

    fn rebuild(&mut self, data: &Catalog) -> Result<()> {
        self.active.clone_from(&self.base);
        for id in &self.imported {
            let m = data
                .mutation(id)
                .filter(|m| !m.debug)
                .context("unknown imported mutation")?;
            ensure!(!self.base.contains(id), "duplicate imported trait");
            // An upgrade may have displaced an inborn trait. Purification
            // can uncover that trait again, unlike another acquired branch.
            self.active.retain(|other| {
                let old = data.mutation(other).expect("known trait");
                !old.changes_to.contains(id)
                    && !old.cancels.contains(id)
                    && !m.cancels.contains(other)
                    && old.types.is_disjoint(&m.types)
            });
        }
        self.active.extend(self.imported.iter().cloned());
        self.marloss_traits(true);
        self.body_powers.replaying(&mut self.active);
        for id in std::mem::take(&mut self.acquired) {
            let m = data.mutation(&id).context("unknown acquired trait")?;
            ensure!(
                (self.progression.is_some() && m.threshold) || self.eligible(data, m),
                "invalid mutation chain at {id}"
            );
            self.acquire(data, m, None);
            self.body_powers.replaying(&mut self.active);
        }
        self.marloss_traits(false);
        #[cfg(feature = "lua")]
        for (kind, id) in &self.appearance {
            let def = data.mutation(id).context("missing appearance trait")?;
            ensure!(
                matches!(kind.as_str(), "hair_color" | "hair_style")
                    && def.types.len() == 1
                    && def.types.contains(kind)
                    && !def.valid
                    && !def.purifiable
                    && !def.supported(),
                "invalid appearance trait"
            );
            self.active
                .retain(|old| !data.mutation(old).expect("known").types.contains(kind));
            self.active.insert(id.clone());
        }
        self.update(data);
        Ok(())
    }

    fn update(&mut self, data: &Catalog) {
        self.body_powers.settle(&mut self.active, |id| {
            self.base.contains(id)
                || self.imported.contains(id)
                || self.acquired.iter().any(|held| held == id)
        });
        if let Some(on) = &mut self.powered {
            on.retain(|id, _| self.active.contains(id));
        }
        self.resumed.retain(|id, _| self.active.contains(id));
        self.update_modifiers(data);
        self.is_tiny = self
            .active
            .iter()
            .filter_map(|id| data.mutation(id))
            .any(|m| m.body_size.as_deref() == Some("TINY"));
        let traits = self
            .active
            .iter()
            .map(|id| data.mutation(id).expect("known").effects);
        self.effects = Self::combined(traits);
    }

    fn combined(traits: impl Iterator<Item = MutationEffects> + Clone) -> MutationEffects {
        // BN combines extrema for metabolism and senses, sums dodge, and
        // multiplies speed and cost factors.
        let extremes = |get: fn(MutationEffects) -> f32| {
            let (lo, hi) = traits
                .clone()
                .map(get)
                .fold((0_f32, 0_f32), |(lo, hi), v| (lo.min(v), hi.max(v)));
            lo + hi
        };
        let factor = |get: fn(MutationEffects) -> f32| traits.clone().map(get).product::<f32>();
        MutationEffects {
            movecost_modifier: factor(|e| e.movecost_modifier),
            movecost_flatground_modifier: factor(|e| e.movecost_flatground_modifier),
            movecost_obstacle_modifier: factor(|e| e.movecost_obstacle_modifier),
            movecost_swim_modifier: factor(|e| e.movecost_swim_modifier),
            weight_capacity_modifier: traits.clone().map(|e| e.weight_capacity_modifier).product(),
            speed_modifier: factor(|e| e.speed_modifier),
            attackcost_modifier: factor(|e| e.attackcost_modifier),
            noise_modifier: factor(|e| e.noise_modifier),
            metabolism_modifier: extremes(|e| e.metabolism_modifier),
            thirst_modifier: extremes(|e| e.thirst_modifier),
            fatigue_modifier: extremes(|e| e.fatigue_modifier),
            night_vision_range: extremes(|e| e.night_vision_range),
            // Empty f32 sums start at -0.0 on newer Rust versions. Keep the
            // serialized report and the character sheet consistent with BN.
            dodge_modifier: traits.fold(0.0, |total, e| total + e.dodge_modifier),
        }
    }

    fn dose(&mut self, data: &Catalog, dose: &Mutagen, news: Option<&mut Vec<WorldNews>>) {
        match dose {
            Mutagen::Oral(category) => {
                let candidates: Vec<_> = data
                    .mutations()
                    .filter(|m| {
                        category.as_ref().map_or(true, |c| m.category.contains(c))
                            && self.eligible(data, m)
                    })
                    .collect();
                if candidates.is_empty() {
                    return;
                }
                let m = candidates[self.rolls.below(candidates.len() as u64) as usize];
                self.acquire(data, m, news);
                self.update(data);
            }
            Mutagen::Purifier => {
                // Remove a leaf. Never invalidate a dependent mutation, or
                // remove an inborn or non-purifiable trait.
                for i in (0..self.acquired.len()).rev() {
                    if !data.mutation(&self.acquired[i]).expect("known").purifiable
                        || !self.may_remove_leaf(&self.acquired[i], false, data)
                    {
                        continue;
                    }
                    let mut next = self.clone();
                    next.acquired.remove(i);
                    if next.rebuild(data).is_ok() {
                        *self = next;
                        return;
                    }
                }
                // A native save may already have skipped intermediate stages.
                // Do not remove the last known prerequisite of a live branch.
                for id in &self.imported {
                    if !data.mutation(id).expect("known").purifiable
                        || !self.may_remove_leaf(id, true, data)
                    {
                        continue;
                    }
                    let mut next = self.clone();
                    next.imported.remove(id);
                    if next.rebuild(data).is_ok() && next.preserves_links(self, data) {
                        *self = next;
                        return;
                    }
                }
            }
        }
    }

    /// Sound O(K) pre-check: returns `false` only when removing `candidate`
    /// is guaranteed to leave a dependent acquired (or imported, when
    /// `check_imported`) trait without a prerequisite in
    /// `base | imported | acquired | active`.
    fn may_remove_leaf(&self, candidate: &str, check_imported: bool, data: &Catalog) -> bool {
        if !self.active.contains(candidate)
            || !self.marloss.is_empty()
            || !self.body_powers.is_empty()
            || self.base.contains(candidate)
            || (!check_imported && self.imported.contains(candidate))
            || self
                .acquired
                .iter()
                .filter(|x| x.as_str() == candidate)
                .count()
                > 1
        {
            return true;
        }
        let held = |id: &str| {
            id != candidate
                && (self.active.contains(id)
                    || self.base.contains(id)
                    || self.imported.contains(id)
                    || self.acquired.iter().any(|x| x == id))
        };
        let threshold_free = self.progression.is_some();
        let blocked = |id: &str, skip_threshold: bool| {
            if id == candidate {
                return false;
            }
            let Some(m) = data.mutation(id) else {
                return false;
            };
            if skip_threshold && m.threshold {
                return false;
            }
            [&m.prereqs, &m.prereqs2, &m.threshreq]
                .iter()
                .any(|opts| opts.contains(candidate) && !opts.iter().any(|x| held(x)))
        };
        !self.acquired.iter().any(|id| blocked(id, threshold_free))
            && (!check_imported || !self.imported.iter().any(|id| blocked(id, false)))
    }

    fn preserves_links(&self, before: &Self, data: &Catalog) -> bool {
        self.imported.iter().all(|id| {
            let Some(m) = data.mutation(id) else {
                return false;
            };
            [&m.prereqs, &m.prereqs2, &m.threshreq]
                .iter()
                .all(|options| {
                    // An upgrade hides its prerequisite but does not remove
                    // it from the survivor's history. A purifier does.
                    before.active.is_disjoint(options)
                        || !self.active.is_disjoint(options)
                        || !self.base.is_disjoint(options)
                        || !self.imported.is_disjoint(options)
                        || self.acquired.iter().any(|id| options.contains(id))
                })
        })
    }
}

impl<'a> World<'a> {
    pub fn enable_mutations(&mut self, traits: &[&str]) -> Result<()> {
        ensure!(
            self.survivor.is_some()
                && self.mutations.is_none()
                && self.hp > 0
                && self.elapsed_moves == 0,
            "mutations require a new survivor"
        );
        let data = self.map.catalog();
        let mut base = BTreeSet::new();
        for &id in traits {
            ensure!(
                data.mutation(id).is_some() && base.insert(id.to_owned()),
                "unknown or duplicate trait {id}"
            );
        }
        let body = if self.natural_body() {
            data.check_mutation_traits()?;
            Some(data.natural_body_hash()?)
        } else {
            None
        };
        // canmutprofmut: a starting trait changes like one of an old save.
        let born: BTreeSet<_> = if self.asked_bool("canmutprofmut") == Some(true) {
            base.iter()
                .filter(|id| {
                    data.mutation(id)
                        .is_some_and(|m| m.purifiable && !m.debug && !m.profession && !m.threshold)
                })
                .cloned()
                .collect()
        } else {
            BTreeSet::new()
        };
        base.retain(|id| !born.contains(id));
        let mut state = Mutations {
            rules: data.mutation_hash()?,
            body,
            base,
            imported: born.clone(),
            born,
            spell_classes: BTreeSet::new(),
            acquired: Vec::new(),
            marloss: Vec::new(),
            progression: None,
            powered: None,
            resumed: Default::default(),
            smart: false,
            body_powers: Default::default(),
            phobias: Default::default(),
            modifiers: Default::default(),
            #[cfg(feature = "lua")]
            appearance: Default::default(),
            rolls: Random(self.combat.0 ^ 0x6d75_7461_6765_6e73),
            active: BTreeSet::new(),
            is_tiny: false,
            effects: MutationEffects::default(),
        };
        state.rebuild(data)?;
        self.mutations = Some(state);
        self.recalc_health();
        self.resize_reserve();
        self.invalidate_visibility();
        self.observe();
        Ok(())
    }
    pub(super) fn import_mutations(
        &mut self,
        imported: &BTreeSet<String>,
        spell_classes: &BTreeSet<String>,
    ) -> Result<()> {
        let data = self.map.catalog();
        ensure!(
            spell_classes
                .iter()
                .all(|id| data.mutation(id).is_none() && data.spell_class_grants(id).is_some()),
            "invalid imported spell class"
        );
        let state = self.mutations.as_mut().context("mutations disabled")?;
        state.imported = state.born.union(imported).cloned().collect();
        state.spell_classes.clone_from(spell_classes);
        state.rebuild(data)?;
        self.recalc_health();
        self.invalidate_visibility();
        self.observe();
        Ok(())
    }
    /// BN adds the survivor's active mutations and passive implant enchantments
    /// to the speech and trust scores before clamping a lie trial to 0..=100.
    pub(crate) fn mission_lie_modifier(&self) -> i32 {
        let traits = self.mutations().map(|m| m.lie);
        let implants = self
            .installed_bionics()
            .filter(|(b, _)| !b.flags.contains("BIONIC_TOGGLED"))
            .map(|(b, _)| b.lie);
        traits.chain(implants).map(i32::from).sum()
    }

    pub fn mutations_enabled(&self) -> bool {
        self.mutations.is_some()
    }
    pub fn mutations(&self) -> impl Iterator<Item = &'a Mutation> + Clone + '_ {
        let data = self.map.catalog();
        let rewards = self.mission_rewards();
        let active = self
            .mutations
            .iter()
            .flat_map(|s| &s.active)
            .filter(move |id| {
                !self.trait_cancelled(id)
                    && (rewards.and_then(|r| r.player_traits.get(*id)) != Some(&false)
                        || self.has_taught_class(id)
                        || self.relic_has_mutation(id))
            });
        let added = rewards
            .into_iter()
            .flat_map(|r| &r.player_traits)
            .filter(|(id, granted)| {
                **granted
                    && !self
                        .mutations
                        .as_ref()
                        .is_some_and(|s| s.active.contains(*id))
                    && !self.trait_cancelled(id)
            })
            .map(|(id, _)| id);
        let relic = if self.in_wave(gates::ITEMS_RELIC_MUTATIONS_LISTED) {
            self.relic_granted_mutation_defs()
        } else {
            Vec::new()
        };
        let relic = relic.into_iter().filter(move |m| {
            !self.trait_cancelled(&m.id)
                && !self
                    .mutations
                    .as_ref()
                    .is_some_and(|s| s.active.contains(&m.id))
                && rewards.and_then(|r| r.player_traits.get(&m.id)) != Some(&true)
        });
        active
            .chain(added)
            .filter_map(|id| data.mutation(id))
            .chain(relic)
    }
    /// Conservative check whether the survivor has any source that could grant
    /// a mutation or trait.
    pub(in crate::world) fn has_any_mutation_source(&self) -> bool {
        self.mission_rewards()
            .is_some_and(|r| r.player_traits.values().any(|&v| v))
            || self
                .mutations
                .as_ref()
                .is_some_and(|s| !s.active.is_empty() || !s.spell_classes.is_empty())
            || self.has_any_taught_class()
            || self.has_any_carried_relic_mutation()
    }

    pub fn has_mutation(&self, id: &str) -> bool {
        if self.trait_cancelled(id) {
            return false;
        }
        let reward = self
            .mission_rewards()
            .and_then(|r| r.player_traits.get(id))
            .copied();
        if reward == Some(true) {
            return true;
        }
        if reward.is_none()
            && self
                .mutations
                .as_ref()
                .is_some_and(|s| s.active.contains(id) || s.spell_classes.contains(id))
        {
            return true;
        }
        self.has_taught_class(id) || self.relic_has_mutation(id)
    }
    pub fn mutation_effects(&self) -> MutationEffects {
        #[cfg(feature = "lua")]
        if self
            .lua_rpg()
            .is_some_and(|r| r.selected_traits().next().is_some())
        {
            return Mutations::combined(self.rpg_mutations().map(|m| m.effects));
        }
        let effects = self
            .mutations
            .as_ref()
            .map_or_else(MutationEffects::default, |s| s.effects);
        #[cfg(feature = "lua")]
        if let Some(class) = self
            .lua_rpg()
            .and_then(|r| {
                r.class
                    .as_deref()
                    .filter(|id| r.trait_rules.is_none() || !self.has_mutation(id))
            })
            .and_then(|id| self.map.catalog().mutation(id))
        {
            let extra = class.effects;
            return MutationEffects {
                movecost_modifier: effects.movecost_modifier * extra.movecost_modifier,
                attackcost_modifier: effects.attackcost_modifier * extra.attackcost_modifier,
                noise_modifier: effects.noise_modifier * extra.noise_modifier,
                dodge_modifier: effects.dodge_modifier + extra.dodge_modifier,
                night_vision_range: effects.night_vision_range.max(extra.night_vision_range),
                ..effects
            };
        }
        effects
    }
    pub(super) fn consume_mutagen(&mut self, item: Item) {
        let data = self.map.catalog();
        let Some(dose) = data
            .definition_for_item(item)
            .and_then(|d| d.mutagen.as_ref())
        else {
            return;
        };
        let mut lines = Vec::new();
        let news = self.in_wave(gates::SM_MUTATION_NEWS).then_some(&mut lines);
        if let Some(state) = &mut self.mutations {
            if let Some(events) = &mut state.progression {
                events.push(DoseEvent {
                    at: self.elapsed_moves,
                    target: None,
                    item: data
                        .definition_for_item(item)
                        .expect("known dose")
                        .id
                        .clone(),
                });
                state.oral(
                    data,
                    dose,
                    self.wave
                        .is_some_and(|w| w.reaches(super::gates::LUA_OPTION_EFFECTS))
                        && data.options().bool("BALANCED_MUTATIONS") == Some(false),
                    news,
                );
                self.resize_mutation_health();
                self.resize_reserve();
                self.displace_mutation_gear();
            } else {
                state.dose(data, dose, news);
                self.recalc_health();
                self.resize_reserve();
            }
            self.invalidate_visibility();
            for line in lines {
                self.tell_news(line);
            }
        }
    }
    #[cfg(feature = "lua")]
    pub(super) fn update_appearance(&mut self, kind: String, id: String) -> Result<()> {
        let state = self.mutations.as_mut().context("mutations disabled")?;
        state.appearance.insert(kind, id);
        state.rebuild(self.map.catalog())
    }
    pub(super) fn restore_mutations(&mut self, saved: Option<&Mutations>) -> Result<()> {
        let Some(saved) = saved else {
            ensure!(self.mutations.is_none(), "missing mutation rules");
            return Ok(());
        };
        let initial = self
            .mutations
            .as_ref()
            .context("unexpected mutation state")?;
        let saved = &Mutations {
            born: initial.born.clone(),
            ..saved.clone()
        };
        ensure!(
            saved.base == initial.base
                && saved.spell_classes == initial.spell_classes
                && saved.rules == initial.rules
                && saved.body == initial.body
                && saved.acquired.len() <= self.map.catalog().mutations().len()
                && saved.imported.is_subset(&initial.imported)
                && initial.imported.difference(&saved.imported).all(|id| self
                    .map
                    .catalog()
                    .mutation(id)
                    .is_some_and(|m| m.purifiable))
                && (saved.acquired.len() + initial.imported.len() - saved.imported.len()) as u64
                    <= self.elapsed_moves,
            "changed mutation rules"
        );
        ensure!(
            saved.valid_marloss(
                self.elapsed_moves,
                self.in_wave(gates::SM_MARLOSS),
                cfg!(feature = "lua") && self.in_wave(gates::LUA_LIVE_API),
                self.map.catalog(),
                |id| self.in_wave(gates::ITEMS_SPELL_TARGETS)
                    && self.magic_enabled()
                    && self
                        .spell(id)
                        .is_some_and(|s| matches!(s.rite, Some(crate::Rite::Mutate(_)))),
            ),
            "invalid marloss history"
        );
        #[cfg(feature = "lua")]
        ensure!(
            saved.appearance.is_empty() || (self.has_lua_haircut() && self.elapsed_moves > 0),
            "unauthorized appearance change"
        );
        initial.validate_history(
            self.map.catalog(),
            saved,
            self.elapsed_moves,
            self.unbalanced_mutations_enabled(),
        )?;
        let mut next = saved.clone();
        next.rebuild(self.map.catalog())?;
        ensure!(
            next.preserves_links(initial, self.map.catalog()),
            "lost imported mutation prerequisites"
        );
        ensure!(next.powered == saved.powered, "missing powered trait");
        ensure!(
            next.resumed == saved.resumed
                && saved
                    .resumed
                    .iter()
                    .all(|(id, due)| initial.resumed.get(id) == Some(due)),
            "invalid resumed mutation"
        );
        saved.body_powers.check(self.elapsed_moves)?;
        ensure!(
            next.body_powers == saved.body_powers
                && (saved.body_powers.is_empty() || self.in_wave(gates::SM_MUTATION_BODY_POWERS)),
            "invalid body powers"
        );
        ensure!(
            saved.phobias.is_empty() || self.in_wave(gates::LUA_CORE_TRAITS),
            "unexpected phobia state"
        );
        ensure!(
            saved.phobias.last_tick_second <= self.elapsed_moves / u64::from(crate::MOVES_PER_TURN),
            "invalid phobia tick timestamp"
        );
        next.validate_powers(self.map.catalog(), initial, self.elapsed_moves)?;
        ensure!(
            self.environment.is_some()
                || !next
                    .powered
                    .as_ref()
                    .is_some_and(|on| on.contains_key("WEB_WEAVER")),
            "web weaving requires field rules"
        );
        self.mutations = Some(next);
        Ok(())
    }
}

#[cfg(test)]
mod leaf_tests {
    use super::*;
    use serde_json::json;

    fn chain_catalog() -> Catalog {
        Catalog::from_json(
            &json!([
                {"type":"terrain","id":"t_floor","name":"floor","move_cost":2,"symbol":".","flags":"TRANSPARENT"},
                {"type":"mutation","id":"root","types":["T1"],"changes_to":["mid"],"category":["CAT"],"speed_modifier":1.05},
                {"type":"mutation","id":"mid","types":["T1"],"prereqs":["root"],"changes_to":["leaf"],"category":["CAT"],"speed_modifier":1.1},
                {"type":"mutation","id":"leaf","types":["T1"],"prereqs":["mid"],"category":["CAT"],"speed_modifier":1.15},
                {"type":"mutation","id":"alt_a","category":["CAT"],"speed_modifier":1.02},
                {"type":"mutation","id":"alt_b","category":["CAT"],"speed_modifier":1.03},
                {"type":"mutation","id":"alt_child","prereqs":["alt_a","alt_b"],"category":["CAT"],"speed_modifier":1.04},
                {"type":"mutation","id":"thr","threshold":true,"category":["CAT"]},
                {"type":"mutation","id":"post_thr","prereqs":["alt_a"],"threshreq":["thr"],"category":["CAT"],"speed_modifier":1.06},
                {"type":"mutation","id":"branch_x","prereqs":["leaf"],"category":["CAT"],"speed_modifier":1.07},
                {"type":"mutation","id":"imp_root","category":["CAT"],"speed_modifier":1.01},
                {"type":"mutation","id":"imp_child","prereqs":["imp_root"],"category":["CAT"],"speed_modifier":1.08}
            ])
            .to_string(),
        )
        .unwrap()
    }

    fn base_state(
        data: &Catalog,
        base: &[&str],
        imported: &[&str],
        acquired: &[&str],
    ) -> Mutations {
        let mut s = Mutations {
            rules: 0,
            body: None,
            base: base.iter().map(|s| (*s).to_owned()).collect(),
            imported: imported.iter().map(|s| (*s).to_owned()).collect(),
            born: BTreeSet::new(),
            spell_classes: BTreeSet::new(),
            acquired: acquired.iter().map(|s| (*s).to_owned()).collect(),
            marloss: Vec::new(),
            #[cfg(feature = "lua")]
            appearance: Default::default(),
            rolls: Random(7),
            progression: None,
            powered: None,
            resumed: Default::default(),
            smart: false,
            body_powers: Default::default(),
            phobias: Default::default(),
            modifiers: Default::default(),
            active: BTreeSet::new(),
            is_tiny: false,
            effects: MutationEffects::default(),
        };
        s.rebuild(data).unwrap();
        s
    }

    /// What: `may_remove_leaf` never rejects a mutation whose removal passes
    /// `clone() + rebuild() + preserves_links()`, and skips guaranteed non-leaves.
    /// Why: `[SAFE-10]` short-circuits impossible purifier trials in O(K).
    /// How: test linear chains, OR-prerequisites, hidden upgrades, and imported
    /// branches, asserting soundness against full clone+rebuild on every candidate.
    #[test]
    fn may_remove_leaf_is_sound_and_skips_non_leaves() {
        let data = chain_catalog();
        let state = base_state(
            &data,
            &["root"],
            &["imp_root", "imp_child"],
            &["mid", "leaf", "branch_x", "alt_a", "alt_b", "alt_child"],
        );
        // `leaf` is active and sole prereq of `branch_x` -> must reject.
        assert!(!state.may_remove_leaf("leaf", true, &data));
        // `branch_x` is a true leaf -> must accept.
        assert!(state.may_remove_leaf("branch_x", true, &data));
        // `alt_a` has sibling `alt_b` satisfying `alt_child.prereqs` -> must accept.
        assert!(state.may_remove_leaf("alt_a", true, &data));
        // `imp_root` is active and sole prereq of `imp_child` -> must reject.
        assert!(!state.may_remove_leaf("imp_root", true, &data));
        // `imp_child` is a true leaf -> must accept.
        assert!(state.may_remove_leaf("imp_child", true, &data));
        // `mid` was replaced by `leaf` (not in `active`) -> conservative true.
        assert!(state.may_remove_leaf("mid", true, &data));

        // Soundness check against exact clone+rebuild+preserves_links for all traits.
        for i in 0..state.acquired.len() {
            let id = &state.acquired[i];
            let mut next = state.clone();
            next.acquired.remove(i);
            let rebuilt = next.rebuild(&data).is_ok();
            if rebuilt {
                assert!(
                    state.may_remove_leaf(id, false, &data),
                    "false reject (acquired) on {id}"
                );
                if next.preserves_links(&state, &data) {
                    assert!(
                        state.may_remove_leaf(id, true, &data),
                        "false reject (with links) on {id}"
                    );
                }
            }
        }
        for id in &state.imported {
            let mut next = state.clone();
            next.imported.remove(id);
            let ok = next.rebuild(&data).is_ok() && next.preserves_links(&state, &data);
            if ok {
                assert!(
                    state.may_remove_leaf(id, true, &data),
                    "false reject on {id}"
                );
            }
        }

        // (a) `Mutagen::Purifier` `acquired` loop skips `preserves_links`, so an
        // `acquired` prereq of an `imported` trait must remain purifiable.
        let mut acq_imp = base_state(&data, &[], &["imp_child"], &["imp_root"]);
        assert!(!acq_imp.may_remove_leaf("imp_root", true, &data));
        assert!(acq_imp.may_remove_leaf("imp_root", false, &data));
        let mut news = Vec::new();
        acq_imp.dose(&data, &Mutagen::Purifier, Some(&mut news));
        assert!(acq_imp.acquired.is_empty());
        assert!(news.is_empty());

        // (b) Non-empty `marloss` falls back conservatively to `true`.
        let mut with_marloss = state.clone();
        with_marloss
            .marloss
            .push(serde_json::from_value(json!({"at": 1, "op": {"grant": "branch_x"}})).unwrap());
        assert!(with_marloss.may_remove_leaf("leaf", true, &data));

        // (c) Non-empty `body_powers` falls back conservatively to `true`.
        let mut with_body = state.clone();
        with_body.body_powers = serde_json::from_value(json!({"on": ["branch_x"]})).unwrap();
        assert!(with_body.may_remove_leaf("leaf", true, &data));

        // (d) Shared `base` / `!check_imported && imported` / duplicate `acquired`
        // entries fall back conservatively to `true`.
        let mut shared_base = state.clone();
        shared_base.base.insert("leaf".into());
        assert!(shared_base.may_remove_leaf("leaf", true, &data));
        assert!(state.may_remove_leaf("imp_root", false, &data));
        let mut dup = state.clone();
        dup.acquired.push("leaf".into());
        assert!(dup.may_remove_leaf("leaf", false, &data));

        // With `progression` set, a threshold-only prerequisite blocks `post_thr`
        // only when `post_thr` is not itself `threshold`.
        let mut prog = base_state(&data, &[], &[], &["alt_a", "alt_child"]);
        prog.progression = Some(Vec::new());
        prog.acquired.retain(|x| x != "alt_child");
        prog.rebuild(&data).unwrap();
        assert!(prog.may_remove_leaf("alt_a", true, &data));
    }

    /// What: active relic-granted mutations appear in `World::mutations()`
    /// (feeding `@` `TRAITS`, `p -> V`, and `food_poison_immune` / rule checks),
    /// deduplicate against base `active` traits, stay excluded from
    /// `purification_targets()`, vanish immediately on drop, and stay omitted
    /// on pre-gate `0.263.0` (`#534`).
    /// Why: `revenant_crown_on` (`EATDEAD`, `ARCANA_TOXINIMMUNE`) was hidden
    /// in both sheets and ignored by `self.mutations()` rule checks.
    /// How: carry a relic granting `EATDEAD` + overlapping `EAGLEEYED` across
    /// `Wave::CURRENT` and `0.263.0`, then drop it.
    #[test]
    fn relic_granted_mutations_appear_in_mutations_deduped_and_respect_wave() {
        let data = Catalog::from_json(
            &json!([
                {"type":"terrain","id":"floor","name":"floor","symbol":".","move_cost":2},
                {"type":"mutation","id":"EAGLEEYED","name":"Eagle Eyes","speed_modifier":1.0},
                {"type":"mutation","id":"EATDEAD","name":"Eater Of The Dead",
                 "mut_enchantments":[{"flags":["FOOD_POISON_IMMUNE"]}]},
                {"type":"GENERIC","id":"crown","name":"crown","weight":"100 g","volume":"100 ml",
                 "relic_data":{"passive_effects":[
                    {"conditions":["HELD"],"mutations":["EAGLEEYED","EATDEAD"]}
                 ]}}
            ])
            .to_string(),
        )
        .unwrap();
        let make = |wave: crate::Wave| {
            let spec: crate::MapSpec =
                serde_json::from_value(json!({"rows":["..."],"fill_ter":"floor"})).unwrap();
            let mut w =
                World::new(spec.build(&data).unwrap(), crate::Point { x: 0, y: 0 }).unwrap();
            w.enable_wave(wave).unwrap();
            w.set_survivor(crate::Survivor::new(&data)).unwrap();
            w.enable_mutations(&["EAGLEEYED"]).unwrap();
            let id = w
                .give_starting_item(data.item_kind("crown").unwrap())
                .unwrap();
            (w, id)
        };

        let (old, _) = make(crate::Wave::of_release("0.263.0").unwrap());
        let old_ids: Vec<&str> = old.mutations().map(|m| m.id.as_str()).collect();
        assert_eq!(old_ids, vec!["EAGLEEYED"]);

        let (mut cur, cid) = make(crate::Wave::CURRENT);
        let cur_ids: Vec<&str> = cur.mutations().map(|m| m.id.as_str()).collect();
        assert_eq!(cur_ids, vec!["EAGLEEYED", "EATDEAD"]);
        assert!(cur.mutations().any(|m| m.food_poison_immune));
        assert!(!cur.purification_targets().contains(&"EATDEAD"));

        cur.drop_item(cid, 1, crate::Point { x: 0, y: 0 });
        let after_ids: Vec<&str> = cur.mutations().map(|m| m.id.as_str()).collect();
        assert_eq!(after_ids, vec!["EAGLEEYED"]);
        assert!(!cur.mutations().any(|m| m.food_poison_immune));
    }
}
